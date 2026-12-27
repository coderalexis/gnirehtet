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

//! Detect the DNS servers used by this computer.
//!
//! The DNS requests of the device are sent from this computer, so its own DNS servers are the
//! ones which are the most likely to be reachable (a public DNS server may be blocked on some
//! networks).

use std::net::{IpAddr, Ipv6Addr};

const MAX_SERVERS: usize = 3;

/// Return the DNS servers of this computer usable by the device (possibly none).
///
/// `is_reachable` indicates whether the device may access an IPv6 server. There is no such
/// restriction for the IPv4 servers, which are always preferred.
pub fn servers<F: Fn(Ipv6Addr) -> bool>(is_reachable: F) -> Vec<IpAddr> {
    select_servers(&read_servers(), is_reachable)
}

fn select_servers<F: Fn(Ipv6Addr) -> bool>(servers: &[IpAddr], is_reachable: F) -> Vec<IpAddr> {
    let ipv4_servers = servers.iter().filter(|server| server.is_ipv4());
    let ipv6_servers = servers.iter().filter(|server| match server {
        IpAddr::V4(_) => false,
        IpAddr::V6(server) => is_reachable(*server),
    });
    let mut selected = Vec::new();
    for &server in ipv4_servers.chain(ipv6_servers) {
        if is_usable(server) && !selected.contains(&server) {
            selected.push(server);
            if selected.len() == MAX_SERVERS {
                break;
            }
        }
    }
    selected
}

/// A loopback address would designate the device itself, not this computer. In the same way, the
/// link-local addresses have no meaning for the device.
fn is_usable(server: IpAddr) -> bool {
    match server {
        IpAddr::V4(server) => {
            !server.is_loopback() && !server.is_unspecified() && !server.is_broadcast()
        }
        IpAddr::V6(server) => {
            !server.is_loopback()
                && !server.is_unspecified()
                && !server.is_unicast_link_local()
                && !is_site_local(server)
        }
    }
}

/// Windows defines 3 servers having such an address (fec0::/10) if there is no other IPv6 server, but
/// they generally do not exist.
fn is_site_local(server: Ipv6Addr) -> bool {
    server.segments()[0] & 0xffc0 == 0xfec0
}

/// Parse the list of DNS servers requested by the user, separated by commas.
///
/// Everything that Android would refuse is an error, because it would not be reported on this
/// computer: the client would just not start. The spaces are not accepted either: they would split
/// the argument in the shell of the device.
pub fn parse_list(dns_servers: &str) -> Result<Vec<IpAddr>, String> {
    dns_servers.split(',').map(parse_server).collect()
}

fn parse_server(value: &str) -> Result<IpAddr, String> {
    let server: IpAddr = value
        .parse()
        .map_err(|_| format!("Invalid DNS server: \"{}\" (expected an IP address)", value))?;
    if let IpAddr::V6(server) = server {
        if let Some(ipv4) = server.to_ipv4_mapped() {
            // Java converts it to an IPv4 address, so it does not require any IPv6 route
            return Err(format!(
                "Invalid DNS server: \"{}\" (use the IPv4 address {} instead)",
                value, ipv4
            ));
        }
    }
    if server.is_loopback() || server.is_unspecified() {
        return Err(format!(
            "Invalid DNS server: \"{}\" (it would designate the device itself, use 10.0.2.2 for this \
             computer)",
            value
        ));
    }
    Ok(server)
}

/// Parse the addresses of the `nameserver` lines of a `resolv.conf` file.
#[cfg_attr(windows, allow(dead_code))]
fn parse_resolv_conf(content: &str) -> Vec<IpAddr> {
    content
        .lines()
        .filter_map(|line| {
            let mut tokens = line.split_whitespace();
            if tokens.next() == Some("nameserver") {
                tokens.next().and_then(|addr| addr.parse().ok())
            } else {
                None
            }
        })
        .collect()
}

