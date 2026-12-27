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

//! Routes sent to the client.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Network, for instance `10.0.0.0/8` or `2001:db8::/32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    address: IpAddr,
    prefix_length: u32,
}

impl Route {
    /// Parse a route: an address, optionally followed by a prefix length.
    ///
    /// Everything that Android would refuse is an error, because it would not be reported on this
    /// computer: the client would just not start.
    fn parse(route: &str) -> Result<Self, String> {
        let (address, prefix_length) = match route.split_once('/') {
            Some((address, prefix_length)) => (address, Some(prefix_length)),
            None => (route, None),
        };
        let address: IpAddr = address
            .parse()
            .map_err(|_| format!("Invalid address in route: \"{}\"", route))?;
        if let IpAddr::V6(address) = address {
            if let Some(ipv4) = address.to_ipv4_mapped() {
                // Java converts it to an IPv4 address, so its prefix length would be invalid
                return Err(format!(
                    "Invalid route: \"{}\" (use the IPv4 address {} instead)",
                    route, ipv4
                ));
            }
        }
        let max_prefix_length = match address {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        let prefix_length = match prefix_length {
            Some(prefix_length) => prefix_length
                .parse()
                .ok()
                .filter(|&prefix_length| prefix_length <= max_prefix_length)
                .ok_or_else(|| {
                    format!(
                        "Invalid prefix length in route: \"{}\" (expected 0 to {})",
                        route, max_prefix_length
                    )
                })?,
            None => max_prefix_length,
        };
        if address.is_loopback() {
            return Err(format!(
                "Invalid route: \"{}\" (the loopback interface cannot be redirected)",
                route
            ));
        }
        let network = Self::mask(address, prefix_length);
        if network != address {
            return Err(format!(
                "Invalid route: \"{}\" (expected {}/{})",
                route, network, prefix_length
            ));
        }
        Ok(Self {
            address,
            prefix_length,
        })
    }

    /// Return the address of the network containing `address`.
    fn mask(address: IpAddr, prefix_length: u32) -> IpAddr {
        // a shift by the size of the integer would overflow
        match address {
            IpAddr::V4(address) => {
                let mask = u32::MAX.checked_shl(32 - prefix_length).unwrap_or(0);
                Ipv4Addr::from(u32::from(address) & mask).into()
            }
            IpAddr::V6(address) => {
                let mask = u128::MAX.checked_shl(128 - prefix_length).unwrap_or(0);
                Ipv6Addr::from(u128::from(address) & mask).into()
            }
        }
    }

    /// Indicate whether this route redirects the whole IPv6 traffic.
    pub fn is_ipv6_default(&self) -> bool {
        self.address.is_ipv6() && self.prefix_length == 0
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        self.address.is_ipv6() == address.is_ipv6()
            && Self::mask(address, self.prefix_length) == self.address
    }
}

/// Parse a list of routes separated by commas.
///
/// The spaces are not accepted: they would split the argument in the shell of the device.
pub fn parse_list(routes: &str) -> Result<Vec<Route>, String> {
    routes.split(',').map(Route::parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_invalid(routes: &str, expected_message: &str) {
        let message = parse_list(routes).expect_err(routes);
        assert!(message.contains(expected_message), "{}", message);
    }

    #[test]
    fn valid_routes() {
        for (routes, count) in [
            ("0.0.0.0/0", 1),
            ("10.0.0.0/8", 1),
            ("1.2.3.4", 1),
            ("10.0.0.0/08", 1),
            ("1.2.3.4/32,1.2.3.4/31,128.0.0.0/1", 3),
            ("::/0", 1),
            ("0.0.0.0/0,fd00::/64", 2),
            ("2001:db8::1", 1),
            ("2001:db8::1/128,2001:db8:8000::/33", 2),
            // not mapped, although it ends with an IPv4 address
            ("64:ff9b::/96,64:ff9b::1.2.3.4", 2),
        ] {
            assert_eq!(Ok(count), parse_list(routes).map(|list| list.len()));
        }
    }

    #[test]
    fn invalid_addresses() {
        for routes in [
            "",
            "/0",
            "abc",
            "example.com",
            "10.0.0/8",
            "10.0.0.0.0/8",
            "10.0.0.256",
            "fd00:::/64",
            "fd00::g/64",
            "[fd00::]/64",
            "fe80::1%eth0",
            "0.0.0.0/0,",
            "0.0.0.0/0, fd00::/64",
            // a leading zero is ambiguous (it may be an octal number)
            "010.0.0.0/8",
            "10.00.0.0/8",
            "0.0.0.00/0",
            "1.2.3.04",
            "0x0a.0.0.0/8",
            "10.0.0.\u{660}/8",
        ] {
            assert_invalid(routes, "Invalid address in route");
        }
    }

    #[test]
    fn invalid_prefix_lengths() {
        for routes in [
            "0.0.0.0/33",
            "0.0.0.0/",
            "0.0.0.0/-1",
            "0.0.0.0/a",
            "0.0.0.0/255.0.0.0",
            "10.0.0.0/\u{668}",
            "fd00::/129",
            "fd00::/",
            "fd00::/-1",
            "fd00::/a",
            "0.0.0.0/0,fd00::/64/64",
        ] {
            assert_invalid(routes, "Invalid prefix length in route");
        }
    }

    #[test]
    fn routes_with_host_bits() {
        assert_invalid("10.0.0.1/8", "expected 10.0.0.0/8");
        assert_invalid("1.2.3.4/0", "expected 0.0.0.0/0");
        assert_invalid("0.0.0.0/0,1.2.3.5/31", "expected 1.2.3.4/31");
        assert_invalid("fd00::1/64", "expected fd00::/64");
        assert_invalid("::1:0/0", "expected ::/0");
        assert_invalid("2001:db8:8000::/32", "expected 2001:db8::/32");
    }

    #[test]
    fn ipv4_mapped_routes() {
        // for Android, these are IPv4 addresses
        for routes in [
            "::ffff:10.0.0.1",
            "::ffff:10.0.0.1/128",
            "0.0.0.0/0,::ffff:a00:1/128",
        ] {
            assert_invalid(routes, "use the IPv4 address 10.0.0.1 instead");
        }
        assert_invalid("::ffff:0:0/96", "use the IPv4 address 0.0.0.0 instead");
    }

    #[test]
    fn loopback_routes() {
        for routes in ["127.0.0.0/8", "127.0.0.1", "::1", "::1/128"] {
            assert_invalid(routes, "loopback");
        }
    }

    #[test]
    fn contains() {
        let contains = |route: &str, address: &str| {
            Route::parse(route)
                .unwrap()
                .contains(address.parse().unwrap())
        };
        assert!(contains("0.0.0.0/0", "1.2.3.4"));
        assert!(contains("10.0.0.0/8", "10.1.2.3"));
        assert!(!contains("10.0.0.0/8", "11.0.0.0"));
        assert!(contains("::/0", "2001:db8::1"));
        assert!(contains("2001:db8::/32", "2001:db8::1"));
        assert!(!contains("fd00::/64", "2001:db8::1"));
        assert!(contains("2001:db8::1", "2001:db8::1"));
        assert!(!contains("2001:db8::1", "2001:db8::2"));
        // the IP versions are independent
        assert!(!contains("0.0.0.0/0", "::"));
        assert!(!contains("::/0", "0.0.0.0"));
    }
}
