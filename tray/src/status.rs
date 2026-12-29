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

//! The report printed by `gnirehtet status --json` (its format is documented in `DEVELOP.md`).

use crate::json::Value;

const SCHEMA: u32 = 1;
/// State of a device which is usable via adb.
const DEVICE_READY: &str = "device";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub adb_found: bool,
    pub adb_error: Option<String>,
    pub relay_port: u32,
    pub relay_listening: bool,
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: String,
    pub ok: bool,
    // the following fields are `None` if they are not known
    pub installed: Option<bool>,
    pub compatible: Option<bool>,
    pub tunnel: Option<Tunnel>,
    pub vpn_active: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tunnel {
    Missing,
    Port(u32),
}

/// Why a device is not connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub message: String,
    /// It is expected while `gnirehtet` is starting the application.
    pub transient: bool,
}

impl Status {
    pub fn parse(text: &str) -> Result<Self, String> {
        let value = Value::parse(text).ok_or("gnirehtet status returned an invalid report")?;
        let schema = value.get("schema").and_then(Value::as_u32);
        if schema != Some(SCHEMA) {
            return Err("this version of gnirehtet is not supported".to_string());
        }
        Self::from_json(&value).ok_or("gnirehtet status returned an incomplete report".to_string())
    }

    fn from_json(value: &Value) -> Option<Self> {
        let adb = value.get("adb")?;
        let relay = value.get("relay")?;
        let devices = value.get("devices")?.as_array()?;
        Some(Self {
            adb_found: adb.get("found")?.as_bool()?,
            adb_error: adb.get("error")?.as_str().map(String::from),
            relay_port: relay.get("port")?.as_u32()?,
            relay_listening: relay.get("listening")?.as_bool()?,
            devices: devices
                .iter()
                .map(Device::from_json)
                .collect::<Option<_>>()?,
        })
    }

    /// Return the devices on which the client must be stopped after the end of the relay server.
    ///
    /// The VPN of a device may be starting, so its absence is not sufficient to ignore the device if
    /// its tunnel is set up. A tunnel to another port belongs to another relay server.
    pub fn devices_to_stop(&self) -> Vec<&str> {
        self.stoppable_devices(|device| match device.tunnel {
            Some(Tunnel::Port(_)) => true,
            _ => device.vpn_active != Some(false),
        })
    }

    /// Return the devices on which the VPN is still active (or may be).
    pub fn devices_with_vpn(&self) -> Vec<&str> {
        self.stoppable_devices(|device| device.vpn_active != Some(false))
    }

    fn stoppable_devices<F: Fn(&Device) -> bool>(&self, filter: F) -> Vec<&str> {
        self.devices
            .iter()
            .filter(|device| device.state == DEVICE_READY && device.installed != Some(false))
            .filter(|device| match device.tunnel {
                Some(Tunnel::Port(port)) => port == self.relay_port,
                _ => true,
            })
            .filter(|device| filter(device))
            .map(|device| device.serial.as_str())
            .collect()
    }
}

impl Device {
    fn from_json(value: &Value) -> Option<Self> {
        let apk = value.get("apk")?;
        let tunnel = value.get("tunnel")?;
        Some(Self {
            serial: value.get("serial")?.as_str()?.to_string(),
            state: value.get("state")?.as_str()?.to_string(),
            ok: value.get("ok")?.as_bool()?,
            installed: apk.get("installed").and_then(Value::as_bool),
            compatible: apk.get("compatible").and_then(Value::as_bool),
            tunnel: tunnel
                .get("present")
                .and_then(Value::as_bool)
                .and_then(|present| {
                    if present {
                        tunnel.get("port")?.as_u32().map(Tunnel::Port)
                    } else {
                        Some(Tunnel::Missing)
                    }
                }),
            vpn_active: value.get("vpn")?.get("active").and_then(Value::as_bool),
        })
    }

    /// Explain why the device is not connected, or return `None` if it is.
    pub fn issue(&self) -> Option<Issue> {
        if self.ok {
            return None;
        }
        let (message, transient) = match self.state.as_str() {
            DEVICE_READY => (self.link_issue(), true),
            "unauthorized" => (
                "accept the USB debugging request on the device".to_string(),
                false,
            ),
            "offline" => ("the device is offline, plug it again".to_string(), true),
            state => (format!("the state of the device is '{}'", state), true),
        };
        Some(Issue { message, transient })
    }

