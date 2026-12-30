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

//! The content of the window, from top to bottom. The user interface only has to lay it out.

use crate::guide::{Detail, Progress, Step, STEPS};
use crate::icon::Icon;
use crate::journal::{Summary, Time, Totals};
use crate::machine::{Link, ProblemView, View};
use crate::pages::{
    AdbInstall, Brand, Command, Field, JournalContent, JournalView, Page, Pages, Panel, Saving,
    DEFAULT_DAYS,
};
use crate::settings::LanguageChoice;
use crate::texts::{self, fill, t};
use crate::traffic::Traffic;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On the left of the next item.
    Icon(Icon),
    Title,
    Button {
        command: Command,
        /// The main action of the page.
        primary: bool,
        /// On the same row as the previous button, if there is enough space.
        inline: bool,
    },
    /// Title of a section.
    Heading,
    Text,
    /// A less important text.
    Note,
    /// On the right of the next item. The command is the one executed when it is activated.
    Switch {
        on: bool,
        command: Command,
    },
    /// One of several choices. The text also indicates whether it is selected, the label does not.
    Choice {
        selected: bool,
        label: String,
        command: Command,
    },
    /// The user may change the text.
    Input(Field),
    /// The items of the two columns are on the same row.
    Column {
        right: bool,
        style: ColumnStyle,
    },
    /// A cell of the table of the journal.
    Cell {
        column: usize,
        header: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnStyle {
    Label,
    Value,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Identify the item when the content changes, so that it is updated instead of being replaced.
    pub key: String,
    pub kind: Kind,
    /// Also read by the screen readers.
    pub text: String,
}

/// The widths of the columns of the table, in percent.
pub const CELL_WIDTHS: [i32; 5] = [32, 22, 18, 17, 11];

/// What must be displayed.
pub struct Content<'a> {
    pub view: &'a View,
    pub traffic: &'a Traffic,
    pub panel: &'a Panel,
    pub pages: &'a Pages,
    /// This program is started with the session.
    pub autostart: bool,
    /// Convert a time from UTC.
    pub to_local: &'a dyn Fn(Time) -> Time,
}

#[derive(Default)]
struct Items(Vec<Item>);

impl Items {
    fn add<K: Into<String>, T: Into<String>>(&mut self, key: K, kind: Kind, text: T) {
        self.0.push(Item {
            key: key.into(),
            kind,
            text: text.into(),
        });
    }

    /// The key is derived from the position: this is sufficient for a text which rarely changes.
    fn text<T: Into<String>>(&mut self, text: T) {
        self.add(format!("text-{}", self.0.len()), Kind::Text, text);
    }

    fn note<T: Into<String>>(&mut self, text: T) {
        self.add(format!("note-{}", self.0.len()), Kind::Note, text);
    }

    fn heading(&mut self, text: &str) {
        self.add(format!("heading-{}", text), Kind::Heading, text);
    }

    fn button(&mut self, key: &str, text: &str, command: Command, primary: bool, inline: bool) {
        let kind = Kind::Button {
            command,
            primary,
            inline,
        };
        self.add(key, kind, text);
    }

    /// The name of the setting is displayed on the left of its switch.
    fn switch(&mut self, key: &str, name: &str, on: bool, command: Command) {
        self.add(key, Kind::Switch { on, command }, texts::switch(name, on));
        self.add(format!("{}-name", key), Kind::Text, name);
    }

    fn choice(&mut self, key: &str, label: &str, selected: bool, command: Command) {
        let text = if selected {
            fill(t().selected, &[&label])
        } else {
            label.to_string()
        };
        let kind = Kind::Choice {
            selected,
            label: label.to_string(),
            command,
        };
        self.add(key, kind, text);
    }

    fn page_title(&mut self, title: &str) {
        self.button("back", t().back, Command::Show(Page::Main), false, false);
        self.add("page-title", Kind::Title, title);
    }
}

/// Whether the end of the page must be displayed, because the user must read what is new there.
pub fn show_end(page: Page, previous: &Saving, saving: &Saving) -> bool {
    page == Page::Settings
        && previous != saving
        && !matches!(saving, Saving::Idle | Saving::Checking)
}

/// Return the content of the window.
pub fn items(content: &Content) -> Vec<Item> {
    let mut items = Items::default();
    match content.pages.page {
        Page::Main => main_page(&mut items, content),
        Page::Guide => guide_page(&mut items, content),
        Page::Settings => settings_page(&mut items, content),
        Page::Journal => journal_page(&mut items, content),
    }
    items.0
}

