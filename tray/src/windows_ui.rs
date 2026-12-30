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

//! The icon, its menu, its notifications and its [window], on Windows.
//!
//! The icon is owned by a window which is never displayed, and which must be a top-level one to receive
//! the messages broadcast by the system. The actions are executed by the thread of the
//! [controller](traylib::controller), so this one never blocks (except at the end of the session).

mod registry;
mod system;
mod window;

use std::env;
use std::fs::{self, File};
use std::io;
use std::iter;
use std::mem;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr;
use std::sync::mpsc::Sender;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use traylib::cli::Cli;
use traylib::controller::{Controller, Event, UserInterface};
use traylib::icon::Icon;
use traylib::ignored_devices;
use traylib::machine::{Machine, View};
use traylib::notification_icon::{self, Request};
use traylib::pages::{Page, Panel};
use traylib::settings::{self, Settings};
use traylib::texts::{self, fill, t};
use traylib::traffic::Traffic;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The name is used to find the window of another instance.
const WINDOW_CLASS: &str = "GnirehtetTray";
const LOCK_FILE_NAME: &str = "tray.lock";
const ICON_ID: u32 = 1;

// messages of the icon and of the other threads
const WM_ICON: u32 = WM_APP;
const WM_SHOW_VIEW: u32 = WM_APP + 1;
const WM_SHOW_NOTIFICATION: u32 = WM_APP + 2;
const WM_EXIT: u32 = WM_APP + 3;
/// Sent by another instance.
const WM_ALREADY_RUNNING: u32 = WM_APP + 4;
const WM_SHOW_TRAFFIC: u32 = WM_APP + 5;
const WM_SHOW_PANEL: u32 = WM_APP + 6;
/// A key was pressed on the icon (missing in windows-sys).
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

// items of the menu
const ID_CONNECT: usize = 1;
const ID_DISCONNECT: usize = 2;
const ID_AUTOSTART: usize = 3;
const ID_JOURNAL: usize = 4;
const ID_QUIT: usize = 5;
const ID_OPEN: usize = 6;
const ID_GUIDE: usize = 7;
const ID_SETTINGS: usize = 8;

const TIMER_ADD_ICON: usize = 1;
/// The taskbar may not be ready at the beginning of the session.
const ADD_ICON_INTERVAL_MS: u32 = 2000;
/// The system terminates the program after 5 seconds at the end of the session.
const END_SESSION_TIMEOUT: Duration = Duration::from_millis(4500);

struct App {
    program: PathBuf,
    window: HWND,
    sender: Sender<Event>,
    /// Sent by the taskbar when it is started again: all the icons are lost.
    taskbar_created: u32,
}

// the handles may be used from any thread
unsafe impl Send for App {}
unsafe impl Sync for App {}

/// What the other threads send to the thread of the window.
struct Shared {
    view: Mutex<View>,
    traffic: Mutex<Traffic>,
    panel: Mutex<Panel>,
    notifications: Mutex<Vec<String>>,
    exited: Mutex<bool>,
    exited_changed: Condvar,
}

static APP: OnceLock<App> = OnceLock::new();
static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| Shared {
        view: Mutex::new(Machine::default().view()),
        traffic: Mutex::default(),
        panel: Mutex::default(),
        notifications: Mutex::new(Vec::new()),
        exited: Mutex::new(false),
        exited_changed: Condvar::new(),
    })
}

/// A panic while a value is locked does not make it invalid.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

struct Window(HWND);

// a message may be posted from any thread
unsafe impl Send for Window {}

impl Window {
    fn post(&self, message: u32) {
        unsafe { PostMessageW(self.0, message, 0, 0) };
    }

    fn notify(&self, message: String) {
        lock(&shared().notifications).push(message);
        self.post(WM_SHOW_NOTIFICATION);
    }
}

impl UserInterface for Window {
    fn show(&self, view: &View) {
        *lock(&shared().view) = view.clone();
        self.post(WM_SHOW_VIEW);
    }