/// Parse the DNS servers from the output of `ipconfig /all` (Windows).
///
/// The labels are localized, but they always contain "DNS" ("DNS Servers", "Servidores DNS",
/// "DNS-Server"...). A server is either on the same line, after the colon, or alone on one of the
/// following lines.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_ipconfig(content: &str) -> Vec<IpAddr> {
    let mut servers = Vec::new();
    let mut in_dns_list = false;
    for line in content.lines() {
        // a field is written "Label . . . : value" (an IPv6 address also contains colons)
        if let Some((label, value)) = line.split_once(" :") {
            in_dns_list = label.contains("DNS");
            if in_dns_list {
                if let Ok(server) = value.trim().parse() {
                    servers.push(server);
                }
            }
        } else if in_dns_list {
            // a continuation line
            let value = line.trim();
            if let Ok(server) = value.parse() {
                servers.push(server);
            } else if !is_ipv6_with_zone(value) {
                // not a server anymore
                in_dns_list = false;
            }
        }
    }
    servers
}

/// Indicate whether the value is an IPv6 address with a zone, like `fe80::1%12` (it is not usable by
/// the device).
#[cfg_attr(not(windows), allow(dead_code))]
fn is_ipv6_with_zone(value: &str) -> bool {
    value
        .split_once('%')
        .is_some_and(|(address, _)| address.parse::<Ipv6Addr>().is_ok())
}

/// Parse a list of addresses, one per line (ignore anything else).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_address_lines(content: &str) -> Vec<IpAddr> {
    content
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

#[cfg(not(windows))]
fn read_servers() -> Vec<IpAddr> {
    use std::fs;

    // On systems using systemd-resolved, /etc/resolv.conf only contains a local stub resolver
    // (127.0.0.53), the actual servers are listed in a separate file.
    const FILES: &[&str] = &["/etc/resolv.conf", "/run/systemd/resolve/resolv.conf"];
    let mut servers = Vec::new();
    for file in FILES {
        if let Ok(content) = fs::read_to_string(file) {
            servers.extend(parse_resolv_conf(&content));
        }
    }
    servers
}

