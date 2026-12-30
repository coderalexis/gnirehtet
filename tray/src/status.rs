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
use crate::reason::Reason;
use crate::texts::{self, t};

const SCHEMA: u32 = 1;
/// State of a device which is usable via adb.
const DEVICE_READY: &str = "device";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub adb_found: bool,
    pub adb_error: Option<Problem>,
    pub relay_port: u32,
    pub relay_listening: bool,
    /// Whether this computer has IPv6 connectivity, or `None` if it is unknown.
    pub ipv6: Option<bool>,
    pub ipv6_error: Option<String>,
    pub devices: Vec<Device>,
    /// The problems which are not about a device.
    pub problems: Vec<Problem>,
}

/// A problem described by `gnirehtet status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problem {
    /// The check which failed.
    pub id: String,
    /// In English.
    pub message: String,
    /// How to fix it, in English.
    pub hint: Option<String>,
    /// What is wrong, to translate the message and the hint (see `texts::translate_problem()`).
    pub code: String,
    /// The values contained in the message.
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    /// The manufacturer and the model.
    pub name: Option<String>,
    pub state: String,
    pub ok: bool,
    // the following fields are `None` if they are not known
    pub installed: Option<bool>,
    pub compatible: Option<bool>,
    pub tunnel: Option<Tunnel>,
    pub vpn_active: Option<bool>,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tunnel {
    Missing,
    Port(u32),
}

/// Why a device is not connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub reason: Reason,
    /// It is expected while `gnirehtet` is starting the application.
    pub transient: bool,
}

impl Status {
    pub fn parse(text: &str) -> Result<Self, String> {
        let value = Value::parse(text).ok_or(t().invalid_report)?;
        let schema = value.get("schema").and_then(Value::as_u32);
        if schema != Some(SCHEMA) {
            return Err(t().unsupported_version.to_string());
        }
        Self::from_json(&value).ok_or(t().invalid_report.to_string())
    }

    fn from_json(value: &Value) -> Option<Self> {
        let adb = value.get("adb")?;
        let relay = value.get("relay")?;
        let devices = value.get("devices")?.as_array()?;
        let ipv6 = |key| value.get("ipv6")?.get(key);
        let problems = Problem::list(value);
        let adb_error = adb.get("error")?.as_str().map(|error| {
            // the same error is described more precisely in the list
            let problem = problems.iter().find(|problem| problem.id == "adb");
            problem.cloned().unwrap_or(Problem {
                message: error.to_string(),
                ..Problem::default()
            })
        });
        Some(Self {
            adb_found: adb.get("found")?.as_bool()?,
            adb_error,
            relay_port: relay.get("port")?.as_u32()?,
            relay_listening: relay.get("listening")?.as_bool()?,
            ipv6: ipv6("connectivity").and_then(Value::as_bool),
            ipv6_error: ipv6("error").and_then(Value::as_str).map(String::from),
            devices: devices
                .iter()
                .map(Device::from_json)
                .collect::<Option<_>>()?,
            problems,
        })
    }

    /// Return how to name a device. The serial is only displayed if it is necessary to distinguish
    /// several devices.
    pub fn label(&self, device: &Device) -> String {
        let Some(name) = &device.name else {
            return device.serial.clone();
        };
        let count = self
            .devices
            .iter()
            .filter(|other| other.name.as_ref() == Some(name))
            .count();
        if count > 1 {
            texts::device_with_serial(name, &device.serial)
        } else {
            name.clone()
        }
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
            .filter(|device| device.is_usable() && device.installed != Some(false))
            .filter(|device| match device.tunnel {
                Some(Tunnel::Port(port)) => port == self.relay_port,
                _ => true,
            })
            .filter(|device| filter(device))
            .map(|device| device.serial.as_str())
            .collect()
    }
}

impl Problem {
    /// Read the field `problems` of the report or of a device.
    fn list(value: &Value) -> Vec<Self> {
        let problems = value.get("problems").and_then(Value::as_array);
        let text = |problem: &Value, key| problem.get(key)?.as_str().map(String::from);
        problems
            .unwrap_or_default()
            .iter()
            .filter_map(|problem| {
                Some(Self {
                    id: text(problem, "id")?,
                    message: text(problem, "message")?,
                    hint: text(problem, "hint"),
                    code: text(problem, "code").unwrap_or_default(),
                    args: problem
                        .get("args")
                        .and_then(Value::as_array)
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|arg| arg.as_str().map(String::from))
                        .collect(),
                })
            })
            .collect()
    }
}

impl Device {
    /// Indicate whether commands can be executed on the device.
    pub fn is_usable(&self) -> bool {
        self.state == DEVICE_READY
    }

