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

//! The state of the window itself: the current page, and what the user is writing.

use crate::controller::{Change, Event};
use crate::journal::Summary;
use crate::settings::{LanguageChoice, Options, Settings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Main,
    Guide,
    Settings,
    Journal,
}

/// The explanations of the guide depend on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brand {
    Samsung,
    Xiaomi,
    Pixel,
    Other,
}

/// A text that the user may write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Dns,
    Port,
    Routes,
}

/// What a control does when it is activated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Connect,
    Disconnect,
    Switch { serial: String, on: bool },
    Show(Page),
    SelectBrand(Brand),
    OfferAdb,
    AcceptAdb,
    CancelAdb,
    OpenUrl(String),
    Retry,
    SetAutostart(bool),
    SetReconnect(bool),
    SetLanguage(LanguageChoice),
    SetDnsAutomatic(bool),
    SetIpv6(bool),
    SetJournal(bool),
    ShowAdvanced(bool),
    Save,
    Apply { reconnect: bool },
    CancelSave,
    LoadJournal(Option<u32>),
}

/// What the user interface must do after a command.
#[derive(Debug, PartialEq)]
pub enum Effect {
    Send(Event),
    /// This setting is owned by the system.
    SetAutostart(bool),
    OpenUrl(String),
}

/// What the controller displays in the other pages than the main one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panel {
    pub settings: Settings,
    pub saving: Saving,
    pub adb: AdbInstall,
    pub journal: Option<JournalView>,
}

/// The state of the options written by the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Saving {
    #[default]
    Idle,
    /// `gnirehtet` is checking them.
    Checking,
    /// The error of `gnirehtet`.
    Refused(String),
    /// They are valid, but using them now interrupts the connection.
    Confirm,
    Saved,
    /// Saved, but the current connection still uses the previous ones.
    SavedForLater,
}

/// The installation of adb.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AdbInstall {
    #[default]
    Idle,
    Loading,
    /// What `gnirehtet install-adb` displays before asking for a confirmation.
    Offer(String),
    Installing,
    Failed(String),
}

