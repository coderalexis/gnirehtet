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

    // The labels printed by ipconfig and netsh are localized, so query PowerShell instead.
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
    fn loopback_is_not_usable() {
        assert!(!is_usable(Ipv4Addr::new(127, 0, 0, 53)));
        assert!(!is_usable(Ipv4Addr::new(0, 0, 0, 0)));
        assert!(is_usable(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(is_usable(Ipv4Addr::new(8, 8, 8, 8)));
    }
}