fn main_page(items: &mut Items, content: &Content) {
    let (t, view, traffic) = (t(), content.view, content.traffic);
    items.add("icon", Kind::Icon(view.icon()), "");
    items.add("title", Kind::Title, view.text());
    if view.connect {
        items.button("connect", t.disconnect, Command::Disconnect, false, false);
    } else {
        items.button("connect", t.connect, Command::Connect, true, false);
    }

    let speed = |speed: Option<u64>| speed.map_or(texts::UNKNOWN.into(), texts::speed);
    let columns = [
        (t.download, traffic.speeds.map(|s| s.0), traffic.down_total),
        (t.upload, traffic.speeds.map(|s| s.1), traffic.up_total),
    ];
    for style in [ColumnStyle::Label, ColumnStyle::Value, ColumnStyle::Note] {
        for (i, (label, value, total)) in columns.iter().enumerate() {
            let text = match style {
                ColumnStyle::Label => label.to_string(),
                ColumnStyle::Value => speed(*value),
                ColumnStyle::Note => texts::session_total(*total),
            };
            let right = i == 1;
            let key = format!("{:?}-{}", style, i);
            items.add(key, Kind::Column { right, style }, text);
        }
    }

    items.heading(t.devices);
    match &view.devices {
        None => items.add("no-device", Kind::Note, t.checking_devices),
        Some(devices) if devices.is_empty() && view.devices_unknown => {
            items.add("no-device", Kind::Note, t.devices_unknown)
        }
        Some(devices) if devices.is_empty() => {
            items.add("no-device", Kind::Note, t.no_device_connected)
        }
        Some(devices) => {
            for device in devices {
                let serial = &device.serial;
                let command = Command::Switch {
                    serial: serial.clone(),
                    on: !device.on,
                };
                let key = format!("switch-{}", serial);
                items.switch(&key, &device.label, device.on, command);
                items.add(
                    format!("link-{}", serial),
                    Kind::Note,
                    link_text(device.link),
                );
            }
        }
    }

    if !view.problems.is_empty() {
        items.heading(t.problems);
        for (i, problem) in view.problems.iter().enumerate() {
            add_problem(items, i, problem);
        }
    }

    let guide = Command::Show(Page::Guide);
    items.button("open-guide", t.guide, guide, false, false);
    let settings = Command::Show(Page::Settings);
    items.button("open-settings", t.settings, settings, false, true);
    let journal = Command::Show(Page::Journal);
    items.button("open-journal", t.journal, journal, false, true);
}

fn add_problem(items: &mut Items, index: usize, view: &ProblemView) {
    let problem = &view.problem;
    let about = |text: &str| match &view.device {
        Some(device) => texts::about_device(device, text),
        None => text.to_string(),
    };
    let (text_key, hint_key) = (format!("problem-{}", index), format!("hint-{}", index));
    match (
        texts::translate_problem(problem),
        texts::problem_summary(&problem.id),
    ) {
        (Some((message, hint)), _) => {
            items.add(text_key, Kind::Text, about(&message));
            if let Some(hint) = hint {
                items.add(hint_key, Kind::Note, format!("→ {}", hint));
            }
        }
        // in English, the original message is sufficient
        (None, None) => {
            items.add(text_key, Kind::Text, about(&problem.message));
            if let Some(hint) = &problem.hint {
                items.add(hint_key, Kind::Note, format!("→ {}", hint));
            }
        }
        // reported by a more recent version of gnirehtet
        (None, Some(summary)) => {
            items.add(text_key, Kind::Text, about(summary));
            let mut original = problem.message.clone();
            if let Some(hint) = &problem.hint {
                original.push_str(&format!(" → {}", hint));
            }
            let original = fill(t().original_message, &[&original]);
            items.add(hint_key, Kind::Note, original);
        }
    }
}

fn link_text(link: Link) -> &'static str {
    let t = t();
    match link {
        Link::Connected => t.device_connected,
        Link::Connecting => t.device_connecting,
        Link::NotConnected => t.device_not_connected,
        Link::Off => t.device_off,
        Link::OffButActive => t.device_off_active,
        Link::Ready => t.device_ready,
        Link::NotReady => t.device_not_ready,
        Link::AlreadyActive => t.device_active,
    }
}

