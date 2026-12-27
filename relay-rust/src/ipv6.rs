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

use std::io;
use std::net::{Ipv6Addr, SocketAddr, UdpSocket};

/// Route used by the client if it does not receive any.
const DEFAULT_IPV4_ROUTE: &str = "0.0.0.0/0";
const DEFAULT_IPV6_ROUTE: &str = "::/0";

// Google public DNS
const INTERNET_ADDRESS: Ipv6Addr = Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888);

/// IPv6 network, for instance `2001:db8::/32`.
#[derive(Debug, PartialEq, Eq)]
struct Route {
    address: Ipv6Addr,
    prefix_length: u32,
}

impl Route {
    /// Parse an IPv6 route.
    ///
    /// Return `None` if this is not an IPv6 route (typically, an IPv4 one), and an error if it is
    /// invalid.
    fn parse(route: &str) -> Result<Option<Self>, String> {
        if !route.contains(':') {
            return Ok(None);
        }
        let (address, prefix_length) = route.split_once('/').unwrap_or((route, "128"));
        let address: Ipv6Addr = address
            .parse()
            .map_err(|_| format!("Invalid IPv6 address in route: {}", route))?;
        let prefix_length = prefix_length
            .parse()
            .ok()
            .filter(|&prefix_length| prefix_length <= 128)
            .ok_or_else(|| format!("Invalid prefix length in IPv6 route: {}", route))?;
        let network = Self::mask(address, prefix_length);
        if network != address {
            // Android does not accept it
            return Err(format!(
                "Invalid IPv6 route: {} (expected {}/{})",
                route, network, prefix_length
            ));
        }
        Ok(Some(Self {
            address,
            prefix_length,
        }))
    }

    fn mask(address: Ipv6Addr, prefix_length: u32) -> Ipv6Addr {
        // a shift by 128 bits would overflow
        let mask = u128::MAX.checked_shl(128 - prefix_length).unwrap_or(0);
        (u128::from(address) & mask).into()
    }

    fn contains(&self, address: Ipv6Addr) -> bool {
        Self::mask(address, self.prefix_length) == self.address
    }
}

fn split_list(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(str::trim)
}

fn parse_routes(routes: &str) -> impl Iterator<Item = Result<Route, String>> + '_ {
    split_list(routes).filter_map(|route| Route::parse(route).transpose())
}

/// Check the IPv6 routes of a list (the IPv4 ones are not checked).
pub fn check_routes(routes: &str) -> Result<(), String> {
    parse_routes(routes).try_for_each(|route| route.map(|_| ()))
}

/// Indicate whether the client sends the packets for this address to the relay server, according to
/// the routes it receives.
pub fn is_routed(routes: Option<&str>, address: Ipv6Addr) -> bool {
    parse_routes(routes.unwrap_or(DEFAULT_IPV4_ROUTE))
        .flatten()
        .any(|route| route.contains(address))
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
    let routes = routes.unwrap_or(DEFAULT_IPV4_ROUTE);
    if parse_routes(routes)
        .flatten()
        .any(|route| route.prefix_length == 0)
    {
        // explicitly requested
        return Ok(routes.to_string());
    }
    check_connectivity()?;
    Ok(format!("{},{}", routes, DEFAULT_IPV6_ROUTE))
}

/// Check whether this computer has a route to the IPv6 Internet.
///
/// Nothing is sent: connecting a UDP socket only selects a route and a local address.
pub fn check_connectivity() -> io::Result<()> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?;
    socket.connect((INTERNET_ADDRESS, 53))?;
    match socket.local_addr()? {
        SocketAddr::V6(address)
            if !address.ip().is_unspecified()
                && !address.ip().is_loopback()
                && !address.ip().is_unicast_link_local() =>
        {
            Ok(())
        }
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
    split_list(dns_servers).partition(|server| match server.parse() {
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
    fn valid_routes() {
        for routes in [
            "",
            "0.0.0.0/0",
            "not checked,1.2.3.4/99",
            "::/0",
            "0.0.0.0/0, fd00::/64",
            "2001:db8::1",
            "2001:db8::1/128,2001:db8:8000::/33",
        ] {
            assert_eq!(Ok(()), check_routes(routes), "{}", routes);
        }
    }

    #[test]
    fn invalid_routes() {
        for routes in [
            "fd00::/129",
            "fd00::/",
            "fd00::/-1",
            "fd00::/a",
            "fd00:::/64",
            "fd00::g/64",
            "[fd00::]/64",
            "0.0.0.0/0,fd00::/64/64",
            // the address is not the one of the network
            "fd00::1/64",
            "2001:db8:8000::/32",
        ] {
            assert!(check_routes(routes).is_err(), "{}", routes);
        }
        assert!(check_routes("fd00::1/64")
            .unwrap_err()
            .contains("fd00::/64"));
    }

    #[test]
    fn routed_addresses() {
        assert!(!routed(None, "2001:db8::1"));
        assert!(!routed(Some("0.0.0.0/0"), "2001:db8::1"));
        assert!(routed(Some("0.0.0.0/0,::/0"), "2001:db8::1"));
        assert!(routed(Some("fd00::/64, 2001:db8::/32"), "2001:db8::1"));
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
    fn connectivity_check_does_not_panic() {
        // the result depends on the network of this computer
        let _ = check_connectivity();
    }
}
