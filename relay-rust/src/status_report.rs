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

//! Report of the command `status --json`.
//!
//! The format is documented in `DEVELOP.md`. If a field is removed, or if its meaning changes, then
//! `SCHEMA` must be incremented (but not if a field is added).

use crate::json::Json;
use crate::status::{self, AdbVersion};

const SCHEMA: u32 = 1;

/// Report about this computer and about its devices.
pub struct Report {
    pub required_version_code: u32,
    pub adb: AdbReport,
    pub relay_port: u16,
    pub relay_listening: bool,
    pub dns_source: &'static str,
    pub dns_servers: Vec<DnsServer>,
    /// The error indicates why there is no IPv6 connectivity.
    pub ipv6_connectivity: Result<(), String>,
    pub devices: Vec<DeviceReport>,
}

#[derive(Default)]
pub struct AdbReport {
    /// The path of adb and the identifier of its source.
    pub location: Option<(String, &'static str)>,
    pub version: Option<AdbVersion>,
    pub error: Option<String>,
}

pub struct DnsServer {
    pub address: String,
    pub answers: bool,
}

pub struct DeviceReport {
    pub serial: String,
    pub state: String,
    /// `None` if the state does not allow to execute commands on the device.
    pub details: Option<DeviceDetails>,
}

/// What the device reports. The outer `Option` is `None` if the information could not be retrieved.
pub struct DeviceDetails {
    /// The version code of the application, if it is installed.
    pub version_code: Option<Option<u32>>,
    /// The port of the tunnel, if it is set up.
    pub tunnel_port: Option<Option<u16>>,
    /// The VPN, if it is active.
    pub vpn: Option<Option<VpnReport>>,
}

pub struct VpnReport {
    pub ipv6: bool,
    /// `None` if they could not be read.
    pub dns_servers: Option<Vec<String>>,
}

impl DeviceDetails {
    /// Build the report from the outputs of the commands (`None` if a command failed).
    pub fn parse(
        dumpsys_package: Option<&str>,
        reverse_list: Option<&str>,
        ip_addr: Option<&str>,
        dumpsys_connectivity: Option<&str>,
    ) -> Self {
        Self {
            version_code: dumpsys_package
                .map(|output| status::parse_version_code(output)?.parse().ok()),
            tunnel_port: reverse_list.map(status::parse_reverse_port),
            vpn: ip_addr.map(|output| {
                let vpn = status::parse_vpn(output)?;
                Some(VpnReport {
                    ipv6: vpn.ipv6,
                    dns_servers: dumpsys_connectivity
                        .and_then(|output| status::parse_dns_servers(output, &vpn.interface)),
                })
            }),
        }
    }
}

impl Report {
    /// Indicate whether every link of the chain works for a device, except the relay server.
    fn is_device_ok(&self, device: &DeviceReport) -> bool {
        match device.details {
            Some(ref details) => {
                details.version_code == Some(Some(self.required_version_code))
                    && details.tunnel_port == Some(Some(self.relay_port))
                    && matches!(details.vpn, Some(Some(_)))
            }
            None => false,
        }
    }

    fn is_ok(&self) -> bool {
        self.relay_listening
            && !self.devices.is_empty()
            && self.devices.iter().all(|device| self.is_device_ok(device))
    }

    pub fn to_json(&self) -> String {
        let version = self.adb.version.as_ref();
        let json = Json::Object(vec![
            ("schema", Json::number(SCHEMA)),
            ("relay_type", Json::string("rust")),
            ("ok", Json::Bool(self.is_ok())),
            (
                "adb",
                Json::Object(vec![
                    ("found", Json::Bool(self.adb.location.is_some())),
                    (
                        "path",
                        Json::optional(&self.adb.location, |(path, _)| Json::string(path)),
                    ),
                    (
                        "source",
                        Json::optional(&self.adb.location, |(_, source)| Json::string(source)),
                    ),
                    (
                        "version",
                        Json::optional(&version, |version| Json::string(&version.version)),
                    ),
                    (
                        "platform_tools_version",
                        Json::optional(
                            &version.and_then(|version| version.platform_tools.as_ref()),
                            |version| Json::string(version),
                        ),
                    ),
                    (
                        "error",
                        Json::optional(&self.adb.error, |error| Json::string(error)),
                    ),
                ]),
            ),
            (
                "relay",
                Json::Object(vec![
                    ("port", Json::number(self.relay_port)),
                    ("listening", Json::Bool(self.relay_listening)),
                ]),
            ),
            (
                "required_apk_version_code",
                Json::number(self.required_version_code),
            ),
            (
                "dns",
                Json::Object(vec![
                    ("source", Json::string(self.dns_source)),
                    (
                        "servers",
                        Json::array(&self.dns_servers, |server| {
                            Json::Object(vec![
                                ("address", Json::string(&server.address)),
                                ("answers", Json::Bool(server.answers)),
                            ])
                        }),
                    ),
                ]),
            ),
            (
                "ipv6",
                Json::Object(vec![
                    ("supported", Json::Bool(true)),
                    ("connectivity", Json::Bool(self.ipv6_connectivity.is_ok())),
                    (
                        "error",
                        Json::optional(&self.ipv6_connectivity.as_ref().err(), |error| {
                            Json::string(error)
                        }),
                    ),
                ]),
            ),
            (
                "devices",
                Json::array(&self.devices, |device| self.device_to_json(device)),
            ),
        ]);
        json.to_text()
    }

