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

//! Configuration of IPv6 on the client.
//!
//! The client enables IPv6 only if it receives at least one IPv6 route.

use crate::routes::{self, Route};
use std::io;
use std::net::{Ipv6Addr, SocketAddr, UdpSocket};

/// Route used by the client if it does not receive any.
const DEFAULT_IPV4_ROUTE: &str = "0.0.0.0/0";
const DEFAULT_IPV6_ROUTE: &str = "::/0";

// Google public DNS
const INTERNET_ADDRESS: Ipv6Addr = Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888);

/// Parse the routes requested by the user, already checked by the parser of the command line.
fn parse_routes(routes: Option<&str>) -> Vec<Route> {
    routes::parse_list(routes.unwrap_or(DEFAULT_IPV4_ROUTE)).unwrap_or_default()
}

/// Indicate whether the client sends the packets for this address to the relay server, according to
/// the routes it receives.
pub fn is_routed(routes: Option<&str>, address: Ipv6Addr) -> bool {
    parse_routes(routes)
        .iter()
        .any(|route| route.contains(address.into()))
}

/// Add a route for the whole IPv6 traffic, if this computer has IPv6 connectivity.
///
/// Otherwise, the applications of the device would try to use IPv6 and wait for timeouts, so an
/// error is returned, and the routes must not be changed.
///
/// The routes are never removed: an explicit IPv6 route may be useful without any connectivity.
///
/// `check_connectivity` is a parameter for tests, see `check_connectivity()`.
pub fn add_default_route<F>(routes: Option<&str>, check_connectivity: F) -> io::Result<String>
where
    F: FnOnce() -> io::Result<()>,
{
    let explicit = parse_routes(routes).iter().any(Route::is_ipv6_default);
    let routes = routes.unwrap_or(DEFAULT_IPV4_ROUTE);
    if explicit {
        return Ok(routes.to_string());
    }
    check_connectivity()?;
    Ok(format!("{},{}", routes, DEFAULT_IPV6_ROUTE))
}

/// Indicate whether an address of this computer may be used to reach the Internet.
///
/// A router may announce a unique local prefix (`fc00::/7`) and a default route while it has no
/// IPv6 access to the Internet: having only such an address is not sufficient. (Some networks
/// translate these addresses, but it is very uncommon, and an explicit route is still possible.)
fn is_global(address: &Ipv6Addr) -> bool {
    !address.is_unspecified()
        && !address.is_loopback()
        && !address.is_unicast_link_local()
        && !address.is_unique_local()
        && address.to_ipv4_mapped().is_none()
}

/// Check whether this computer has a route to the IPv6 Internet.
///
/// Nothing is sent: connecting a UDP socket only selects a route and a local address.
pub fn check_connectivity() -> io::Result<()> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?;
    socket.connect((INTERNET_ADDRESS, 53))?;
    match socket.local_addr()? {
        SocketAddr::V6(address) if is_global(address.ip()) => Ok(()),
        address => Err(io::Error::other(format!(
            "no global IPv6 address, only {}",
            address.ip()
        ))),
    }
}

/// Split a list of DNS servers in two: the ones usable by the client and the IPv6 ones it cannot
/// reach through the relay server.
///
/// Anything which is not an IPv6 address is considered as usable.
pub fn split_dns_servers<'a>(
    dns_servers: &'a str,
    routes: Option<&str>,
) -> (Vec<&'a str>, Vec<&'a str>) {
    let servers = dns_servers.split(',').map(str::trim);
    servers.partition(|server| match server.parse() {
        Ok(address) => is_routed(routes, address),
        Err(_) => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connectivity() -> io::Result<()> {
        Ok(())
    }

    fn no_connectivity() -> io::Result<()> {
        Err(io::ErrorKind::NetworkUnreachable.into())
    }

    fn routed(routes: Option<&str>, address: &str) -> bool {
        is_routed(routes, address.parse().unwrap())
    }

    #[test]
    fn default_route_with_connectivity() {
        assert_eq!(
            "0.0.0.0/0,::/0",
            add_default_route(None, connectivity).unwrap()
        );
        assert_eq!(
            "10.0.0.0/8,::/0",
            add_default_route(Some("10.0.0.0/8"), connectivity).unwrap()
        );
        assert_eq!(
            "0.0.0.0/0,fd00::/64,::/0",
            add_default_route(Some("0.0.0.0/0,fd00::/64"), connectivity).unwrap()
        );
    }

    #[test]
    fn default_route_without_connectivity() {
        for routes in [None, Some("0.0.0.0/0"), Some("0.0.0.0/0,fd00::/64")] {
            let err = add_default_route(routes, no_connectivity).unwrap_err();
            assert_eq!(io::ErrorKind::NetworkUnreachable, err.kind());
        }
    }

    #[test]
    fn explicit_default_route() {
        // it is honored even without connectivity, and not added twice
        for check_connectivity in [connectivity, no_connectivity] {
            assert_eq!(
                "0.0.0.0/0,::/0",
                add_default_route(Some("0.0.0.0/0,::/0"), check_connectivity).unwrap()
            );
        }
    }

    #[test]
    fn routed_addresses() {
        assert!(!routed(None, "2001:db8::1"));
        assert!(!routed(Some("0.0.0.0/0"), "2001:db8::1"));
        assert!(routed(Some("0.0.0.0/0,::/0"), "2001:db8::1"));
        assert!(routed(Some("fd00::/64,2001:db8::/32"), "2001:db8::1"));
        assert!(!routed(Some("fd00::/64"), "2001:db8::1"));
        assert!(routed(Some("2001:db8::1"), "2001:db8::1"));
        assert!(!routed(Some("2001:db8::1"), "2001:db8::2"));
    }

    #[test]
    fn dns_servers_of_both_versions() {
        let dns_servers = "8.8.8.8, 2001:db8::1,fd00::1";
        assert_eq!(
            (vec!["8.8.8.8"], vec!["2001:db8::1", "fd00::1"]),
            split_dns_servers(dns_servers, None)
        );
        assert_eq!(
            (vec!["8.8.8.8", "fd00::1"], vec!["2001:db8::1"]),
            split_dns_servers(dns_servers, Some("0.0.0.0/0,fd00::/64"))
        );
        assert_eq!(
            (vec!["8.8.8.8", "2001:db8::1", "fd00::1"], vec![]),
            split_dns_servers(dns_servers, Some("0.0.0.0/0,::/0"))
        );
        assert_eq!(
            (vec![], vec!["fd00::1"]),
            split_dns_servers("fd00::1", Some("0.0.0.0/0"))
        );
    }

    #[test]
    fn global_addresses() {
        for address in ["2001:db8::1", "2a00:1450:4003:80e::200e", "2620:fe::fe"] {
            assert!(is_global(&address.parse().unwrap()), "{}", address);
        }
        for address in [
            "::",
            "::1",
            "fe80::1234",
            // unique local addresses
            "fc00::1",
            "fd00::2",
            "fd12:3456:789a:1::1",
            "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            "::ffff:192.168.1.2",
        ] {
            assert!(!is_global(&address.parse().unwrap()), "{}", address);
        }
    }

    #[test]
    fn connectivity_check_does_not_panic() {
        // the result depends on the network of this computer
        let _ = check_connectivity();
    }
}