    fn show_traffic(&self, traffic: &Traffic) {
        *lock(&shared().traffic) = *traffic;
        // it changes every second: do nothing if it is not displayed
        if window::is_open() {
            self.post(WM_SHOW_TRAFFIC);
        }
    }

    fn show_panel(&self, panel: &Panel) {
        *lock(&shared().panel) = panel.clone();
        if window::is_open() {
            self.post(WM_SHOW_PANEL);
        }
    }

    fn notify(&self, message: &str) {
        self.notify(message.to_string());
    }

    fn exit(&self) {
        *lock(&shared().exited) = true;
        shared().exited_changed.notify_all();
        self.post(WM_EXIT);
    }
}

pub fn run() -> ExitCode {
    match try_run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            show_error(&message);
            ExitCode::FAILURE
        }
    }
}

fn try_run() -> Result<(), String> {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let system_language = system::language();
    texts::set_language(system_language);
    let directory = settings::directory().ok_or(t().no_local_appdata)?;
    let saved = Settings::load(&directory);
    if let Ok(Some(settings)) = &saved {
        texts::set_language(settings.language.resolve(system_language));
    }
    let cli = Cli::find().map_err(|err| fill(t().missing_program, &[&err]))?;
    let program = env::current_exe().map_err(|err| fill(t().program_not_found, &[&err]))?;

    // released by the system at the end of the process
    let Some(_lock) = lock_instance(&directory)
        .map_err(|err| fill(t().directory_error, &[&directory.display(), &err]))?
    else {
        // the other instance shows where its icon is
        unsafe {
            let window = FindWindowW(wide(WINDOW_CLASS).as_ptr(), ptr::null());
            if !window.is_null() {
                PostMessageW(window, WM_ALREADY_RUNNING, 0, 0);
            }
        }
        return Ok(());
    };

    let load_error = |err: io::Error| fill(t().load_settings_error, &[&err]);
    let settings = saved.map_err(load_error)?.unwrap_or_default();
    let ignored = ignored_devices::load(&directory).map_err(load_error)?;
    let show_guide = !settings.guide_done;

    let window = create_window().map_err(|err| fill(t().window_error, &[&err]))?;
    let (sender, _) = Controller::start(
        cli,
        program.clone(),
        directory,
        settings,
        ignored,
        system_language,
        Window(window),
    );
    let app = App {
        program,
        window,
        sender,
        taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
    };
    // the messages are only handled by the loop below
    assert!(APP.set(app).is_ok());
    add_icon(window);
    if let Some(app) = APP.get().filter(|_| show_guide) {
        window::open(app, Some(Page::Guide));
    }

    unsafe {
        let mut message: MSG = mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            if !window::handle_key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

/// Return `None` if another instance is running.
fn lock_instance(directory: &Path) -> io::Result<Option<File>> {
    fs::create_dir_all(directory)?;
    let file = File::create(directory.join(LOCK_FILE_NAME))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(err)) => Err(err),
    }
}