fn guide_page(items: &mut Items, content: &Content) {
    let t = t();
    items.page_title(t.guide);
    let progress = &content.view.guide;
    items.note(match progress {
        Progress::Checking => t.guide_checking,
        _ => t.guide_intro,
    });
    for (i, step) in STEPS.into_iter().enumerate() {
        let name = match step {
            Step::Adb => t.step_adb,
            Step::Device => t.step_device,
            Step::Authorize => t.step_authorize,
            Step::Install => t.step_install,
            Step::Vpn => t.step_vpn,
            Step::Connect => t.step_connect,
        };
        let (template, kind) = match progress {
            Progress::Done => (t.step_done, Kind::Text),
            Progress::At { step: current, .. } if step < *current => (t.step_done, Kind::Text),
            Progress::At { step: current, .. } if step == *current => {
                (t.step_current, Kind::Heading)
            }
            _ => (t.step_todo, Kind::Note),
        };
        let current = kind == Kind::Heading;
        items.add(
            format!("step-{}", i),
            kind,
            fill(template, &[&(i + 1), &name]),
        );
        if let (true, Progress::At { step, detail }) = (current, progress) {
            explain_step(items, content, *step, detail.as_ref());
        }
    }
    if *progress == Progress::Done {
        items.text(t.guide_done);
        items.note(t.guide_done_note);
        items.button("finish", t.finish, Command::Show(Page::Main), true, false);
    }
}

fn explain_step(items: &mut Items, content: &Content, step: Step, detail: Option<&Detail>) {
    let (t, view) = (t(), content.view);
    match step {
        Step::Adb => {
            if let Some(Detail::AdbError(err)) = detail {
                let (message, hint) = texts::translate_problem(err)
                    .unwrap_or_else(|| (err.message.clone(), err.hint.clone()));
                items.text(fill(t.adb_error_help, &[&message]));
                if let Some(hint) = hint {
                    items.note(format!("→ {}", hint));
                }
            } else {
                items.text(t.adb_help);
            }
            explain_adb_install(items, &content.panel.adb);
        }
        Step::Device if detail == Some(&Detail::AllDevicesOff) => items.text(t.all_off_help),
        Step::Device => explain_debugging(items, content.pages.brand),
        Step::Authorize => {
            if let Some(Detail::DeviceState(state)) = detail {
                items.text(fill(t.offline_help, &[state]));
            } else {
                items.text(t.authorize_help);
                items.note(t.authorize_note);
            }
        }
        Step::Install => {
            items.text(t.install_help);
            items.note(t.install_note);
            if view.is_connecting() {
                items.add("installing", Kind::Text, t.installing);
            }
            add_attempt(items, view, t.install);
        }
        Step::Vpn => {
            items.text(t.vpn_help);
            items.note(t.vpn_note);
            add_attempt(items, view, t.connect);
        }
        Step::Connect => {
            items.text(t.connect_help);
            add_attempt(items, view, t.connect);
        }
    }
}

/// The application is installed and started by the connection.
fn add_attempt(items: &mut Items, view: &View, connect: &str) {
    let t = t();
    if !view.connect {
        items.button("attempt", connect, Command::Connect, true, false);
    } else if !view.is_connecting() {
        if let Some(error) = &view.last_error {
            items.add("last-error", Kind::Note, fill(t.last_error, &[error]));
        }
        items.button("attempt", t.ask_again, Command::Retry, true, false);
    }
}

fn explain_adb_install(items: &mut Items, install: &AdbInstall) {
    let t = t();
    match install {
        AdbInstall::Loading => items.add("adb-loading", Kind::Note, t.adb_loading),
        AdbInstall::Installing => items.add("adb-installing", Kind::Text, t.adb_installing),
        AdbInstall::Offer(offer) => {
            items.text(t.adb_conditions);
            items.add("adb-offer", Kind::Note, offer.trim_end());
            if let Some(url) = AdbInstall::license_url(offer) {
                let command = Command::OpenUrl(url.to_string());
                items.button("adb-license", t.adb_open_license, command, false, false);
            }
            // not the main action: it must be a deliberate choice
            items.button("adb-accept", t.adb_accept, Command::AcceptAdb, false, false);
            items.button("adb-cancel", t.cancel, Command::CancelAdb, false, true);
        }
        AdbInstall::Idle | AdbInstall::Failed(_) => {
            if let AdbInstall::Failed(err) = install {
                items.add("adb-error", Kind::Text, fill(t.adb_failed, &[err]));
            }
            items.button("adb-get", t.adb_offer, Command::OfferAdb, true, false);
            items.note(t.adb_offer_note);
        }
    }
}

