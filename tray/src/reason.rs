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

//! Why something does not work. It does not contain any text of this program, so that it is displayed in
//! the current language.

use crate::texts::{self, fill, t};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    AdbNotFound,
    AdbError,
    RelayNotListening,
    UnexpectedStop,
    Unauthorized,
    Offline,
    DeviceState(String),
    NotInstalled,
    NotCompatible,
    VpnNotStarted,
    TunnelMissing,
    NoAnswer,
    /// The message comes from the command line, so it is in English.
    Cli(String),
    StartError(String),
    StatusError(String),
    SaveError(String),
    /// The VPN of these devices may still be active.
    NotStopped(String),
    /// It is about one of the devices.
    OnDevice(String, Box<Reason>),
}

impl Reason {
    pub fn text(&self) -> String {
        let t = t();
        match self {
            Reason::AdbNotFound => t.adb_not_found.into(),
            Reason::AdbError => t.adb_error.into(),
            Reason::RelayNotListening => t.relay_not_listening.into(),
            Reason::UnexpectedStop => t.unexpected_stop.into(),
            Reason::Unauthorized => t.unauthorized.into(),
            Reason::Offline => t.offline.into(),
            Reason::DeviceState(state) => fill(t.device_state, &[state]),
            Reason::NotInstalled => t.not_installed.into(),
            Reason::NotCompatible => t.not_compatible.into(),
            Reason::VpnNotStarted => t.vpn_not_started.into(),
            Reason::TunnelMissing => t.tunnel_missing.into(),
            Reason::NoAnswer => t.no_answer.into(),
            Reason::Cli(message) => fill(t.from_cli, &[message]),
            Reason::StartError(err) => fill(t.start_error, &[err]),
            Reason::StatusError(err) => fill(t.status_error, &[err]),
            Reason::SaveError(err) => fill(t.save_settings_error, &[err]),
            Reason::NotStopped(devices) => {
                let devices = if devices.is_empty() {
                    t.some_device
                } else {
                    devices
                };
                fill(t.not_stopped, &[&devices])
            }
            Reason::OnDevice(device, reason) => texts::about_device(device, &reason.text()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texts::{set_language, Language};

    #[test]
    fn follow_the_language() {
        let reason = Reason::OnDevice("Phone".into(), Box::new(Reason::Offline));
        let error = Reason::Cli("cannot listen".into());
        assert_eq!("Phone: the device is offline, plug it again", reason.text());
        assert_eq!("cannot listen", error.text());
        assert!(Reason::NotStopped(String::new())
            .text()
            .contains("on a device"));
        set_language(Language::Spanish);
        assert!(reason
            .text()
            .starts_with("Phone: el dispositivo no responde"));
        // an English message is introduced as a quotation
        assert_eq!("gnirehtet indica «cannot listen»", error.text());
    }
}