fn create_window() -> io::Result<HWND> {
    let class_name = wide(WINDOW_CLASS);
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let mut class: WNDCLASSW = mem::zeroed();
        class.lpfnWndProc = Some(window_procedure);
        class.hInstance = instance;
        class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = CreateWindowExW(
            0,
            class_name.as_ptr(),
            wide(texts::NAME).as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(window)
    }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // the window is created before the application
    let Some(app) = APP.get() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_ICON => match lparam as u32 & 0xffff {
            // the coordinates are signed: the icon may be on a screen at the left of the main one
            NIN_SELECT | NIN_KEYSELECT => window::open(app, None),
            WM_CONTEXTMENU => {
                let position = POINT {
                    x: i32::from(wparam as u16 as i16),
                    y: i32::from((wparam >> 16) as u16 as i16),
                };
                show_menu(app, window, position);
            }
            _ => {}
        },
        WM_COMMAND => execute_command(app, wparam & 0xffff),
        WM_SHOW_VIEW => {
            update_icon(window);
            window::refresh();
        }
        WM_SHOW_TRAFFIC | WM_SHOW_PANEL => window::refresh(),
        WM_SHOW_NOTIFICATION => show_notifications(window),
        WM_ALREADY_RUNNING => Window(window).notify(t().already_running.to_string()),
        WM_DEVICECHANGE => {
            send(app, Event::DeviceChange);
            return 1;
        }
        WM_TIMER if wparam == TIMER_ADD_ICON => {
            KillTimer(window, TIMER_ADD_ICON);
            add_icon(window);
        }
        WM_ENDSESSION if wparam != 0 => {
            // the process may be terminated as soon as this message is handled
            send(app, Event::Quit);
            let exited = lock(&shared().exited);
            let _ =
                shared()
                    .exited_changed
                    .wait_timeout_while(exited, END_SESSION_TIMEOUT, |exited| !*exited);
        }
        WM_EXIT => {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
            DestroyWindow(window);
        }
        WM_DESTROY => PostQuitMessage(0),
        _ if message == app.taskbar_created => add_icon(window),
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    0
}

fn send(app: &App, event: Event) {
    // it fails if the controller is terminated, so the program is about to exit
    let _ = app.sender.send(event);
}

