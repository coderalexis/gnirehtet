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

//! Helpers for the `status` command.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);
const DNS_PORT: u16 = 53;
const QUERY_ID: u16 = 0x6772;

/// Build a DNS query for the `A` records of `example.com`.
fn build_dns_query() -> Vec<u8> {
    let mut query = Vec::with_capacity(29);
    query.extend_from_slice(&QUERY_ID.to_be_bytes());
    query.extend_from_slice(&[0x01, 0x00]); // flags: recursion desired
    query.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // 1 question, no other records
    for label in ["example", "com"] {
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.push(0); // end of the name
    query.extend_from_slice(&[0, 1, 0, 1]); // type A, class IN
    query
}

/// Indicate whether the datagram is a response to our query (whatever its result is).
fn is_dns_response(datagram: &[u8]) -> bool {
    datagram.len() >= 12 && datagram[..2] == QUERY_ID.to_be_bytes() && (datagram[2] & 0x80) != 0
    // QR bit
}

/// Send a DNS query to the server, and return whether it answered.
pub fn dns_server_answers(server: IpAddr) -> io::Result<bool> {
    let socket = match server {
        IpAddr::V4(_) => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?,
        IpAddr::V6(_) => UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?,
    };
    socket.set_read_timeout(Some(TIMEOUT))?;
    socket.send_to(&build_dns_query(), (server, DNS_PORT))?;
    let mut buf = [0u8; 512];
    match socket.recv_from(&mut buf) {
        Ok((len, _)) => Ok(is_dns_response(&buf[..len])),
        Err(ref err)
            if err.kind() == io::ErrorKind::WouldBlock || err.kind() == io::ErrorKind::TimedOut =>
        {
            Ok(false)
        }
        Err(err) => Err(err),
    }
}

/// Indicate whether something (supposedly the relay server) listens on the local port.
pub fn is_listening(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&addr, TIMEOUT).is_ok()
}

/// Find the local TCP port of the "adb reverse" tunnel in the output of `adb reverse --list`.
pub fn parse_reverse_port(reverse_list: &str) -> Option<u16> {
    reverse_list.lines().find_map(|line| {
        let mut tokens = line
            .split_whitespace()
            .skip_while(|&t| t != "localabstract:gnirehtet");
        tokens.next()?;
        tokens.next()?.strip_prefix("tcp:")?.parse().ok()
    })
}

/// Find the version code of the client in the output of `dumpsys package`.
pub fn parse_version_code(dumpsys: &str) -> Option<&str> {
    const KEY: &str = "    versionCode=";
    let start = dumpsys.find(KEY)? + KEY.len();
    let end = dumpsys[start..].find(' ')?;
    Some(&dumpsys[start..start + end])
}

/// State of a device which is usable via adb.
pub const DEVICE_READY: &str = "device";
const DEVICE_NO_PERMISSIONS: &str = "no permissions";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    /// `device`, `unauthorized`, `offline`, `no permissions`...
    pub state: String,
}

/// Parse the output of `adb devices`, or the list of devices sent by the adb server.
///
/// Each line contains the serial and the state, separated by a tab. Any other line is ignored.
pub fn parse_devices(devices: &str) -> Vec<Device> {
    devices
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(serial, state)| {
            let state = state.trim();
            Device {
                serial: serial.trim().to_string(),
                // it is followed by an explanation
                state: if state.starts_with(DEVICE_NO_PERMISSIONS) {
                    DEVICE_NO_PERMISSIONS.to_string()
                } else {
                    state.to_string()
                },
            }
        })
        .collect()
}

/// Build a name from the manufacturer and the model of the device, one per line.
pub fn parse_device_name(properties: &str) -> Option<String> {
    let mut lines = properties.lines().map(str::trim);
    let manufacturer = lines.next().unwrap_or_default();
    let model = lines.next().filter(|model| !model.is_empty())?;
    let has_manufacturer = model
        .to_lowercase()
        .starts_with(&manufacturer.to_lowercase());
    if has_manufacturer {
        return Some(model.to_string());
    }
    // many manufacturers are written in lower case
    let mut chars = manufacturer.chars();
    let first = chars.next()?.to_uppercase();
    Some(format!("{}{} {}", first, chars.as_str(), model))
}

/// Indicate whether the device has not been unlocked since its boot, from the output of
/// `am get-started-user-state`.
pub fn is_user_locked(state: &str) -> bool {
    ["BOOTING", "RUNNING_LOCKED", "RUNNING_UNLOCKING"].contains(&state.trim())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdbVersion {
    /// Version of adb, like `1.0.41`.
    pub version: String,
    /// Version of the platform tools, like `36.0.2-14143358` (not printed by the old versions).
    pub platform_tools: Option<String>,
}

/// Parse the output of `adb version`.
pub fn parse_adb_version(output: &str) -> Option<AdbVersion> {
    let find = |prefix| {
        output
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .map(|version| version.trim().to_string())
    };
    Some(AdbVersion {
        version: find("Android Debug Bridge version ")?,
        platform_tools: find("Version "),
    })
}

/// The VPN started by the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vpn {
    pub interface: String,
    pub ipv6: bool,
}