    fn from_json(value: &Value) -> Option<Self> {
        let apk = value.get("apk")?;
        let tunnel = value.get("tunnel")?;
        Some(Self {
            serial: value.get("serial")?.as_str()?.to_string(),
            name: value.get("name").and_then(Value::as_str).map(String::from),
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
            problems: Problem::list(value),
        })
    }

    /// Explain why the device is not connected, or return `None` if it is.
    pub fn issue(&self) -> Option<Issue> {
        if self.ok {
            return None;
        }
        let (reason, transient) = match self.state.as_str() {
            DEVICE_READY => (self.link_issue(), true),
            "unauthorized" => (Reason::Unauthorized, false),
            "offline" => (Reason::Offline, true),
            state => (Reason::DeviceState(state.to_string()), true),
        };
        Some(Issue { reason, transient })
    }

    /// Explain which link does not work on a device which is usable.
    fn link_issue(&self) -> Reason {
        if self.installed == Some(false) {
            Reason::NotInstalled
        } else if self.compatible == Some(false) {
            Reason::NotCompatible
        } else if self.vpn_active == Some(false) {
            Reason::VpnNotStarted
        } else if self.tunnel.is_some() {
            Reason::TunnelMissing
        } else {
            Reason::NoAnswer
        }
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
            name: None,
            state: DEVICE_READY.to_string(),
            ok: true,
            installed: Some(true),
            compatible: Some(true),
            tunnel: Some(Tunnel::Port(31416)),
            vpn_active: Some(true),
            problems: Vec::new(),
        }
    }

    pub fn status(devices: Vec<Device>) -> Status {
        Status {
            ipv6: None,
            ipv6_error: None,
            adb_found: true,
            adb_error: None,
            relay_port: 31416,
            relay_listening: true,
            devices,
            problems: Vec::new(),
        }
    }

    #[test]
    fn parse_reports() {
        // the same files as the ones checked by the tests of the relay server
        let ok = Status::parse(OK).unwrap();
        assert!(ok.adb_found && ok.relay_listening);
        assert!(ok.devices.iter().any(|device| device.issue().is_none()));
        assert_eq!(Some("Samsung SM-G780G"), ok.devices[0].name.as_deref());
        assert!(ok.problems.is_empty() && ok.devices[0].problems.is_empty());

        let problems = Status::parse(PROBLEMS).unwrap();
        assert!(!problems.relay_listening);
        let issues: Vec<_> = problems
            .devices
            .iter()
            .map(|device| device.issue().unwrap())
            .collect();
        assert_eq!(5, issues.len());
        assert!(issues[0].reason.text().contains("not installed"));
        assert!(issues[1].reason.text().contains("does not answer"));
        assert!(issues[2].reason.text().contains("USB debugging") && !issues[2].transient);
        assert!(issues[3].reason.text().contains("offline"));
        assert!(issues[4].reason.text().contains("not_found"));
        assert_eq!("dns", problems.problems[1].id);
        assert!(problems.problems[1].hint.as_ref().unwrap().contains("-d"));
        assert_eq!("dns_no_answer", problems.problems[1].code);
        assert_eq!(["8.8.8.8"], problems.problems[1].args[..]);
        assert_eq!(3, problems.devices[0].problems.len());
        assert_eq!(None, problems.devices[4].problems[0].hint);

        let no_adb = Status::parse(NO_ADB).unwrap();
        assert!(!no_adb.adb_found);
        assert_eq!("adb_failed", no_adb.adb_error.unwrap().code);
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
    fn labels() {
        let named = |serial, name: &str| Device {
            name: Some(name.to_string()),
            ..device(serial)
        };
        let status = status(vec![
            named("A", "Phone"),
            named("B", "Tablet"),
            named("C", "Phone"),
            device("D"),
        ]);
        let labels: Vec<_> = status.devices.iter().map(|d| status.label(d)).collect();
        assert_eq!(["Phone (A)", "Tablet", "Phone (C)", "D"], labels[..]);
    }

    #[test]
    fn explain_issues() {
        let mut phone = device("phone");
        phone.ok = false;
        phone.vpn_active = Some(false);
        assert!(phone.issue().unwrap().reason.text().contains("VPN"));
        assert!(phone.issue().unwrap().transient);
        phone.compatible = Some(false);
        assert!(phone.issue().unwrap().reason.text().contains("version"));
        phone = device("phone");
        phone.ok = false;
        phone.tunnel = Some(Tunnel::Missing);
        assert!(phone.issue().unwrap().reason.text().contains("tunnel"));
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