    fn device_to_json(&self, device: &DeviceReport) -> Json {
        let details = device.details.as_ref();
        Json::Object(vec![
            ("serial", Json::string(&device.serial)),
            ("state", Json::string(&device.state)),
            ("ok", Json::Bool(self.is_device_ok(device))),
            (
                "apk",
                Json::optional(
                    &details.and_then(|details| details.version_code),
                    |version_code| {
                        Json::Object(vec![
                            ("installed", Json::Bool(version_code.is_some())),
                            (
                                "version_code",
                                Json::optional(version_code, |code| Json::number(*code)),
                            ),
                            (
                                "compatible",
                                Json::Bool(*version_code == Some(self.required_version_code)),
                            ),
                        ])
                    },
                ),
            ),
            (
                "tunnel",
                Json::optional(&details.and_then(|details| details.tunnel_port), |port| {
                    Json::Object(vec![
                        ("present", Json::Bool(port.is_some())),
                        ("port", Json::optional(port, |port| Json::number(*port))),
                    ])
                }),
            ),
            (
                "vpn",
                Json::optional(
                    &details.and_then(|details| details.vpn.as_ref()),
                    |vpn| match vpn {
                        Some(vpn) => {
                            let families: &[_] = if vpn.ipv6 {
                                &["ipv4", "ipv6"]
                            } else {
                                &["ipv4"]
                            };
                            Json::Object(vec![
                                ("active", Json::Bool(true)),
                                (
                                    "families",
                                    Json::array(families, |family| Json::string(family)),
                                ),
                                (
                                    "dns",
                                    Json::optional(&vpn.dns_servers, |servers| {
                                        Json::array(servers, |server| Json::string(server))
                                    }),
                                ),
                            ])
                        }
                        None => Json::Object(vec![
                            ("active", Json::Bool(false)),
                            ("families", Json::Array(Vec::new())),
                            ("dns", Json::Null),
                        ]),
                    },
                ),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::testdata;

    fn device(serial: &str, state: &str, details: Option<DeviceDetails>) -> DeviceReport {
        DeviceReport {
            serial: serial.to_string(),
            state: state.to_string(),
            details,
        }
    }

    fn phone() -> DeviceReport {
        let details = DeviceDetails::parse(
            Some(testdata!("adb/package-phone.txt")),
            Some(testdata!("adb/reverse-phone.txt")),
            Some(testdata!("adb/ip-addr-phone.txt")),
            Some(testdata!("adb/connectivity-phone.txt")),
        );
        device("R58M00000AB", "device", Some(details))
    }

    fn emulator() -> DeviceReport {
        let details = DeviceDetails::parse(
            Some(testdata!("adb/package-emulator.txt")),
            Some(testdata!("adb/reverse-emulator.txt")),
            Some(testdata!("adb/ip-addr-emulator-ipv6.txt")),
            Some(testdata!("adb/connectivity-emulator-ipv6.txt")),
        );
        device("emulator-5554", "device", Some(details))
    }

    fn report(devices: Vec<DeviceReport>) -> Report {
        Report {
            required_version_code: 15,
            adb: AdbReport {
                location: Some((String::from("C:\\Android Sdk\\adb.exe"), "path")),
                version: status::parse_adb_version(testdata!("adb/version.txt")),
                error: None,
            },
            relay_port: 31416,
            relay_listening: true,
            dns_source: "detected",
            dns_servers: vec![DnsServer {
                address: String::from("192.168.0.1"),
                answers: true,
            }],
            ipv6_connectivity: Err(String::from("no \"IPv6\": conexión\t\u{1f600}")),
            devices,
        }
    }

    #[test]
    fn several_devices() {
        let report = report(vec![phone(), emulator()]);
        assert_eq!(testdata!("status/ok-rust.json"), report.to_json() + "\n");
    }

    #[test]
    fn problems() {
        let not_installed = DeviceDetails::parse(
            Some("Unable to find package: com.genymobile.gnirehtet\n"),
            Some("\r\n"),
            Some(testdata!("adb/ip-addr-emulator-no-vpn.txt")),
            None,
        );
        let mut report = report(vec![
            device("not-installed", "device", Some(not_installed)),
            device(
                "disconnected",
                "device",
                Some(DeviceDetails::parse(None, None, None, None)),
            ),
            device("R58M00000AB", "unauthorized", None),
            device("emulator-5554", "offline", None),
            device("missing", "not_found", None),
        ]);
        report.relay_listening = false;
        report.dns_source = "default";
        report.dns_servers = Vec::new();
        assert_eq!(
            testdata!("status/problems-rust.json"),
            report.to_json() + "\n"
        );
    }

    #[test]
    fn adb_not_found() {
        let mut report = report(Vec::new());
        report.adb = AdbReport {
            error: Some(String::from("adb not found: conexión \"\t\u{1f600}")),
            ..AdbReport::default()
        };
        report.ipv6_connectivity = Ok(());
        assert_eq!(
            testdata!("status/no-adb-rust.json"),
            report.to_json() + "\n"
        );
    }

    #[test]
    fn global_result() {
        assert!(report(vec![phone(), emulator()]).is_ok());
        assert!(!report(Vec::new()).is_ok());
        assert!(!report(vec![phone(), device("other", "unauthorized", None)]).is_ok());

        let mut other = report(vec![phone()]);
        other.relay_listening = false;
        assert!(!other.is_ok());
        // the tunnel does not target the relay server
        let mut other = report(vec![phone()]);
        other.relay_port = 31417;
        assert!(!other.is_ok());
        let mut other = report(vec![phone()]);
        other.required_version_code = 16;
        assert!(!other.is_ok());
    }
}