/// Find the interface of the VPN in the output of `ip addr`.
pub fn parse_vpn(ip_addr: &str) -> Option<Vpn> {
    let mut current = "";
    let mut vpn: Option<Vpn> = None;
    for line in ip_addr.lines() {
        if !line.starts_with(char::is_whitespace) {
            // "20: tun0: <POINTOPOINT,UP,LOWER_UP> mtu 16384 ..."
            current = line.split(':').nth(1).unwrap_or_default().trim();
            continue;
        }
        let mut tokens = line.split_whitespace();
        match (tokens.next(), tokens.next()) {
            (Some("inet"), Some("10.0.0.2/32")) if current.starts_with("tun") => {
                vpn = Some(Vpn {
                    interface: current.to_string(),
                    ipv6: false,
                });
            }
            (Some("inet6"), Some("fd00::2/128")) => {
                if let Some(vpn) = vpn.as_mut().filter(|vpn| vpn.interface == current) {
                    vpn.ipv6 = true;
                }
            }
            _ => {}
        }
    }
    vpn
}

/// Find the DNS servers of an interface in the output of `dumpsys connectivity`.
///
/// This output is not intended to be parsed, so they may not be found on some versions of Android.
pub fn parse_dns_servers(dumpsys: &str, interface: &str) -> Option<Vec<String>> {
    const INTERFACE_KEY: &str = "InterfaceName: ";
    const DNS_KEY: &str = "DnsAddresses: [";
    dumpsys.split(INTERFACE_KEY).skip(1).find_map(|properties| {
        if properties.split_whitespace().next() != Some(interface) {
            return None;
        }
        let line = properties.lines().next()?;
        let start = line.find(DNS_KEY)? + DNS_KEY.len();
        let end = line[start..].find(']')?;
        let servers = line[start..start + end]
            .split(|c: char| c == ',' || c.is_whitespace())
            // an address is written "/8.8.8.8" by most of the versions
            .map(|address| address.trim_start_matches('/'))
            .filter(|address| address.parse::<IpAddr>().is_ok())
            .map(String::from)
            .collect();
        Some(servers)
    })
}

