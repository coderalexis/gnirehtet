/*
 * Copyright (C) 2017 Genymobile
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! The window: it lays out the items of the [model](traylib::window_model) with the standard controls of
//! Windows, so that they can be used with the keyboard and by the screen readers.
//!
//! The system sends messages while its functions are being executed, so nothing must be borrowed during
//! these calls.

use super::{create_icon, registry, send, shared, wide, App};
use std::cell::{Cell, RefCell};
use std::io;
use std::mem;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use traylib::canvas::{Canvas, Rect, Rgb};
use traylib::controller::Event;
use traylib::icon::Icon;
use traylib::texts;
use traylib::window_model::{self, ColumnStyle, Command, Item, Kind};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{SetScrollInfo, DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WINDOW_CLASS: &str = "GnirehtetWindow";
const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
/// Everything is drawn in memory first, so that it does not flicker.
const EXTENDED_STYLE: u32 = WS_EX_COMPOSITED | WS_EX_CONTROLPARENT;

// sizes, for a screen at 100%
const WIDTH: i32 = 380;
const MARGIN: i32 = 18;
const ICON_SIZE: i32 = 32;
const BUTTON_HEIGHT: i32 = 38;
const SWITCH_WIDTH: i32 = 48;
const SWITCH_HEIGHT: i32 = 28;
/// Around the buttons and the switches, for the mark of the focus.
const FOCUS_MARGIN: i32 = 4;
const SCROLL_STEP: i32 = 40;

/// Greater than the standard ones, like IDOK.
const FIRST_CONTROL_ID: usize = 100;

static OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
}

struct Window {
    handle: HWND,
    app: &'static App,
    controls: RefCell<Vec<Control>>,
    next_id: Cell<usize>,
    style: Cell<Style>,
    icon: Cell<Option<Icon>>,
    scroll: Cell<i32>,
    max_scroll: Cell<i32>,
    /// The control which had the focus when the window was active.
    focus: Cell<HWND>,
}

#[derive(Clone)]
struct Control {
    handle: HWND,
    item: Item,
    // relative to the content, which may be scrolled
    rect: Option<(i32, i32, i32, i32)>,
}

/// What depends on the screen and on the theme.
#[derive(Clone, Copy)]
struct Style {
    dpi: u32,
    font: HFONT,
    heading_font: HFONT,
    title_font: HFONT,
    value_font: HFONT,
    brush: HBRUSH,
    colors: Colors,
}

#[derive(Clone, Copy)]
struct Colors {
    dark: bool,
    background: Rgb,
    text: Rgb,
    note: Rgb,
    accent: Rgb,
    on_accent: Rgb,
}

const LIGHT: Colors = Colors {
    dark: false,
    background: [250, 250, 250],
    text: [26, 26, 26],
    note: [96, 96, 96],
    accent: [0, 95, 184],
    on_accent: [255, 255, 255],
};

const DARK: Colors = Colors {
    dark: true,
    background: [32, 32, 32],
    text: [255, 255, 255],
    note: [180, 180, 180],
    accent: [96, 205, 255],
    on_accent: [0, 0, 0],
};

impl Colors {
    fn load() -> Self {
        let mut contrast: HIGHCONTRASTW = unsafe { mem::zeroed() };
        contrast.cbSize = mem::size_of_val(&contrast) as u32;
        let result = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                (&raw mut contrast).cast(),
                0,
            )
        };
        if result != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0 {
            let color = |index| {
                let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
                [red, green, blue]
            };
            return Self {
                dark: false,
                background: color(COLOR_WINDOW),
                text: color(COLOR_WINDOWTEXT),
                note: color(COLOR_WINDOWTEXT),
                accent: color(COLOR_HIGHLIGHT),
                on_accent: color(COLOR_HIGHLIGHTTEXT),
            };
        }
        if registry::is_dark_theme() {
            DARK
        } else {
            LIGHT
        }
    }
}

fn colorref([red, green, blue]: Rgb) -> COLORREF {
    u32::from_le_bytes([red, green, blue, 0])
}

impl Style {
    fn new(dpi: u32) -> Self {
        let mut metrics: NONCLIENTMETRICSW = unsafe { mem::zeroed() };
        metrics.cbSize = mem::size_of_val(&metrics) as u32;
        // on failure, an empty description selects a default font
        unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                (&raw mut metrics).cast(),
                0,
                dpi,
            )
        };
        let font = |percentage: i32, weight: Option<u32>| {
            let mut description = metrics.lfMessageFont;
            description.lfHeight = description.lfHeight * percentage / 100;
            if let Some(weight) = weight {
                description.lfWeight = weight as i32;
            }
            unsafe { CreateFontIndirectW(&description) }
        };
        let colors = Colors::load();
        Self {
            dpi,
            font: font(105, None),
            heading_font: font(105, Some(FW_SEMIBOLD)),
            title_font: font(130, Some(FW_SEMIBOLD)),
            value_font: font(170, None),
            brush: unsafe { CreateSolidBrush(colorref(colors.background)) },
            colors,
        }
    }

    /// It must not be used anymore.
    fn delete(self) {
        for font in [
            self.font,
            self.heading_font,
            self.title_font,
            self.value_font,
        ] {
            unsafe { DeleteObject(font) };
        }
        unsafe { DeleteObject(self.brush) };
    }

    fn scale(&self, size: i32) -> i32 {
        (size * self.dpi as i32 + 48) / 96
    }

    fn font_of(&self, kind: &Kind) -> HFONT {
        match kind {
            Kind::Title => self.title_font,
            Kind::Heading => self.heading_font,
            Kind::Column {
                style: ColumnStyle::Value,
                ..
            } => self.value_font,
            _ => self.font,
        }
    }

    fn text_color(&self, kind: &Kind) -> Rgb {
        match kind {
            Kind::Note
            | Kind::Column {
                style: ColumnStyle::Label | ColumnStyle::Note,
                ..
            } => self.colors.note,
            _ => self.colors.text,
        }
    }
}

fn current() -> Option<Rc<Window>> {
    WINDOW.with(|window| window.borrow().clone())
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// Open the window, or activate it if it is already open.
pub fn open(app: &'static App) {
    if let Some(window) = current() {
        unsafe {
            if IsIconic(window.handle) != 0 {
                ShowWindow(window.handle, SW_RESTORE);
            }
            SetForegroundWindow(window.handle);
        }
        return;
    }
    if let Err(err) = create(app) {
        super::show_error(&texts::window_error(err));
    }
}

/// Display the current values, if the window is open.
pub fn refresh() {
    if let Some(window) = current() {
        window.update();
    }
}

/// Handle the keyboard (Tab, Escape...). Return `true` if nothing else must be done.
pub fn handle_key(message: &MSG) -> bool {
    current().is_some_and(|window| unsafe { IsDialogMessageW(window.handle, message) != 0 })
}

fn create(app: &'static App) -> io::Result<()> {
    let class_name = wide(WINDOW_CLASS);
    let area = unsafe {
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        work_area(MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY))
    };
    let handle = unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let mut class: WNDCLASSW = mem::zeroed();
        class.lpfnWndProc = Some(window_procedure);
        class.hInstance = instance;
        class.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        class.lpszClassName = class_name.as_ptr();
        // it fails if the window has already been opened
        RegisterClassW(&class);
        CreateWindowExW(
            EXTENDED_STYLE,
            class_name.as_ptr(),
            wide(texts::NAME).as_ptr(),
            STYLE,
            // on the same screen as the icon
            area.left,
            area.top,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        )
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let window = Rc::new(Window {
        handle,
        app,
        controls: RefCell::default(),
        next_id: Cell::new(FIRST_CONTROL_ID),
        style: Cell::new(Style::new(unsafe { GetDpiForWindow(handle) })),
        icon: Cell::new(None),
        scroll: Cell::new(0),
        max_scroll: Cell::new(0),
        focus: Cell::new(ptr::null_mut()),
    });
    WINDOW.set(Some(window.clone()));
    OPEN.store(true, Ordering::Relaxed);
    window.update_title_bar();
    window.update();
    unsafe {
        // near the notification area
        let mut rect: RECT = mem::zeroed();
        GetWindowRect(handle, &mut rect);
        let margin = window.style.get().scale(12);
        SetWindowPos(
            handle,
            ptr::null_mut(),
            area.right - (rect.right - rect.left) - margin,
            (area.bottom - (rect.bottom - rect.top) - margin).max(area.top),
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        // the focus is only displayed once the keyboard is used
        let state = UIS_INITIALIZE | ((UISF_HIDEFOCUS | UISF_HIDEACCEL) << 16);
        SendMessageW(handle, WM_CHANGEUISTATE, state as usize, 0);
        ShowWindow(handle, SW_SHOWNORMAL);
        SetForegroundWindow(handle);
    }
    send(app, Event::WindowOpened);
    Ok(())
}

fn work_area(monitor: HMONITOR) -> RECT {
    let mut info: MONITORINFO = unsafe { mem::zeroed() };
    info.cbSize = mem::size_of_val(&info) as u32;
    unsafe { GetMonitorInfoW(monitor, &mut info) };
    info.rcWork
}

impl Window {
    /// Make the controls match the model.
    fn update(&self) {
        let view = super::lock(&shared().view).clone();
        let traffic = *super::lock(&shared().traffic);
        let items = window_model::items(&view, &traffic);

        let mut previous = self.controls.take();
        let mut controls = Vec::with_capacity(items.len());
        let mut changed = Vec::new();
        for item in items {
            let position = previous.iter().position(|control| {
                control.item.key == item.key
                    && mem::discriminant(&control.item.kind) == mem::discriminant(&item.kind)
            });
            match position {
                Some(position) => {
                    let mut control = previous.swap_remove(position);
                    if control.item != item {
                        changed.push((control.handle, control.item.text != item.text));
                        control.item = item;
                    }
                    controls.push(control);
                }
                None => controls.push(self.create_control(item)),
            }
        }
        // from now on, the messages are handled with the new content
        *self.controls.borrow_mut() = controls.clone();

        let focused = unsafe { GetFocus() };
        for control in &previous {
            unsafe { DestroyWindow(control.handle) };
        }
        if previous.iter().any(|control| control.handle == focused) {
            self.focus_first();
        }
        for (handle, text_changed) in changed {
            let item = controls.iter().find(|control| control.handle == handle);
            unsafe {
                if let Some(control) = item.filter(|_| text_changed) {
                    SetWindowTextW(handle, wide(&control.item.text).as_ptr());
                }
                InvalidateRect(handle, ptr::null(), 0);
            }
        }
        if self.icon.replace(Some(view.icon())) != Some(view.icon()) {
            self.update_icons(view.icon());
        }
        self.layout();
    }

    fn create_control(&self, item: Item) -> Control {
        // SS_EDITCONTROL also breaks the long words, like the paths
        const TEXT: u32 = 0x2000 | 0x80; // SS_EDITCONTROL | SS_NOPREFIX
        const SS_OWNERDRAW: u32 = 0xd;
        let (class, style) = match item.kind {
            Kind::Button(_) | Kind::Switch { .. } => {
                ("BUTTON", WS_TABSTOP | (BS_OWNERDRAW | BS_NOTIFY) as u32)
            }
            Kind::Icon(_) => ("STATIC", SS_OWNERDRAW),
            _ => ("STATIC", TEXT),
        };
        let id = self.next_id.get();
        // the identifiers are limited to 16 bits
        self.next_id.set(if id < 0xf000 {
            id + 1
        } else {
            FIRST_CONTROL_ID
        });
        let handle = unsafe {
            let handle = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(&item.text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                self.handle,
                id as HMENU,
                GetModuleHandleW(ptr::null()),
                ptr::null(),
            );
            let font = self.style.get().font_of(&item.kind);
            SendMessageW(handle, WM_SETFONT, font as usize, 0);
            handle
        };
        Control {
            handle,
            item,
            rect: None,
        }
    }

    /// The size of a text which is wrapped if it is wider than the limit.
    fn measure(&self, item: &Item, width: i32) -> SIZE {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        unsafe {
            let context = GetDC(self.handle);
            let font = SelectObject(context, self.style.get().font_of(&item.kind));
            DrawTextW(
                context,
                wide(&item.text).as_ptr(),
                -1,
                &mut rect,
                DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL,
            );
            SelectObject(context, font);
            ReleaseDC(self.handle, context);
        }
        SIZE {
            cx: rect.right,
            cy: rect.bottom,
        }
    }

    /// Compute the position of the controls, and return the height of the content.
    fn compute_layout(&self, controls: &mut [Control]) -> i32 {
        let style = self.style.get();
        let scale = |size| style.scale(size);
        let (left, right) = (scale(MARGIN), scale(WIDTH - MARGIN));
        let icon_size = scale(ICON_SIZE);
        let focus = scale(FOCUS_MARGIN);
        let mut y = scale(MARGIN);
        // used by the icon and by the switch, on both sides of the next item
        let (mut used_left, mut used_right) = (0, 0);
        for i in 0..controls.len() {
            let next_is_note = controls
                .get(i + 1)
                .is_some_and(|control| control.item.kind == Kind::Note);
            let item = &controls[i].item;
            let rect = match item.kind {
                Kind::Icon(_) => {
                    used_left = icon_size + scale(12);
                    (left, y, icon_size, icon_size)
                }
                Kind::Title => {
                    let x = left + mem::take(&mut used_left);
                    let height = self.measure(item, right - x).cy;
                    let top = y + ((icon_size - height) / 2).max(0);
                    y += height.max(icon_size) + scale(12);
                    (x, top, right - x, height)
                }
                Kind::Button(_) => {
                    let width = self.measure(item, right - left).cx + scale(48);
                    let top = y;
                    y += scale(BUTTON_HEIGHT + 12);
                    (left - focus, top, width, scale(BUTTON_HEIGHT))
                }
                Kind::Column {
                    right: is_right,
                    style,
                } => {
                    let width = (right - left) / 2;
                    let height = self.measure(item, width).cy;
                    let top = y;
                    if is_right {
                        y += height;
                        if style == ColumnStyle::Note {
                            y += scale(12);
                        }
                    }
                    let x = if is_right { left + width } else { left };
                    (x, top, width, height)
                }
                Kind::Heading => {
                    y += scale(8);
                    let height = self.measure(item, right - left).cy;
                    let top = y;
                    y += height + scale(6);
                    (left, top, right - left, height)
                }
                Kind::Switch { .. } => {
                    let width = scale(SWITCH_WIDTH);
                    used_right = width + scale(8);
                    (right + focus - width, y, width, scale(SWITCH_HEIGHT))
                }
                Kind::Text | Kind::Note => {
                    let width = right - left - mem::take(&mut used_right);
                    let height = self.measure(item, width).cy;
                    let top = y;
                    y += height + if next_is_note { scale(1) } else { scale(10) };
                    (left, top, width, height)
                }
            };
            controls[i].rect = Some(rect);
        }
        y + scale(MARGIN - 10)
    }

    /// Move the controls and resize the window, only if it is necessary.
    fn layout(&self) {
        let previous = self.controls.borrow().clone();
        let mut controls = previous.clone();
        let content_height = self.compute_layout(&mut controls);
        *self.controls.borrow_mut() = controls.clone();

        let style = self.style.get();
        unsafe {
            let area = work_area(MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST));
            let mut frame: RECT = mem::zeroed();
            AdjustWindowRectExForDpi(&mut frame, STYLE, 0, EXTENDED_STYLE, style.dpi);
            let frame_height = frame.bottom - frame.top;
            let client_height = content_height.min(area.bottom - area.top - frame_height);
            self.max_scroll.set(content_height - client_height);
            let scroll = self.scroll.get().min(self.max_scroll.get());
            let scrolled = self.scroll.replace(scroll) != scroll;

            let mut width = style.scale(WIDTH) + frame.right - frame.left;
            if self.max_scroll.get() > 0 {
                width += GetSystemMetricsForDpi(SM_CXVSCROLL, style.dpi);
            }
            let height = client_height + frame_height;
            let mut rect: RECT = mem::zeroed();
            GetWindowRect(self.handle, &mut rect);
            if IsIconic(self.handle) == 0
                && (rect.right - rect.left, rect.bottom - rect.top) != (width, height)
            {
                // do not grow below the bottom of the screen
                let top = rect
                    .top
                    .min(area.bottom - height)
                    .max(area.top.min(rect.top));
                SetWindowPos(
                    self.handle,
                    ptr::null_mut(),
                    rect.left,
                    top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            self.update_scroll_bar(content_height, client_height);

            let same =
                |(old, new): (&Control, &Control)| old.handle == new.handle && old.rect == new.rect;
            let unchanged = previous.iter().zip(&controls).all(same);
            if scrolled || !unchanged {
                self.place(&controls);
            }
        }
    }

    unsafe fn place(&self, controls: &[Control]) {
        // the order of the controls is also the one of the Tab key
        let mut after = HWND_TOP;
        for control in controls {
            if let Some((x, y, width, height)) = control.rect {
                let y = y - self.scroll.get();
                SetWindowPos(control.handle, after, x, y, width, height, SWP_NOACTIVATE);
                after = control.handle;
            }
        }
    }

    unsafe fn update_scroll_bar(&self, content_height: i32, client_height: i32) {
        let mut info: SCROLLINFO = mem::zeroed();
        info.cbSize = mem::size_of_val(&info) as u32;
        info.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
        info.nMax = content_height - 1;
        info.nPage = client_height as u32;
        info.nPos = self.scroll.get();
        // it is hidden if everything is visible
        SetScrollInfo(self.handle, SB_VERT, &info, 1);
    }

    fn scroll_to(&self, position: i32) {
        let position = position.clamp(0, self.max_scroll.get());
        if self.scroll.replace(position) == position {
            return;
        }
        let controls = self.controls.borrow().clone();
        unsafe {
            let mut client: RECT = mem::zeroed();
            GetClientRect(self.handle, &mut client);
            self.update_scroll_bar(self.max_scroll.get() + client.bottom, client.bottom);
            self.place(&controls);
        }
    }

    fn on_scroll_bar(&self, request: i32) {
        let step = self.style.get().scale(SCROLL_STEP);
        let position = self.scroll.get();
        self.scroll_to(match request {
            SB_LINEUP => position - step,
            SB_LINEDOWN => position + step,
            SB_PAGEUP => position - 5 * step,
            SB_PAGEDOWN => position + 5 * step,
            SB_TOP => 0,
            SB_BOTTOM => i32::MAX,
            SB_THUMBTRACK | SB_THUMBPOSITION => {
                let mut info: SCROLLINFO = unsafe { mem::zeroed() };
                info.cbSize = mem::size_of_val(&info) as u32;
                info.fMask = SIF_TRACKPOS;
                unsafe { GetScrollInfo(self.handle, SB_VERT, &mut info) };
                info.nTrackPos
            }
            _ => position,
        });
    }

    /// Scroll if the control which has just received the focus is not visible.
    fn show_control(&self, handle: HWND) {
        let Some((_, y, _, height)) = self.find(handle).and_then(|control| control.rect) else {
            return;
        };
        let mut client: RECT = unsafe { mem::zeroed() };
        unsafe { GetClientRect(self.handle, &mut client) };
        let margin = self.style.get().scale(MARGIN);
        let position = self.scroll.get();
        self.scroll_to(position.clamp(
            y + height + margin - client.bottom,
            (y - margin).max(y + height + margin - client.bottom),
        ));
    }

    fn find(&self, handle: HWND) -> Option<Control> {
        let controls = self.controls.borrow();
        controls
            .iter()
            .find(|control| control.handle == handle)
            .cloned()
    }

    fn focus_first(&self) {
        let button = {
            let controls = self.controls.borrow();
            let mut controls = controls.iter();
            controls
                .find(|control| matches!(control.item.kind, Kind::Button(_)))
                .map(|control| control.handle)
        };
        if let Some(button) = button {
            unsafe { SetFocus(button) };
        }
    }

    fn activate(&self, handle: HWND) {
        let Some(control) = self.find(handle) else {
            return;
        };
        let command = match control.item.kind {
            Kind::Button(command) => command,
            Kind::Switch { command, .. } => command,
            _ => return,
        };
        let event = match command {
            Command::Connect => Event::Connect,
            Command::Disconnect => Event::Disconnect,
            Command::Switch { serial, on } => Event::Switch { serial, on },
        };
        send(self.app, event);
    }

    /// The screen or the theme changed.
    fn update_style(&self, dpi: u32) {
        let previous = self.style.replace(Style::new(dpi));
        self.update_title_bar();
        let mut controls = self.controls.borrow().clone();
        for control in &mut controls {
            let font = self.style.get().font_of(&control.item.kind);
            unsafe { SendMessageW(control.handle, WM_SETFONT, font as usize, 0) };
            // everything must be placed again
            control.rect = None;
        }
        *self.controls.borrow_mut() = controls;
        self.layout();
        unsafe {
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
            RedrawWindow(self.handle, ptr::null(), ptr::null_mut(), flags);
        }
        previous.delete();
    }

    fn update_title_bar(&self) {
        let dark = i32::from(self.style.get().colors.dark);
        // it is not supported by the old versions of Windows 10
        unsafe {
            DwmSetWindowAttribute(
                self.handle,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark).cast(),
                mem::size_of_val(&dark) as u32,
            )
        };
    }

    fn update_icons(&self, icon: Icon) {
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            unsafe {
                let size = GetSystemMetricsForDpi(metric, self.style.get().dpi);
                let icon = create_icon(icon, size);
                let previous = SendMessageW(self.handle, WM_SETICON, kind as usize, icon as isize);
                DestroyIcon(previous as HICON);
            }
        }
    }

    /// Draw an icon, a button or a switch.
    unsafe fn draw(&self, data: &DRAWITEMSTRUCT) {
        let Some(control) = self.find(data.hwndItem) else {
            return;
        };
        let style = self.style.get();
        let colors = style.colors;
        let rect = data.rcItem;
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if width <= 0 || height <= 0 {
            return;
        }
        let mut canvas = Canvas::new(width as usize, height as usize, colors.background);
        let focus = style.scale(FOCUS_MARGIN) as f32;
        let line = style.scale(1).max(1) as f32;
        let whole = canvas.rect();
        if data.itemState & ODS_FOCUS != 0 && data.itemState & ODS_NOFOCUSRECT == 0 {
            canvas.fill(whole, 2.0 * focus, colors.text);
            canvas.fill(whole.shrink(2.0 * line), 2.0 * focus, colors.background);
        }
        let inside = whole.shrink(focus);
        match &control.item.kind {
            Kind::Icon(icon) if width == height => canvas.draw(&icon.draw(width as usize)),
            Kind::Button(command) => {
                // only "Connect" is highlighted
                let radius = style.scale(4) as f32;
                if *command == Command::Connect {
                    canvas.fill(inside, radius, colors.accent);
                } else {
                    canvas.fill(inside, radius, colors.note);
                    canvas.fill(inside.shrink(line), radius - line, colors.background);
                }
            }
            Kind::Switch { on, .. } => {
                let radius = inside.height / 2.0;
                if *on {
                    canvas.fill(inside, radius, colors.accent);
                } else {
                    canvas.fill(inside, radius, colors.note);
                    canvas.fill(inside.shrink(line), radius, colors.background);
                }
                let size = inside.height * 0.6;
                let margin = (inside.height - size) / 2.0;
                let x = if *on {
                    inside.x + inside.width - margin - size
                } else {
                    inside.x + margin
                };
                let knob = Rect {
                    x,
                    y: inside.y + margin,
                    width: size,
                    height: size,
                };
                let color = if *on { colors.on_accent } else { colors.note };
                canvas.fill(knob, size, color);
            }
            _ => {}
        }
        show_canvas(data.hDC, &rect, &canvas);

        if let Kind::Button(command) = &control.item.kind {
            let color = if *command == Command::Connect {
                colors.on_accent
            } else {
                colors.text
            };
            let font = SelectObject(data.hDC, style.font);
            SetBkMode(data.hDC, TRANSPARENT as i32);
            SetTextColor(data.hDC, colorref(color));
            let mut rect = rect;
            DrawTextW(
                data.hDC,
                wide(&control.item.text).as_ptr(),
                -1,
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(data.hDC, font);
        }
    }
}

unsafe fn show_canvas(context: HDC, rect: &RECT, canvas: &Canvas) {
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let mut info: BITMAPINFO = mem::zeroed();
    info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    // negative: the first row is at the top
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    SetDIBitsToDevice(
        context,
        rect.left,
        rect.top,
        width as u32,
        height as u32,
        0,
        0,
        0,
        height as u32,
        canvas.pixels().as_ptr().cast(),
        &info,
        DIB_RGB_COLORS,
    );
}

unsafe extern "system" fn window_procedure(
    handle: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let window = match current() {
        Some(window) if window.handle == handle => window,
        // it is being created or destroyed
        _ => return DefWindowProcW(handle, message, wparam, lparam),
    };
    match message {
        WM_COMMAND => {
            let notification = (wparam >> 16) as u32;
            let control = lparam as HWND;
            if control.is_null() {
                match (wparam & 0xffff) as i32 {
                    // Escape and Enter
                    IDCANCEL => {
                        DestroyWindow(handle);
                    }
                    IDOK => window.activate(GetFocus()),
                    _ => {}
                }
            } else {
                match notification {
                    // the second click of a double click is a click like the others
                    BN_CLICKED | BN_DOUBLECLICKED => window.activate(control),
                    BN_SETFOCUS => window.show_control(control),
                    _ => {}
                }
            }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let style = window.style.get();
            let context = wparam as HDC;
            if let Some(control) = window.find(lparam as HWND) {
                SetTextColor(context, colorref(style.text_color(&control.item.kind)));
            }
            SetBkColor(context, colorref(style.colors.background));
            return style.brush as LRESULT;
        }
        WM_DRAWITEM => {
            window.draw(&*(lparam as *const DRAWITEMSTRUCT));
            return 1;
        }
        WM_ERASEBKGND => {
            let mut rect: RECT = mem::zeroed();
            GetClientRect(handle, &mut rect);
            FillRect(wparam as HDC, &rect, window.style.get().brush);
            return 1;
        }
        WM_VSCROLL if lparam == 0 => window.on_scroll_bar((wparam & 0xffff) as i32),
        WM_MOUSEWHEEL => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            let step = window.style.get().scale(SCROLL_STEP);
            window.scroll_to(window.scroll.get() - delta * step / WHEEL_DELTA as i32);
        }
        WM_ACTIVATE => {
            if wparam & 0xffff == WA_INACTIVE as usize {
                let focused = GetFocus();
                if window.find(focused).is_some() {
                    window.focus.set(focused);
                }
            }
            return DefWindowProcW(handle, message, wparam, lparam);
        }
        WM_SETFOCUS => {
            let previous = window.focus.get();
            if window.find(previous).is_some() {
                SetFocus(previous);
            } else {
                window.focus_first();
            }
        }
        WM_DPICHANGED => {
            let rect = &*(lparam as *const RECT);
            SetWindowPos(
                handle,
                ptr::null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            window.update_style((wparam & 0xffff) as u32);
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
            window.update_style(window.style.get().dpi)
        }
        WM_DESTROY => {
            OPEN.store(false, Ordering::Relaxed);
            send(window.app, Event::WindowClosed);
            for kind in [ICON_SMALL, ICON_BIG] {
                DestroyIcon(SendMessageW(handle, WM_SETICON, kind as usize, 0) as HICON);
            }
        }
        WM_NCDESTROY => {
            // the controls are already destroyed
            WINDOW.set(None);
            window.style.get().delete();
            return DefWindowProcW(handle, message, wparam, lparam);
        }
        _ => return DefWindowProcW(handle, message, wparam, lparam),
    }
    0
}
