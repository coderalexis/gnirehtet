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

use std::net::Ipv4Addr;

const MAX_SERVERS: usize = 3;

/// Return the IPv4 DNS servers of this computer usable by the device (possibly none).
pub fn servers() -> Vec<Ipv4Addr> {
    let mut servers = Vec::new();
    for server in read_servers() {
        if is_usable(server) && !servers.contains(&server) {
            servers.push(server);
            if servers.len() == MAX_SERVERS {
                break;
            }
        }
    }
    servers
}

/// A loopback address would designate the device itself, not this computer.
fn is_usable(server: Ipv4Addr) -> bool {
    !server.is_loopback() && !server.is_unspecified() && !server.is_broadcast()
}

/// Parse the IPv4 addresses of the `nameserver` lines of a `resolv.conf` file.
#[cfg_attr(windows, allow(dead_code))]
fn parse_resolv_conf(content: &str) -> Vec<Ipv4Addr> {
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
fn parse_ipconfig(content: &str) -> Vec<Ipv4Addr> {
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
            } else if !is_ipv6(value) {
                // not a server anymore
                in_dns_list = false;
            }
        }
    }
    servers
}

/// Indicate whether the value is an IPv6 address (possibly with a zone, like `fe80::1%12`).
#[cfg_attr(not(windows), allow(dead_code))]
fn is_ipv6(value: &str) -> bool {
    let address = value.split('%').next().unwrap_or(value);
    address.parse::<std::net::Ipv6Addr>().is_ok()
}

/// Parse a list of IPv4 addresses, one per line (ignore anything else).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_address_lines(content: &str) -> Vec<Ipv4Addr> {
    content
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

#[cfg(not(windows))]
fn read_servers() -> Vec<Ipv4Addr> {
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
fn read_servers() -> Vec<Ipv4Addr> {
    use std::process::{Command, Stdio};

    // ipconfig is fast, but its output is localized, so it is parsed with a heuristic
    let output = Command::new("ipconfig")
        .arg("/all")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    if let Ok(output) = output {
        let servers = parse_ipconfig(&String::from_utf8_lossy(&output.stdout));
        if servers.iter().any(|&server| is_usable(server)) {
            return servers;
        }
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
    match output {
        Ok(output) => parse_address_lines(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_resolv_conf_file() {
        let content = "# This is a comment\n\
                       domain example.org\n\
                       nameserver 192.168.1.1\n\
                       nameserver\t10.0.0.53  # with a comment\n\
                       nameserver fe80::1%eth0\n\
                       nameserver not-an-address\n\
                       #nameserver 1.2.3.4\n\
                       options edns0\n";
        assert_eq!(
            vec![Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(10, 0, 0, 53)],
            parse_resolv_conf(content)
        );
    }

    #[test]
    fn parse_lines() {
        let content = "192.168.1.1\r\n  8.8.4.4  \r\n\r\nfe80::1\r\ngarbage\r\n";
        assert_eq!(
            vec![Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(8, 8, 4, 4)],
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
                       \r\n                                       192.168.0.2\r\n\
                       \r\n   NetBIOS sobre TCP/IP. . . . . . . . . . . : habilitado\r\n\
                       \r\nWireless LAN adapter Wi-Fi:\r\n\
                       \r\n   Connection-specific DNS Suffix  . : lan\r\n\
                       \r\n   IPv4 Address. . . . . . . . . . . : 10.1.2.3(Preferred)\r\n\
                       \r\n   DNS Servers . . . . . . . . . . . : 10.1.2.1\r\n\
                       \r\n   Primary WINS Server . . . . . . . : 10.9.9.9\r\n";
        let content = content.replace("\r\n\r\n", "\r\n");
        assert_eq!(
            vec![
                Ipv4Addr::new(192, 168, 0, 1),
                Ipv4Addr::new(192, 168, 0, 2),
                Ipv4Addr::new(10, 1, 2, 1)
            ],
            parse_ipconfig(&content)
        );
        assert!(parse_ipconfig("").is_empty());
    }

    #[test]
    fn loopback_is_not_usable() {
        assert!(!is_usable(Ipv4Addr::new(127, 0, 0, 53)));
        assert!(!is_usable(Ipv4Addr::new(0, 0, 0, 0)));
        assert!(is_usable(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(is_usable(Ipv4Addr::new(8, 8, 8, 8)));
    }
}
