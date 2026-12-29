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

//! All the texts displayed by this program, so that they can be translated.
//!
//! The descriptions of the problems and their solutions come from `gnirehtet status --json`.

use std::fmt::Display;

pub const NAME: &str = "gnirehtet";

// menu
pub const OPEN: &str = "Open gnirehtet";
pub const CONNECT: &str = "Connect";
pub const DISCONNECT: &str = "Disconnect";
pub const START_WITH_WINDOWS: &str = "Start with Windows";
pub const OPEN_JOURNAL: &str = "Open journal summary";
pub const QUIT: &str = "Quit";

// global state
pub const STOPPED: &str = "Disconnected";
pub const STARTING: &str = "Connecting…";
pub const STOPPING: &str = "Disconnecting…";
pub const NO_DEVICE: &str = "Waiting for a device";
pub const ALL_DEVICES_OFF: &str = "All the devices are switched off";

pub fn connected(count: usize, issue: Option<&str>) -> String {
    let plural = if count > 1 { "s" } else { "" };
    let mut text = format!("Connected ({} device{})", count, plural);
    if let Some(issue) = issue {
        text.push_str(&format!(". {}", issue));
    }
    text
}

pub fn problem(message: &str) -> String {
    format!("Problem: {}", message)
}

// problems summarized in the tooltip of the icon
pub const ADB_NOT_FOUND: &str = "adb is not found, execute 'gnirehtet install-adb'";
pub const ADB_ERROR: &str = "adb does not work, execute 'gnirehtet status'";
pub const RELAY_NOT_LISTENING: &str = "the relay server does not answer";
pub const UNEXPECTED_STOP: &str = "gnirehtet stopped unexpectedly";
pub const UNAUTHORIZED: &str = "accept the USB debugging request on the device";
pub const OFFLINE: &str = "the device is offline, plug it again";
pub const NOT_INSTALLED: &str = "the application is not installed";
pub const NOT_COMPATIBLE: &str = "the version of the application is not the expected one";
pub const VPN_NOT_STARTED: &str =
    "the VPN is not started, unlock the device and accept the request";
pub const TUNNEL_MISSING: &str = "the tunnel is not set up";
pub const NO_ANSWER: &str = "the device does not answer";

pub fn device_state(state: &str) -> String {
    format!("the state of the device is '{}'", state)
}

// window
pub const DOWNLOAD: &str = "Download";
pub const UPLOAD: &str = "Upload";
pub const NO_SPEED: &str = "–";
pub const DEVICES: &str = "Devices";
pub const PROBLEMS: &str = "Problems";
pub const CHECKING_DEVICES: &str = "Looking for devices…";
pub const NO_DEVICE_CONNECTED: &str = "No device is connected to this computer";

// state of a device
pub const DEVICE_CONNECTED: &str = "Connected";
pub const DEVICE_CONNECTING: &str = "Connecting…";
pub const DEVICE_NOT_CONNECTED: &str = "Not connected";
pub const DEVICE_OFF: &str = "Switched off";
pub const DEVICE_OFF_ACTIVE: &str = "Switched off, but its VPN is still active";
pub const DEVICE_READY: &str = "Ready";
pub const DEVICE_NOT_READY: &str = "Not ready";
pub const DEVICE_ACTIVE: &str = "Its VPN is already active";

/// The name of a device, with its serial if several ones have the same name.
pub fn device_with_serial(name: &str, serial: &str) -> String {
    format!("{} ({})", name, serial)
}

/// Read by the screen readers for the switch of a device.
pub fn switch(device: &str, on: bool) -> String {
    format!("{}: {}", device, if on { "on" } else { "off" })
}

pub fn about_device(device: &str, message: &str) -> String {
    format!("{}: {}", device, message)
}

pub fn session_total(bytes: u64) -> String {
    format!("{} in this session", size(bytes))
}

pub fn speed(bytes_per_second: u64) -> String {
    format!("{}/s", size(bytes_per_second))
}

fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{} B", bytes);
    }
    let mut value = bytes as f64 / 1000.0;
    if value < 999.5 {
        return format!("{:.0} KB", value);
    }
    for unit in ["MB", "GB"] {
        value /= 1000.0;
        if value < 999.95 {
            return format!("{:.1} {}", value, unit);
        }
    }
    format!("{:.1} TB", value / 1000.0)
}

// notifications and errors
pub const FIRST_START: &str = "Click this icon to open its window, then choose Connect.";
pub const ALREADY_RUNNING: &str = "gnirehtet is already running here.";
pub const NO_LOCAL_APPDATA: &str = "The variable LOCALAPPDATA is not defined";

pub fn missing_program<E: Display>(err: E) -> String {
    format!(
        "{}.\n\nThis program only controls gnirehtet: keep it in the same directory as \
         gnirehtet.exe and gnirehtet.apk.",
        err
    )
}

pub fn program_not_found<E: Display>(err: E) -> String {
    format!("Cannot find this program: {}", err)
}

pub fn directory_error<D: Display, E: Display>(directory: D, err: E) -> String {
    format!("Cannot use the directory {}: {}", directory, err)
}

pub fn load_settings_error<E: Display>(err: E) -> String {
    format!("Cannot read the settings: {}", err)
}

pub fn save_settings_error<E: Display>(err: E) -> String {
    format!("Could not save the settings: {}", err)
}

pub fn change_setting_error<E: Display>(err: E) -> String {
    format!("Could not change this setting: {}", err)
}

pub fn window_error<E: Display>(err: E) -> String {
    format!("Cannot create a window: {}", err)
}

pub fn journal_error<E: Display>(err: E) -> String {
    format!("Could not open the journal summary: {}", err)
}

pub fn start_error<E: Display>(err: E) -> String {
    format!("could not start gnirehtet: {}", err)
}

pub fn not_stopped(devices: &str) -> String {
    format!(
        "the VPN may still be active on {}: stop it from its notification",
        devices
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        for (bytes, expected) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1 KB"),
            (23_400, "23 KB"),
            (999_499, "999 KB"),
            (999_500, "1.0 MB"),
            (23_449_000, "23.4 MB"),
            (999_949_999, "999.9 MB"),
            (999_950_000, "1.0 GB"),
            (5_000_000_000_000, "5.0 TB"),
        ] {
            assert_eq!(expected, size(bytes), "{}", bytes);
        }
    }
}