impl AdbInstall {
    /// The address of the license, which is the last one of the text.
    pub fn license_url(offer: &str) -> Option<&str> {
        offer
            .split_whitespace()
            .rfind(|word| word.starts_with("https://"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct JournalView {
    pub days: Option<u32>,
    pub content: JournalContent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum JournalContent {
    Loading,
    Failed(String),
    Ready(Summary),
}

/// The options, while the user is changing them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    pub dns_automatic: bool,
    pub dns: String,
    pub port: String,
    pub routes: String,
    pub ipv6: bool,
    pub journal: bool,
}

impl Form {
    fn new(options: &Options) -> Self {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        Self {
            dns_automatic: options.dns.is_none(),
            dns: text(&options.dns),
            port: text(&options.port),
            routes: text(&options.routes),
            ipv6: options.ipv6,
            journal: options.journal,
        }
    }

    /// The values are not checked here. The spaces are accepted, for example after the commas.
    fn options(&self) -> Options {
        let compact = |text: &str| text.split_whitespace().collect::<String>();
        let optional = |text: &str| Some(compact(text)).filter(|text| !text.is_empty());
        Options {
            // an empty list is an error reported by gnirehtet
            dns: (!self.dns_automatic).then(|| compact(&self.dns)),
            port: optional(&self.port),
            routes: optional(&self.routes),
            ipv6: self.ipv6,
            journal: self.journal,
        }
    }

    pub fn text(&self, field: Field) -> &str {
        match field {
            Field::Dns => &self.dns,
            Field::Port => &self.port,
            Field::Routes => &self.routes,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pages {
    pub page: Page,
    pub brand: Option<Brand>,
    pub form: Form,
    pub advanced: bool,
}

/// The period of the usage journal which is displayed first.
pub const DEFAULT_DAYS: Option<u32> = Some(7);

impl Pages {
    /// Handle a command.
    pub fn execute(&mut self, command: Command, panel: &Panel) -> Vec<Effect> {
        let event = match command {
            Command::Connect => Event::Connect,
            Command::Disconnect => Event::Disconnect,
            Command::Switch { serial, on } => Event::Switch { serial, on },
            Command::Show(page) => return self.show(page, panel),
            Command::SelectBrand(brand) => {
                self.brand = Some(brand);
                return Vec::new();
            }
            Command::OfferAdb => Event::OfferAdb,
            Command::AcceptAdb => Event::AcceptAdb,
            Command::CancelAdb => Event::CancelAdb,
            Command::OpenUrl(url) => return vec![Effect::OpenUrl(url)],
            Command::Retry => Event::Retry,
            Command::SetAutostart(enabled) => return vec![Effect::SetAutostart(enabled)],
            Command::SetReconnect(enabled) => Event::Change(Change::Reconnect(enabled)),
            Command::SetLanguage(language) => Event::Change(Change::Language(language)),
            Command::SetDnsAutomatic(value) => {
                self.form.dns_automatic = value;
                return self.edited(panel);
            }
            Command::SetIpv6(value) => {
                self.form.ipv6 = value;
                return self.edited(panel);
            }
            Command::SetJournal(value) => {
                self.form.journal = value;
                return self.edited(panel);
            }
            Command::ShowAdvanced(value) => {
                self.advanced = value;
                return Vec::new();
            }
            Command::Save => Event::SaveOptions(self.form.options()),
            Command::Apply { reconnect } => Event::ApplyOptions { reconnect },
            Command::CancelSave => Event::CancelOptions,
            Command::LoadJournal(days) => Event::LoadJournal(days),
        };
        vec![Effect::Send(event)]
    }

    fn show(&mut self, page: Page, panel: &Panel) -> Vec<Effect> {
        let previous = std::mem::replace(&mut self.page, page);
        let mut events = Vec::new();
        if (previous == Page::Guide) != (page == Page::Guide) {
            events.push(Event::GuideOpened(page == Page::Guide));
        }
        match page {
            Page::Settings => {
                // what was not saved is lost
                self.form = Form::new(&panel.settings.options);
                self.advanced = !self.form.port.is_empty() || !self.form.routes.is_empty();
                events.push(Event::CancelOptions);
            }
            Page::Journal => events.push(Event::LoadJournal(DEFAULT_DAYS)),
            Page::Main | Page::Guide => {}
        }
        events.into_iter().map(Effect::Send).collect()
    }

    /// The user wrote something.
    pub fn write(&mut self, field: Field, text: String, panel: &Panel) -> Vec<Effect> {
        match field {
            Field::Dns => self.form.dns = text,
            Field::Port => self.form.port = text,
            Field::Routes => self.form.routes = text,
        }
        self.edited(panel)
    }

    /// The previous result is not about the current values anymore. In particular, the user must not
    /// confirm other values than the displayed ones.
    fn edited(&self, panel: &Panel) -> Vec<Effect> {
        if panel.saving == Saving::Idle {
            Vec::new()
        } else {
            vec![Effect::Send(Event::CancelOptions)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(event: Event) -> Vec<Effect> {
        vec![Effect::Send(event)]
    }

    #[test]
    fn edit_and_save_options() {
        let mut panel = Panel::default();
        let mut pages = Pages::default();
        let effects = pages.execute(Command::Show(Page::Settings), &panel);
        assert_eq!(send(Event::CancelOptions), effects);
        assert!(pages.form.dns_automatic && pages.form.journal && !pages.advanced);
        // nothing changed
        assert_eq!(
            send(Event::SaveOptions(Options::default())),
            pages.execute(Command::Save, &panel)
        );

        pages.execute(Command::SetDnsAutomatic(false), &panel);
        pages.write(Field::Dns, " 1.1.1.1, 8.8.8.8 ".into(), &panel);
        pages.write(Field::Port, " ".into(), &panel);
        pages.execute(Command::SetIpv6(true), &panel);
        let options = Options {
            dns: Some("1.1.1.1,8.8.8.8".into()),
            ipv6: true,
            ..Options::default()
        };
        assert_eq!(
            send(Event::SaveOptions(options.clone())),
            pages.execute(Command::Save, &panel)
        );

        // the values to confirm must be the displayed ones
        panel.saving = Saving::Confirm;
        assert_eq!(
            send(Event::CancelOptions),
            pages.write(Field::Port, "1".into(), &panel)
        );

        // the page displays what is saved when it is opened again
        panel.settings.options = Options {
            routes: Some("10.0.0.0/8".into()),
            ..options
        };
        pages.execute(Command::Show(Page::Main), &panel);
        pages.execute(Command::Show(Page::Settings), &panel);
        assert_eq!("1.1.1.1,8.8.8.8", pages.form.text(Field::Dns));
        assert_eq!("", pages.form.text(Field::Port));
        assert!(pages.advanced && !pages.form.dns_automatic);
    }

    #[test]
    fn empty_list_of_dns_servers() {
        let form = Form {
            dns_automatic: false,
            ..Form::default()
        };
        // gnirehtet reports the error
        assert_eq!(Some(String::new()), form.options().dns);
    }

    #[test]
    fn notify_when_the_guide_is_displayed() {
        let panel = Panel::default();
        let mut pages = Pages::default();
        let mut show = |page| pages.execute(Command::Show(page), &panel);
        assert_eq!(send(Event::GuideOpened(true)), show(Page::Guide));
        assert!(show(Page::Guide).is_empty());
        assert_eq!(send(Event::GuideOpened(false)), show(Page::Main));
        assert_eq!(send(Event::LoadJournal(Some(7))), show(Page::Journal));
    }

    #[test]
    fn find_license() {
        let offer =
            "  URL: https://dl.google.com/a.zip\nyou accept:\n  https://example.org/terms\n\
                     Note that adb is already available: C:\\adb.exe\n";
        let url = AdbInstall::license_url(offer);
        assert_eq!(Some("https://example.org/terms"), url);
        assert_eq!(None, AdbInstall::license_url("http://127.0.0.1/a.zip"));
    }
}