    /// Explain which link does not work on a device which is usable.
    fn link_issue(&self) -> String {
        if self.installed == Some(false) {
            "the application is not installed"
        } else if self.compatible == Some(false) {
            "the version of the application is not the expected one"
        } else if self.vpn_active == Some(false) {
            "the VPN is not started, unlock the device and accept the request"
        } else if self.tunnel.is_some() {
            "the tunnel is not set up"
        } else {
            "the device does not answer"
        }
        .to_string()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const OK: &str = include_str!("../../testdata/status/ok-rust.json");
    const PROBLEMS: &str = include_str!("../../testdata/status/problems-rust.json");
    const NO_ADB: &str = include_str!("../../testdata/status/no-adb-rust.json");

    pub fn device(serial: &str) -> Device {
        Device {
            serial: serial.to_string(),
            state: DEVICE_READY.to_string(),
            ok: true,
            installed: Some(true),
            compatible: Some(true),
            tunnel: Some(Tunnel::Port(31416)),
            vpn_active: Some(true),
        }
    }

    pub fn status(devices: Vec<Device>) -> Status {
        Status {
            adb_found: true,
            adb_error: None,
            relay_port: 31416,
            relay_listening: true,
            devices,
        }
    }

    #[test]
    fn parse_reports() {
        // the same files as the ones checked by the tests of the relay server
        let ok = Status::parse(OK).unwrap();
        assert!(ok.adb_found && ok.relay_listening);
        assert!(ok.devices.iter().any(|device| device.issue().is_none()));

        let problems = Status::parse(PROBLEMS).unwrap();
        assert!(!problems.relay_listening);
        let issues: Vec<_> = problems
            .devices
            .iter()
            .map(|device| device.issue().unwrap())
            .collect();
        assert_eq!(5, issues.len());
        assert!(issues[0].message.contains("not installed"));
        assert!(issues[1].message.contains("does not answer"));
        assert!(issues[2].message.contains("USB debugging") && !issues[2].transient);
        assert!(issues[3].message.contains("offline"));
        assert!(issues[4].message.contains("not_found"));

        let no_adb = Status::parse(NO_ADB).unwrap();
        assert!(!no_adb.adb_found && no_adb.adb_error.is_some());
        assert!(no_adb.devices.is_empty());
    }

    #[test]
    fn reject_other_formats() {
        assert!(Status::parse("").is_err());
        assert!(Status::parse("{}").is_err());
        assert!(Status::parse("{\"schema\": 1}").is_err());
        let next = OK.replace("\"schema\": 1", "\"schema\": 2");
        assert!(Status::parse(&next).unwrap_err().contains("not supported"));
    }

    #[test]
    fn explain_issues() {
        let mut phone = device("phone");
        phone.ok = false;
        phone.vpn_active = Some(false);
        assert!(phone.issue().unwrap().message.contains("VPN"));
        assert!(phone.issue().unwrap().transient);
        phone.compatible = Some(false);
        assert!(phone.issue().unwrap().message.contains("version"));
        phone = device("phone");
        phone.ok = false;
        phone.tunnel = Some(Tunnel::Missing);
        assert!(phone.issue().unwrap().message.contains("tunnel"));
    }

    #[test]
    fn select_devices_to_stop() {
        let change = |serial: &str, change: fn(&mut Device)| {
            let mut device = device(serial);
            change(&mut device);
            device
        };
        let status = status(vec![
            device("active"),
            change("starting", |device| device.vpn_active = Some(false)),
            change("tunnel-lost", |device| {
                device.tunnel = Some(Tunnel::Missing)
            }),
            change("unknown", |device| {
                device.installed = None;
                device.tunnel = None;
                device.vpn_active = None;
            }),
            change("never-started", |device| {
                device.tunnel = Some(Tunnel::Missing);
                device.vpn_active = Some(false);
            }),
            change("other-relay", |device| {
                device.tunnel = Some(Tunnel::Port(1234))
            }),
            change("not-installed", |device| device.installed = Some(false)),
            change("offline", |device| device.state = "offline".to_string()),
        ]);
        assert_eq!(
            vec!["active", "starting", "tunnel-lost", "unknown"],
            status.devices_to_stop()
        );
        assert_eq!(
            vec!["active", "tunnel-lost", "unknown"],
            status.devices_with_vpn()
        );
    }
}