fn explain_debugging(items: &mut Items, brand: Option<Brand>) {
    let t = t();
    items.text(t.device_help_1);
    items.text(t.device_help_2);
    let brands = [
        ("samsung", Brand::Samsung, t.brand_samsung),
        ("xiaomi", Brand::Xiaomi, t.brand_xiaomi),
        ("pixel", Brand::Pixel, t.brand_pixel),
        ("other", Brand::Other, t.brand_other),
    ];
    for (key, value, name) in brands {
        let command = Command::SelectBrand(value);
        items.choice(
            &format!("brand-{}", key),
            name,
            brand == Some(value),
            command,
        );
    }
    let Some(brand) = brand else {
        return;
    };
    let (developer, debugging) = match brand {
        Brand::Samsung => (t.samsung_developer, t.samsung_debugging),
        Brand::Xiaomi => (t.xiaomi_developer, t.xiaomi_debugging),
        Brand::Pixel => (t.pixel_developer, t.pixel_debugging),
        Brand::Other => (t.other_developer, t.other_debugging),
    };
    items.add("developer", Kind::Text, developer);
    items.text(t.device_help_3);
    items.add("debugging", Kind::Text, debugging);
    items.note(t.device_help_4);
}

fn settings_page(items: &mut Items, content: &Content) {
    let t = t();
    let (panel, pages, view) = (content.panel, content.pages, content.view);
    let (settings, form) = (&panel.settings, &pages.form);
    items.page_title(t.settings);

    items.heading(t.general);
    let command = Command::SetAutostart(!content.autostart);
    items.switch(
        "autostart",
        t.start_with_windows,
        content.autostart,
        command,
    );
    let command = Command::SetReconnect(!settings.reconnect);
    items.switch(
        "reconnect",
        t.reconnect_at_start,
        settings.reconnect,
        command,
    );
    items.note(t.reconnect_note);
    items.text(t.language);
    for (key, choice, name) in [
        ("system", LanguageChoice::System, t.language_windows),
        ("en", LanguageChoice::English, t.language_english),
        ("es", LanguageChoice::Spanish, t.language_spanish),
    ] {
        let selected = settings.language == choice;
        let command = Command::SetLanguage(choice);
        items.choice(&format!("language-{}", key), name, selected, command);
    }

    items.heading(t.connection);
    items.text(t.dns);
    for (automatic, name) in [(true, t.dns_automatic), (false, t.dns_custom)] {
        let selected = form.dns_automatic == automatic;
        let command = Command::SetDnsAutomatic(automatic);
        items.choice(&format!("dns-{}", automatic), name, selected, command);
    }
    let input = |items: &mut Items, field| {
        items.add(format!("{:?}", field), Kind::Input(field), form.text(field));
    };
    if !form.dns_automatic {
        input(items, Field::Dns);
    }
    items.switch("ipv6", t.ipv6, form.ipv6, Command::SetIpv6(!form.ipv6));
    let ipv6_note = match view.ipv6 {
        Some(Err(ref err)) => {
            // without the punctuation nor the number added to the message of the system
            let reason = err.split(" (os error").next().unwrap_or(err);
            fill(t.ipv6_unavailable, &[&reason.trim_end_matches('.')])
        }
        Some(Ok(())) => t.ipv6_available.to_string(),
        None => t.ipv6_note.to_string(),
    };
    items.add("ipv6-note", Kind::Note, ipv6_note);
    let command = Command::SetJournal(!form.journal);
    items.switch("use-journal", t.use_journal, form.journal, command);
    items.note(t.use_journal_note);
    let command = Command::ShowAdvanced(!pages.advanced);
    items.switch("advanced", t.advanced, pages.advanced, command);
    if pages.advanced {
        items.add("port-label", Kind::Text, t.port);
        input(items, Field::Port);
        items.add("routes-label", Kind::Text, t.routes);
        input(items, Field::Routes);
    }

    let save = |items: &mut Items| items.button("save", t.save, Command::Save, true, false);
    match &panel.saving {
        Saving::Checking => {
            save(items);
            items.add("saving", Kind::Note, t.saving);
        }
        Saving::Confirm => {
            items.add("confirm", Kind::Text, t.confirm_restart);
            let now = Command::Apply { reconnect: true };
            items.button("reconnect-now", t.reconnect_now, now, true, false);
            let later = Command::Apply { reconnect: false };
            items.button("apply-later", t.apply_later, later, false, false);
            items.button("cancel-save", t.cancel, Command::CancelSave, false, true);
        }
        Saving::Refused(err) => {
            items.add("refused", Kind::Text, t.refused);
            items.add("refused-error", Kind::Note, err);
            save(items);
        }
        Saving::Idle => save(items),
        Saving::Saved => {
            save(items);
            items.add("saved", Kind::Note, t.saved);
        }
        Saving::SavedForLater => {
            save(items);
            items.add("saved", Kind::Note, t.saved_for_later);
        }
    }
}