#[cfg(windows)]
fn read_servers() -> Vec<IpAddr> {
    use std::process::{Command, Stdio};

    // ipconfig is fast, but its output is localized, so it is parsed with a heuristic
    let output = Command::new("ipconfig")
        .arg("/all")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let mut servers = match output {
        Ok(output) => parse_ipconfig(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    };
    let is_usable_ipv4 = |&server: &IpAddr| server.is_ipv4() && is_usable(server);
    if servers.iter().any(is_usable_ipv4) {
        return servers;
    }

    // Otherwise, query PowerShell (reliable, but it takes several seconds).
    // Only consider the network interfaces which are up and have a default gateway.
    const SCRIPT: &str = "Get-NetIPConfiguration | \
        Where-Object { $_.IPv4DefaultGateway -ne $null -and $_.NetAdapter.Status -eq 'Up' } | \
        ForEach-Object { $_.DNSServer } | \
        Where-Object { $_.AddressFamily -eq 2 } | \
        ForEach-Object { $_.ServerAddresses }";
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    if let Ok(output) = output {
        servers.extend(parse_address_lines(&String::from_utf8_lossy(
            &output.stdout,
        )));
    }
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(addresses: &[&str]) -> Vec<IpAddr> {
        addresses
            .iter()
            .map(|address| address.parse().unwrap())
            .collect()
    }

    #[test]
    fn parse_requested_servers() {
        for (list, expected) in [
            ("8.8.8.8", vec!["8.8.8.8"]),
            ("1.1.1.1,10.0.2.2", vec!["1.1.1.1", "10.0.2.2"]),
            ("8.8.8.8,2001:db8::53", vec!["8.8.8.8", "2001:db8::53"]),
        ] {
            assert_eq!(Ok(addresses(&expected)), parse_list(list));
        }
    }

    #[test]
    fn reject_invalid_requested_servers() {
        for list in [
            "",
            "dns.google",
            "8.8.8.8,foo",
            "8.8.8.8, 1.1.1.1",
            " 8.8.8.8",
            "8.8.8.8,",
            ",8.8.8.8",
            "8.8.8.8,,1.1.1.1",
            "8.8.8",
            "8.8.8.256",
            "08.8.8.8",
            "8.8.8.8:53",
            "8.8.8.8/32",
            "fe80::1%eth0",
            "[2001:db8::53]",
        ] {
            let err = parse_list(list).expect_err(list);
            assert!(err.contains("expected an IP address"), "{}", err);
        }
        // the service of the client would refuse them
        for list in ["127.0.0.1", "8.8.8.8,0.0.0.0", "::1", "::"] {
            let err = parse_list(list).expect_err(list);
            assert!(err.contains("the device itself"), "{}", err);
        }
        let err = parse_list("::ffff:8.8.8.8").unwrap_err();
        assert!(err.contains("use the IPv4 address 8.8.8.8 instead"));
    }

    #[test]
    fn parse_resolv_conf_file() {
        let content = "# This is a comment\n\
                       domain example.org\n\
                       nameserver 192.168.1.1\n\
                       nameserver\t10.0.0.53  # with a comment\n\
                       nameserver fe80::1%eth0\n\
                       nameserver 2001:db8::53\n\
                       nameserver not-an-address\n\
                       #nameserver 1.2.3.4\n\
                       options edns0\n";
        assert_eq!(
            addresses(&["192.168.1.1", "10.0.0.53", "2001:db8::53"]),
            parse_resolv_conf(content)
        );
    }

    #[test]
    fn parse_lines() {
        let content = "192.168.1.1\r\n  8.8.4.4  \r\n\r\nfe80::1\r\ngarbage\r\n";
        assert_eq!(
            addresses(&["192.168.1.1", "8.8.4.4", "fe80::1"]),
            parse_address_lines(content)
        );
    }

    #[test]
    fn parse_ipconfig_output() {
        // Spanish and English outputs, with IPv6 servers and several servers per interface
        let content = "Adaptador de Ethernet Ethernet:\r\n\
                       \r\n   Sufijo DNS específico para la conexión. . : home\r\n\
                       \r\n   Dirección IPv4. . . . . . . . . . . . . . : 192.168.0.23(Preferido)\r\n\
                       \r\n   Puerta de enlace predeterminada . . . . . : 192.168.0.1\r\n\
                       \r\n   Servidores DNS. . . . . . . . . . . . . . : fe80::1%12\r\n\
                       \r\n                                       192.168.0.1\r\n\
                       \r\n                                       fec0:0:0:ffff::1%1\r\n\
                       \r\n                                       2001:db8::53\r\n\
                       \r\n                                       192.168.0.2\r\n\
                       \r\n   NetBIOS sobre TCP/IP. . . . . . . . . . . : habilitado\r\n\
                       \r\nWireless LAN adapter Wi-Fi:\r\n\
                       \r\n   Connection-specific DNS Suffix  . : lan\r\n\
                       \r\n   IPv4 Address. . . . . . . . . . . : 10.1.2.3(Preferred)\r\n\
                       \r\n   DNS Servers . . . . . . . . . . . : 10.1.2.1\r\n\
                       \r\n   Primary WINS Server . . . . . . . : 10.9.9.9\r\n";
        let content = content.replace("\r\n\r\n", "\r\n");
        assert_eq!(
            addresses(&["192.168.0.1", "2001:db8::53", "192.168.0.2", "10.1.2.1"]),
            parse_ipconfig(&content)
        );
        assert!(parse_ipconfig("").is_empty());
    }

    #[test]
    fn local_addresses_are_not_usable() {
        for address in addresses(&[
            "127.0.0.53",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fec0:0:0:ffff::1",
        ]) {
            assert!(!is_usable(address), "{}", address);
        }
        for address in addresses(&["192.168.1.1", "8.8.8.8", "2001:db8::53", "fd00::53"]) {
            assert!(is_usable(address), "{}", address);
        }
    }

    #[test]
    fn select_ipv4_servers_only() {
        let servers = addresses(&[
            "2001:db8::53",
            "127.0.0.53",
            "192.168.1.1",
            "192.168.1.1",
            "8.8.8.8",
            "8.8.4.4",
            "1.1.1.1",
        ]);
        assert_eq!(
            addresses(&["192.168.1.1", "8.8.8.8", "8.8.4.4"]),
            select_servers(&servers, |_| false)
        );
        assert!(select_servers(&addresses(&["2001:db8::53"]), |_| false).is_empty());
    }

    #[test]
    fn select_reachable_ipv6_servers() {
        let servers = addresses(&["fe80::1", "2001:db8::53", "fd00::53", "192.168.1.1"]);
        // the IPv4 server is preferred, whatever the order is
        assert_eq!(
            addresses(&["192.168.1.1", "2001:db8::53", "fd00::53"]),
            select_servers(&servers, |_| true)
        );
        assert_eq!(
            addresses(&["192.168.1.1", "fd00::53"]),
            select_servers(&servers, |address| address.segments()[0] == 0xfd00)
        );
    }
}