/// Real outputs of adb, see `testdata/README.md`.
#[cfg(test)]
macro_rules! testdata {
    ($name:literal) => {
        include_str!(concat!("../../testdata/", $name))
    };
}
#[cfg(test)]
pub(crate) use testdata;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_query() {
        let query = build_dns_query();
        assert_eq!(29, query.len());
        // the name is encoded as length-prefixed labels
        assert_eq!(b"\x07example\x03com\x00", &query[12..25]);
        // a query is not a response
        assert!(!is_dns_response(&query));
    }

    #[test]
    fn dns_response() {
        let mut response = build_dns_query();
        response[2] |= 0x80;
        assert!(is_dns_response(&response));
        // unexpected id
        response[0] ^= 0xff;
        assert!(!is_dns_response(&response));
        // too short
        assert!(!is_dns_response(&[0x67, 0x72, 0x80]));
    }

    #[test]
    fn reverse_port() {
        let list = "UsbFfs tcp:5000 tcp:5001\n\
                    emulator-5554 localabstract:gnirehtet tcp:31416\n";
        assert_eq!(Some(31416), parse_reverse_port(list));
        assert_eq!(None, parse_reverse_port("UsbFfs tcp:5000 tcp:5001\n"));
        assert_eq!(None, parse_reverse_port(""));
    }

    #[test]
    fn version_code() {
        let dumpsys = "Packages:\n  Package [com.genymobile.gnirehtet] (1234):\n    \
                       versionCode=13 minSdk=21 targetSdk=34\n    versionName=2.6.2\n";
        assert_eq!(Some("13"), parse_version_code(dumpsys));
        assert_eq!(None, parse_version_code("Unable to find package"));
    }

    fn devices(output: &str) -> Vec<(String, String)> {
        parse_devices(output)
            .into_iter()
            .map(|device| (device.serial, device.state))
            .collect()
    }

    fn device(serial: &str, state: &str) -> (String, String) {
        (serial.to_string(), state.to_string())
    }

    #[test]
    fn adb_devices() {
        assert_eq!(
            vec![
                device("R58M00000AB", "device"),
                device("emulator-5554", "device")
            ],
            devices(testdata!("adb/devices.txt"))
        );
        assert_eq!(
            vec![device("emulator-5554", "offline")],
            devices(testdata!("adb/devices-offline.txt"))
        );
        assert_eq!(
            vec![
                device("R58M00000AB", "unauthorized"),
                device("emulator-5554", "device"),
                device("0123456789ABCDEF", "no permissions"),
                // the serial of a device connected by Wi-Fi may contain spaces
                device(
                    "adb-R58M00000AB-x1y2z3 (2)._adb-tls-connect._tcp",
                    "offline"
                ),
            ],
            devices(testdata!("adb/devices-mixed.txt"))
        );
        assert!(devices("List of devices attached\r\n\r\n").is_empty());
        assert!(devices("* daemon not running; starting now at tcp:5037\n").is_empty());
        assert!(devices("").is_empty());
    }

    #[test]
    fn real_reverse_list() {
        for list in [
            testdata!("adb/reverse-phone.txt"),
            testdata!("adb/reverse-emulator.txt"),
        ] {
            assert_eq!(Some(31416), parse_reverse_port(list));
        }
    }

    #[test]
    fn real_version_code() {
        for dumpsys in [
            testdata!("adb/package-phone.txt"),
            testdata!("adb/package-emulator.txt"),
        ] {
            assert_eq!(Some("15"), parse_version_code(dumpsys));
        }
        let missing = "Unable to find package: com.genymobile.gnirehtet\n";
        assert_eq!(None, parse_version_code(missing));
    }

    #[test]
    fn user_locked() {
        assert!(is_user_locked("RUNNING_LOCKED\n"));
        assert!(is_user_locked("RUNNING_UNLOCKING\n"));
        assert!(!is_user_locked("RUNNING_UNLOCKED\n"));
        assert!(!is_user_locked(
            "Error: unknown command 'get-started-user-state'\n"
        ));
        assert!(!is_user_locked(""));
    }

    #[test]
    fn adb_version() {
        let expected = AdbVersion {
            version: String::from("1.0.41"),
            platform_tools: Some(String::from("36.0.2-14143358")),
        };
        assert_eq!(
            Some(expected),
            parse_adb_version(testdata!("adb/version.txt"))
        );
        // before 1.0.36, there was only one line
        let old = parse_adb_version("Android Debug Bridge version 1.0.32\n").unwrap();
        assert_eq!("1.0.32", old.version);
        assert_eq!(None, old.platform_tools);
        assert_eq!(None, parse_adb_version("unexpected"));
    }

    #[test]
    fn vpn() {
        let vpn = |ipv6| {
            let interface = String::from("tun0");
            Some(Vpn { interface, ipv6 })
        };
        assert_eq!(vpn(false), parse_vpn(testdata!("adb/ip-addr-phone.txt")));
        let ipv6 = testdata!("adb/ip-addr-emulator-ipv6.txt");
        assert_eq!(vpn(true), parse_vpn(ipv6));
        let no_vpn = testdata!("adb/ip-addr-emulator-no-vpn.txt");
        assert_eq!(None, parse_vpn(no_vpn));
        // the same address on another type of interface, or a longer address
        assert_eq!(None, parse_vpn(&ipv6.replace("tun0:", "eth1:")));
        assert_eq!(None, parse_vpn(&ipv6.replace("10.0.0.2/", "10.0.0.20/")));
        assert_eq!(None, parse_vpn(""));
    }

    #[test]
    fn vpn_dns_servers() {
        let phone = testdata!("adb/connectivity-phone.txt");
        let expected = Some(vec![String::from("192.168.0.1")]);
        assert_eq!(expected, parse_dns_servers(phone, "tun0"));

        let emulator = testdata!("adb/connectivity-emulator-ipv6.txt");
        let expected = ["1.1.1.1", "8.8.8.8", "fd00::53"]
            .map(String::from)
            .to_vec();
        assert_eq!(Some(expected), parse_dns_servers(emulator, "tun0"));
        assert_eq!(None, parse_dns_servers(emulator, "tun1"));
        assert_eq!(None, parse_dns_servers("InterfaceName: tun0 other", "tun0"));
        assert_eq!(None, parse_dns_servers("", "tun0"));

        // format of the old versions of Android
        let old = "{InterfaceName: tun0 DnsAddresses: [8.8.8.8,8.8.4.4,] Domains: null}";
        let expected = ["8.8.8.8", "8.8.4.4"].map(String::from).to_vec();
        assert_eq!(Some(expected), parse_dns_servers(old, "tun0"));
    }

    #[test]
    fn device_name() {
        let parse = |properties| parse_device_name(properties);
        assert_eq!(
            Some("Samsung SM-G780G".into()),
            parse("samsung\r\nSM-G780G\r\n")
        );
        assert_eq!(Some("Xperia 1".into()), parse("\nXperia 1\n"));
        assert_eq!(Some("OnePlus 9".into()), parse("ONEPLUS\nOnePlus 9\n"));
        assert_eq!(None, parse("samsung\n\n"));
        assert_eq!(None, parse(""));
    }
}
