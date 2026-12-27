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
//! The format is documented in `DEVELOP.md`. It is the same for the Java version, so they must be
//! changed together. If a field is removed, or if its meaning changes, then `SCHEMA` must be
//! incremented (but not if a field is added).

use crate::status::{self, AdbVersion};
use std::fmt::Write;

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
            ("schema", Json::Number(SCHEMA)),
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
                    ("port", Json::Number(self.relay_port.into())),
                    ("listening", Json::Bool(self.relay_listening)),
                ]),
            ),
            (
                "required_apk_version_code",
                Json::Number(self.required_version_code),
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
        let mut output = String::new();
        json.write(&mut output, 0);
        output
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
                                Json::optional(version_code, |code| Json::Number(*code)),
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
                        (
                            "port",
                            Json::optional(port, |port| Json::Number((*port).into())),
                        ),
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

/// The subset of JSON which is necessary here (a dependency would be oversized).
enum Json {
    Null,
    Bool(bool),
    Number(u32),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(&'static str, Json)>),
}

impl Json {
    fn string(value: &str) -> Self {
        Json::String(value.to_string())
    }

    fn optional<T, F: FnOnce(&T) -> Json>(value: &Option<T>, convert: F) -> Self {
        value.as_ref().map_or(Json::Null, convert)
    }

    fn array<T, F: Fn(&T) -> Json>(values: &[T], convert: F) -> Self {
        Json::Array(values.iter().map(convert).collect())
    }

    fn write(&self, output: &mut String, depth: usize) {
        match self {
            Json::Null => output.push_str("null"),
            Json::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
            Json::Number(value) => {
                let _ = write!(output, "{}", value);
            }
            Json::String(value) => write_string(output, value),
            Json::Array(values) => {
                write_items(output, depth, ('[', ']'), values, |output, value| {
                    value.write(output, depth + 1);
                })
            }
            Json::Object(fields) => write_items(
                output,
                depth,
                ('{', '}'),
                fields,
                |output, (name, value)| {
                    write_string(output, name);
                    output.push_str(": ");
                    value.write(output, depth + 1);
                },
            ),
        }
    }
}

fn write_items<T, F: Fn(&mut String, &T)>(
    output: &mut String,
    depth: usize,
    (open, close): (char, char),
    items: &[T],
    write_item: F,
) {
    const INDENT: &str = "  ";
    output.push(open);
    for (i, item) in items.iter().enumerate() {
        output.push_str(if i == 0 { "\n" } else { ",\n" });
        output.push_str(&INDENT.repeat(depth + 1));
        write_item(output, item);
    }
    if !items.is_empty() {
        output.push('\n');
        output.push_str(&INDENT.repeat(depth));
    }
    output.push(close);
}

/// The output only contains ASCII characters, so that it does not depend on the encoding of the
/// terminal.
fn write_string(output: &mut String, value: &str) {
    output.push('"');
    for c in value.chars() {
        match c {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            ' '..='~' => output.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(output, "\\u{:04x}", unit);
                }
            }
        }
    }
    output.push('"');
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