fn journal_page(items: &mut Items, content: &Content) {
    let t = t();
    items.page_title(t.journal);
    let journal = content.panel.journal.as_ref();
    let days = journal.map_or(DEFAULT_DAYS, |journal| journal.days);
    for (key, value, name) in [
        ("week", Some(7), t.last_7_days),
        ("all", None, t.whole_journal),
    ] {
        let command = Command::LoadJournal(value);
        items.choice(&format!("period-{}", key), name, days == value, command);
    }
    if !content.panel.settings.options.journal {
        items.add("disabled", Kind::Note, t.journal_disabled);
    }
    match journal {
        None
        | Some(JournalView {
            content: JournalContent::Loading,
            ..
        }) => items.add("loading", Kind::Note, t.journal_loading),
        Some(JournalView {
            content: JournalContent::Failed(err),
            ..
        }) => items.add("failed", Kind::Text, err),
        Some(JournalView {
            content: JournalContent::Ready(summary),
            ..
        }) => summary_items(items, summary, content.to_local),
    }
}

fn summary_items(items: &mut Items, summary: &Summary, to_local: &dyn Fn(Time) -> Time) {
    let t = t();
    let total = &summary.total;
    let Some((start, end)) = total.period else {
        items.add("empty", Kind::Text, t.journal_empty);
        return;
    };
    let range = |(start, end): (Time, Time)| {
        let (start, end) = (to_local(start), to_local(end));
        let same_day = (start.year, start.month, start.day) == (end.year, end.month, end.day);
        let end = if same_day { end.clock() } else { end.text() };
        fill(t.range, &[&start.text(), &end])
    };
    let gap = |seconds: Option<u64>| seconds.map_or(texts::UNKNOWN.into(), texts::duration);
    let reconnections = if total.reconnections == 0 {
        "0".to_string()
    } else {
        fill(
            t.reconnection_times,
            &[
                &total.reconnections,
                &gap(total.median_gap_s),
                &gap(total.max_gap_s),
            ],
        )
    };
    let volume = |bytes, peak| fill(t.volume, &[&texts::size(bytes), &texts::speed(peak)]);
    let resent = fill(
        t.resent_count,
        &[
            &total.resent_packets,
            &total.data_packets,
            &texts::decimal(total.resent_percent, 3),
        ],
    );
    for (name, value) in [
        (t.period, range((start, end))),
        (t.connected_time, texts::duration(total.connected_s)),
        (t.reconnections, reconnections),
        (t.downloaded, volume(total.down_bytes, total.peak_down)),
        (t.uploaded, volume(total.up_bytes, total.peak_up)),
        (t.resent, resent),
        (t.errors, errors_text(total)),
    ] {
        items.text(name);
        items.note(value);
    }

    items.heading(t.by_day);
    let headers = [
        t.column_period,
        t.column_connected,
        t.column_down,
        t.column_up,
        t.column_cuts,
    ];
    for (column, name) in headers.into_iter().enumerate() {
        let header = true;
        items.add(
            format!("head-{}", column),
            Kind::Cell { column, header },
            name,
        );
    }
    // the most recent day first
    for (row, day) in summary.days.iter().rev().enumerate() {
        let cells = [
            day.period.map_or(texts::UNKNOWN.into(), range),
            texts::duration(day.connected_s),
            texts::size(day.down_bytes),
            texts::size(day.up_bytes),
            day.reconnections.to_string(),
        ];
        for (column, text) in cells.into_iter().enumerate() {
            let header = false;
            let key = format!("cell-{}-{}", row, column);
            items.add(key, Kind::Cell { column, header }, text);
        }
    }
    let midnight = to_local(Time {
        hour: 0,
        minute: 0,
        ..end
    });
    items.note(fill(t.local_time, &[&midnight.clock()]));
}