fn show_menu(app: &App, window: HWND, position: POINT) {
    send(app, Event::MenuOpened);
    let view = lock(&shared().view).clone();
    let item = |id: usize, flags: u32, text: &str| {
        // an ampersand would underline the next character
        let text = wide(&text.replace('&', "&&"));
        move |menu: HMENU| unsafe { AppendMenuW(menu, flags, id, text.as_ptr()) }
    };
    let separator = |menu: HMENU| unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
    let autostart = if registry::is_autostart_enabled(&app.program) {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    unsafe {
        let menu = CreatePopupMenu();
        let t = t();
        item(ID_OPEN, MF_STRING, t.open)(menu);
        // displayed in bold: this is what a click on the icon does
        SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
        item(0, MF_DISABLED, &view.text())(menu);
        separator(menu);
        if view.connect {
            item(ID_DISCONNECT, MF_STRING, t.disconnect)(menu);
        } else {
            item(ID_CONNECT, MF_STRING, t.connect)(menu);
        }
        separator(menu);
        item(ID_AUTOSTART, autostart, t.start_with_windows)(menu);
        item(ID_SETTINGS, MF_STRING, t.settings)(menu);
        item(ID_JOURNAL, MF_STRING, t.journal)(menu);
        item(ID_GUIDE, MF_STRING, t.guide)(menu);
        separator(menu);
        item(ID_QUIT, MF_STRING, t.quit)(menu);

        // otherwise, the menu is not closed when the user clicks elsewhere
        SetForegroundWindow(window);
        // the choice is sent by WM_COMMAND
        TrackPopupMenuEx(
            menu,
            TPM_RIGHTBUTTON,
            position.x,
            position.y,
            window,
            ptr::null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}

fn execute_command(app: &'static App, id: usize) {
    match id {
        ID_OPEN => window::open(app, None),
        ID_GUIDE => window::open(app, Some(Page::Guide)),
        ID_SETTINGS => window::open(app, Some(Page::Settings)),
        ID_JOURNAL => window::open(app, Some(Page::Journal)),
        ID_CONNECT => send(app, Event::Connect),
        ID_DISCONNECT => send(app, Event::Disconnect),
        ID_QUIT => send(app, Event::Quit),
        ID_AUTOSTART => {
            set_autostart(app, !registry::is_autostart_enabled(&app.program));
            window::refresh_autostart();
        }
        _ => {}
    }
}

fn set_autostart(app: &App, enabled: bool) {
    if let Err(err) = registry::set_autostart(&app.program, enabled) {
        Window(app.window).notify(fill(t().change_setting_error, &[&err]));
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    data.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = ICON_ID;
    data
}

fn view_data(window: HWND) -> NOTIFYICONDATAW {
    let view = lock(&shared().view).clone();
    let mut data = icon_data(window);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = WM_ICON;
    data.hIcon = create_icon(view.icon(), unsafe { GetSystemMetrics(SM_CXSMICON) });
    copy_text(
        &mut data.szTip,
        &format!("{}: {}", texts::NAME, view.text()),
    );
    data
}

/// Add the icon if it does not exist yet, and try again later if this fails.
fn add_icon(window: HWND) {
    let mut data = view_data(window);
    unsafe {
        let shown = notification_icon::show(|request| {
            let request = match request {
                Request::Add => NIM_ADD,
                Request::Modify => NIM_MODIFY,
            };
            Shell_NotifyIconW(request, &data) != 0
        });
        if shown {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        } else {
            SetTimer(window, TIMER_ADD_ICON, ADD_ICON_INTERVAL_MS, None);
        }
        // the taskbar has its own copy
        DestroyIcon(data.hIcon);
    }
}

fn update_icon(window: HWND) {
    let data = view_data(window);
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &data);
        DestroyIcon(data.hIcon);
    }
}

fn show_notifications(window: HWND) {
    let messages = mem::take(&mut *lock(&shared().notifications));
    for message in messages {
        let mut data = icon_data(window);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_NONE;
        copy_text(&mut data.szInfoTitle, texts::NAME);
        copy_text(&mut data.szInfo, &message);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }
}

/// Return a null handle on failure: there is no image in that case, but everything else works.
fn create_icon(icon: Icon, size: i32) -> HICON {
    const BITMAP_HEADER_SIZE: usize = 40;
    const ICON_VERSION: u32 = 0x0003_0000;
    const IS_ICON: BOOL = 1;
    let size = size.clamp(16, 256) as usize;

    // the format of an image in a file .ico: a header, the colors, then a mask (not used, because the
    // colors have a transparency)
    let mut image = Vec::new();
    for value in [BITMAP_HEADER_SIZE as u32, size as u32, 2 * size as u32] {
        image.extend(value.to_le_bytes());
    }
    image.extend(1u16.to_le_bytes()); // planes
    image.extend(32u16.to_le_bytes()); // bits per pixel
    image.resize(BITMAP_HEADER_SIZE, 0);
    // the first row is at the bottom
    for row in icon.draw(size).chunks(size * 4).rev() {
        image.extend(row);
    }
    let mask_row_size = size.div_ceil(32) * 4;
    image.resize(image.len() + mask_row_size * size, 0);

    unsafe {
        CreateIconFromResourceEx(
            image.as_ptr(),
            image.len() as u32,
            IS_ICON,
            ICON_VERSION,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
    }
}

fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            wide(message).as_ptr(),
            wide(texts::NAME).as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(iter::once(0)).collect()
}

/// Copy a text to a buffer, truncate it if necessary.
fn copy_text(buffer: &mut [u16], text: &str) {
    buffer.fill(0);
    let mut length = 0;
    for c in text.chars() {
        // keep the final null character
        if length + c.len_utf16() >= buffer.len() {
            break;
        }
        length += c.encode_utf16(&mut buffer[length..]).len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_and_truncate_text() {
        let mut buffer = [1; 6];
        copy_text(&mut buffer, "abc");
        assert_eq!([97, 98, 99, 0, 0, 0], buffer);
        copy_text(&mut buffer, "abcdefgh");
        assert_eq!([97, 98, 99, 100, 101, 0], buffer);
        // never keep half of a character
        copy_text(&mut buffer, "abcd😀");
        assert_eq!([97, 98, 99, 100, 0, 0], buffer);
    }

    #[test]
    fn create_icons() {
        for icon in [Icon::Stopped, Icon::Waiting, Icon::Connected, Icon::Problem] {
            let handle = create_icon(icon, 16);
            assert!(!handle.is_null());
            unsafe { DestroyIcon(handle) };
        }
    }
}