/// The categories are the ones of the command line.
fn errors_text(total: &Totals) -> String {
    if total.errors.is_empty() {
        return t().no_error.to_string();
    }
    let errors: Vec<_> = total
        .errors
        .iter()
        .map(|(category, count)| format!("{} {}", count, category))
        .collect();
    errors.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{DeviceView, Machine, State};
    use crate::status::Problem;
    use crate::texts::{set_language, Language};
    use std::collections::HashSet;

    struct Test {
        view: View,
        traffic: Traffic,
        panel: Panel,
        pages: Pages,
    }

    impl Test {
        fn new(page: Page) -> Self {
            Self {
                view: Machine::default().view(),
                traffic: Traffic::default(),
                panel: Panel::default(),
                pages: Pages {
                    page,
                    ..Pages::default()
                },
            }
        }

        fn at(step: Step, detail: Option<Detail>) -> Self {
            let mut test = Self::new(Page::Guide);
            test.view.guide = Progress::At { step, detail };
            test
        }

        fn items(&self) -> Vec<Item> {
            let items = items(&Content {
                view: &self.view,
                traffic: &self.traffic,
                panel: &self.panel,
                pages: &self.pages,
                autostart: false,
                // UTC-6, which is sufficient for the tests
                to_local: &|time| {
                    if time.hour >= 6 {
                        Time {
                            hour: time.hour - 6,
                            ..time
                        }
                    } else {
                        Time {
                            hour: time.hour + 18,
                            day: time.day - 1,
                            ..time
                        }
                    }
                },
            });
            let keys: HashSet<_> = items.iter().map(|item| &item.key).collect();
            assert_eq!(items.len(), keys.len(), "duplicate key");
            items
        }

        fn texts(&self) -> Vec<String> {
            self.items().into_iter().map(|item| item.text).collect()
        }

        fn has(&self, text: &str) -> bool {
            self.texts().iter().any(|other| other.contains(text))
        }

        /// The commands of the buttons, except the first one ("Back").
        fn commands(&self) -> Vec<Command> {
            self.items()
                .into_iter()
                .filter_map(|item| match item.kind {
                    Kind::Button { command, .. } => Some(command),
                    _ => None,
                })
                .skip(1)
                .collect()
        }
    }

    fn connected() -> Test {
        let mut test = Test::new(Page::Main);
        let device = |serial: &str, on, link| DeviceView {
            serial: serial.to_string(),
            label: format!("Phone {}", serial),
            on,
            link,
        };
        test.view.state = State::Connected {
            count: 1,
            issue: None,
        };
        test.view.connect = true;
        test.view.devices = Some(vec![
            device("A", true, Link::Connected),
            device("B", false, Link::Off),
        ]);
        let problem =
            |id: &str, device: Option<&str>, message: &str, hint: Option<&str>| ProblemView {
                device: device.map(String::from),
                problem: Problem {
                    id: id.to_string(),
                    message: message.to_string(),
                    hint: hint.map(String::from),
                    ..Problem::default()
                },
            };
        test.view.problems = vec![
            problem("vpn", Some("Phone A"), "Message", Some("solution")),
            problem("dns", None, "Other", None),
        ];
        test.traffic = Traffic {
            speeds: Some((21_500_000, 120_000)),
            down_total: 1_200_000_000,
            up_total: 5_000_000,
        };
        test
    }

    #[test]
    fn main_page() {
        let test = connected();
        assert_eq!(
            [
                "",
                "Connected (1 device)",
                "Disconnect",
                "Download",
                "Upload",
                "21.5 MB/s",
                "120 KB/s",
                "1.2 GB in this session",
                "5.0 MB in this session",
                "Devices",
                "Phone A: on",
                "Phone A",
                "Connected",
                "Phone B: off",
                "Phone B",
                "Switched off",
                "Problems",
                "Phone A: Message",
                "→ solution",
                "Other",
                "Setup guide",
                "Settings",
                "Usage journal",
            ],
            test.texts()[..]
        );
        // a switch does the opposite of its state
        let items = test.items();
        for (key, expected) in [("switch-A", false), ("switch-B", true)] {
            let item = items.iter().find(|item| item.key == key).unwrap();
            assert!(
                matches!(&item.kind, Kind::Switch { on, command: Command::Switch { on: target, .. } }
                if *target == expected && *on != expected)
            );
        }
    }

    #[test]
    fn main_page_without_device_nor_problem() {
        let mut test = Test::new(Page::Main);
        let texts = test.texts();
        assert_eq!(["", "Disconnected", "Connect"], texts[..3]);
        assert_eq!(["–", "–"], texts[5..7]);
        assert_eq!(["Devices", t().checking_devices], texts[9..11]);
        test.view.devices = Some(Vec::new());
        assert!(test.has(t().no_device_connected));
        test.view.devices_unknown = true;
        assert!(test.has(t().devices_unknown) && !test.has(t().no_device_connected));
    }

    #[test]
    fn problems_in_spanish() {
        set_language(Language::Spanish);
        let mut test = connected();
        for (view, code, args) in [
            (0, "vpn_inactive", vec![]),
            (1, "dns_no_answer", vec!["8.8.8.8".to_string()]),
        ] {
            let problem = &mut test.view.problems[view].problem;
            (problem.code, problem.args) = (code.to_string(), args);
        }
        let texts = test.texts();
        let start = texts.iter().position(|text| text == "Problemas").unwrap() + 1;
        assert_eq!(
            [
                "Phone A: La VPN no está activa en el teléfono",
                "→ Ejecuta `gnirehtet start` y acepta la solicitud de conexión en el teléfono",
                "El servidor DNS 8.8.8.8 no responde desde este equipo",
            ],
            texts[start..start + 3]
        );
        assert!(!test.has("Mensaje original") && !test.has("Message"));
    }

    #[test]
    fn adb_error_in_the_guide() {
        let mut problem = Problem {
            id: "adb".to_string(),
            message: "adb did not answer".to_string(),
            hint: Some("restart adb".to_string()),
            code: "adb_timeout".to_string(),
            args: vec!["10".to_string()],
        };
        let texts = |problem: &Problem| {
            Test::at(Step::Adb, Some(Detail::AdbError(problem.clone()))).texts()
        };
        let has = |texts: &[String], text: &str| texts.iter().any(|other| other.contains(text));
        let english = texts(&problem);
        assert!(has(&english, "adb did not answer") && has(&english, "→ restart adb"));
        set_language(Language::Spanish);
        let spanish = texts(&problem);
        assert!(has(
            &spanish,
            "no funciona: adb no respondió en 10 segundos"
        ));
        assert!(has(&spanish, "→ Desenchufa el teléfono"));
        assert!(!has(&spanish, "adb did not answer"));
        // it is not known: nothing is missing
        problem.code = "other".to_string();
        let unknown = texts(&problem);
        assert!(has(&unknown, "adb did not answer") && has(&unknown, "→ restart adb"));
    }

    /// The messages which are not known are in English: they are introduced as such.
    #[test]
    fn unknown_problems_in_spanish() {
        set_language(Language::Spanish);
        let test = connected();
        let texts = test.texts();
        let start = texts.iter().position(|text| text == "Problemas").unwrap() + 1;
        assert_eq!(
            [
                "Phone A: La VPN no está activa",
                "Mensaje original de gnirehtet, en inglés: Message → solution",
                "Un servidor DNS no responde",
                "Mensaje original de gnirehtet, en inglés: Other",
            ],
            texts[start..start + 4]
        );
    }

    #[test]
    fn guide_steps() {
        let mut test = Test::at(Step::Install, None);
        let texts = test.texts();
        let step = |prefix: &str| texts.iter().filter(|text| text.starts_with(prefix)).count();
        assert_eq!((3, 1, 2), (step("✓"), step("➜"), step("○")));
        assert_eq!([Command::Connect], test.commands()[..]);
        assert!(test.has("Play Protect"));

        // it is in progress
        test.view.connect = true;
        test.view.state = State::Starting;
        assert!(test.commands().is_empty() && test.has(t().installing));
        // it did not work
        test.view.state = State::NoDevice;
        test.view.last_error = Some("INSTALL_FAILED".to_string());
        assert_eq!([Command::Retry], test.commands()[..]);
        assert!(test.has("INSTALL_FAILED"));

        test.view.guide = Progress::Done;
        assert_eq!([Command::Show(Page::Main)], test.commands()[..]);
        test.view.guide = Progress::Checking;
        assert!(test.commands().is_empty() && test.has(t().guide_checking));
    }

    #[test]
    fn explain_each_brand() {
        let mut test = Test::at(Step::Device, None);
        // nothing is supposed about the phone
        assert!(!test.has(t().device_help_3));
        for (brand, text) in [
            (Brand::Samsung, "Auto Blocker"),
            (Brand::Xiaomi, "HyperOS"),
            (Brand::Pixel, "Settings > System > Developer options"),
            (Brand::Other, "The names may differ"),
        ] {
            test.pages.brand = Some(brand);
            assert!(test.has(text) && test.has(t().device_help_3), "{}", text);
        }
        let test = Test::at(Step::Device, Some(Detail::AllDevicesOff));
        assert!(test.has(t().all_off_help) && !test.has(t().device_help_1));
        assert!(Test::at(Step::Authorize, None).has("Allow USB debugging?"));
        let offline = Detail::DeviceState("offline".to_string());
        assert!(Test::at(Step::Authorize, Some(offline)).has("(offline)"));
    }

    /// Nothing is downloaded without displaying the conditions first.
    #[test]
    fn accept_adb_license() {
        let mut test = Test::at(Step::Adb, None);
        assert_eq!([Command::OfferAdb], test.commands()[..]);
        test.panel.adb = AdbInstall::Loading;
        assert!(test.commands().is_empty());
        test.panel.adb = AdbInstall::Offer("URL\nhttps://license\n".to_string());
        assert!(test.has("URL\nhttps://license"));
        assert_eq!(
            [
                Command::OpenUrl("https://license".to_string()),
                Command::AcceptAdb,
                Command::CancelAdb
            ],
            test.commands()[..]
        );
        test.panel.adb = AdbInstall::Installing;
        assert!(test.commands().is_empty());
        test.panel.adb = AdbInstall::Failed("no network".to_string());
        assert!(test.has("no network"));
        assert_eq!([Command::OfferAdb], test.commands()[..]);
    }

    #[test]
    fn settings() {
        let mut test = Test::new(Page::Settings);
        test.pages.form.dns_automatic = true;
        let has_input = |test: &Test, expected| {
            let mut items = test.items().into_iter();
            items.any(|item| item.kind == Kind::Input(expected))
        };
        assert!(!has_input(&test, Field::Dns) && !has_input(&test, Field::Routes));
        assert_eq!([Command::Save], test.commands()[..]);
        test.pages.form.dns_automatic = false;
        test.pages.advanced = true;
        for field in [Field::Dns, Field::Port, Field::Routes] {
            assert!(has_input(&test, field));
        }
        test.view.ipv6 = Some(Err("unreachable. (os error 10051)".to_string()));
        assert!(test.has("only IPv4 will be used (unreachable)"));

        // the message of gnirehtet is not changed
        test.panel.saving = Saving::Refused("Invalid port: 0".to_string());
        assert!(test.texts().contains(&"Invalid port: 0".to_string()));
        // the connection is not interrupted without a confirmation
        test.panel.saving = Saving::Confirm;
        assert_eq!(
            [
                Command::Apply { reconnect: true },
                Command::Apply { reconnect: false },
                Command::CancelSave
            ],
            test.commands()[..]
        );
    }

    /// The result may be below the bottom of the window.
    #[test]
    fn show_result() {
        use Saving::{Checking, Confirm, Idle, Saved};
        assert!(show_end(Page::Settings, &Checking, &Confirm));
        assert!(show_end(Page::Settings, &Confirm, &Saved));
        assert!(!show_end(Page::Settings, &Confirm, &Confirm));
        assert!(!show_end(Page::Settings, &Confirm, &Idle));
        assert!(!show_end(Page::Main, &Checking, &Confirm));
    }

    #[test]
    fn journal() {
        let mut test = Test::new(Page::Journal);
        assert!(test.has(t().journal_loading));
        let summary = crate::journal::tests::testdata();
        let mut show = |summary| {
            test.panel.journal = Some(JournalView {
                days: None,
                content: JournalContent::Ready(summary),
            });
            test.texts()
        };
        let texts = show(summary);
        for expected in [
            "Everything (selected)",
            // the times are local
            "Nov 30, 16:00 – Dec 3, 06:03",
            "3 h 01 min",
            "4 (median 25 s, maximum 1 min 32 s)",
            "1.8 GB (peak 20.0 MB/s)",
            "20 of 100304 (0.020 %)",
            "1 start_client, 2 tunnel",
        ] {
            assert!(texts.contains(&expected.to_string()), "{}", expected);
        }
        assert!(texts.last().unwrap().contains("18:00 here"));
        // the last day is the first one of the table
        let row = texts.iter().position(|text| text == "Cuts").unwrap() + 1;
        assert_eq!(
            [
                "Dec 3, 04:00 – 06:03",
                "21 min 59 s",
                "3.0 MB",
                "120.0 MB",
                "3"
            ],
            texts[row..row + 5]
        );
        assert!(show(Summary::default()).contains(&t().journal_empty.to_string()));
    }

    /// Every page is displayed in every language.
    #[test]
    fn all_pages_in_spanish() {
        set_language(Language::Spanish);
        for page in [Page::Guide, Page::Settings, Page::Journal] {
            let texts = Test::new(page).texts();
            assert_eq!("Volver", texts[0]);
        }
    }
}
