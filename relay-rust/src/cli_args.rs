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

use crate::routes;
use crate::system_dns;

pub const PARAM_SERIAL: u16 = 1;
pub const PARAM_DNS_SERVERS: u16 = 1 << 1;
pub const PARAM_ROUTES: u16 = 1 << 2;
pub const PARAM_PORT: u16 = 1 << 3;
pub const PARAM_IPV6: u16 = 1 << 4;
pub const PARAM_JSON: u16 = 1 << 5;
pub const PARAM_YES: u16 = 1 << 6;
pub const PARAM_JOURNAL: u16 = 1 << 7;
pub const PARAM_DAYS: u16 = 1 << 8;
pub const PARAM_LIVE_STATS: u16 = 1 << 9;
pub const PARAM_IGNORE_DEVICES: u16 = 1 << 10;
pub const PARAM_CHECK_OPTIONS: u16 = 1 << 11;

pub const DEFAULT_PORT: u16 = 31416;
const ERROR_DUPLICATE_DNS: &str = "Duplicate option: -d";
const ERROR_DUPLICATE_ROUTES: &str = "Duplicate option: -r";
const ERROR_DUPLICATE_PORT: &str = "Duplicate option: -p";
const ERROR_DUPLICATE_IPV6: &str = "Duplicate option: -6";
const ERROR_DUPLICATE_DAYS: &str = "Duplicate option: --days";
const ERROR_DUPLICATE_IGNORE_DEVICES: &str = "Duplicate option: --ignore-devices";
const ERROR_DUPLICATE_SERIAL: &str = "Duplicate option: -s";

pub struct CommandLineArguments {
    serial: Option<String>,
    dns_servers: Option<String>,
    routes: Option<String>,
    port: u16,
    ipv6: bool,
    json: bool,
    yes: bool,
    journal: bool,
    days: Option<u32>,
    live_stats: bool,
    ignore_devices: Option<String>,
    check_options: bool,
}

impl CommandLineArguments {
    // simple String as errors is sufficient, we never need to inspect them
    pub fn parse<S: Into<String>>(accepted_parameters: u16, args: Vec<S>) -> Result<Self, String> {
        let mut serial = None;
        let mut dns_servers = None;
        let mut routes = None;
        let mut port = 0;
        let mut ipv6 = false;
        let mut json = false;
        let mut yes = false;
        let mut journal = false;
        let mut days = None;
        let mut live_stats = false;
        let mut ignore_devices = None;
        let mut check_options = false;

        let mut iter = args.into_iter();
        while let Some(arg) = iter.next() {
            let arg = arg.into();
            if (accepted_parameters & PARAM_DNS_SERVERS) != 0 && "-d" == arg {
                if dns_servers.is_some() {
                    return Err(String::from(ERROR_DUPLICATE_DNS));
                }
                match iter.next() {
                    Some(value) => {
                        let value = value.into();
                        system_dns::parse_list(&value)?;
                        dns_servers = Some(value);
                    }
                    _ => {
                        return Err(String::from("Missing parameter for -d"));
                    }
                }
            } else if (accepted_parameters & PARAM_ROUTES) != 0 && "-r" == arg {
                if routes.is_some() {
                    return Err(String::from(ERROR_DUPLICATE_ROUTES));
                }
                match iter.next() {
                    Some(value) => {
                        let value = value.into();
                        routes::parse_list(&value)?;
                        routes = Some(value);
                    }
                    _ => {
                        return Err(String::from("Missing parameter for -r"));
                    }
                }
            } else if (accepted_parameters & PARAM_PORT) != 0 && "-p" == arg {
                if port != 0 {
                    return Err(String::from(ERROR_DUPLICATE_PORT));
                }
                match iter.next() {
                    Some(value) => {
                        let value = value.into();
                        port = value
                            .parse::<u16>()
                            .map_err(|_| format!("Invalid port: {}", value))?;
                        if port == 0 {
                            return Err(String::from("Invalid port: 0"));
                        }
                    }
                    _ => {
                        return Err(String::from("Missing parameter for -p"));
                    }
                }
            } else if (accepted_parameters & PARAM_IPV6) != 0 && ("-6" == arg || "--ipv6" == arg) {
                if ipv6 {
                    return Err(String::from(ERROR_DUPLICATE_IPV6));
                }
                ipv6 = true;
            } else if (accepted_parameters & PARAM_JSON) != 0 && "--json" == arg {
                json = true;
            } else if (accepted_parameters & PARAM_YES) != 0 && ("-y" == arg || "--yes" == arg) {
                yes = true;
            } else if (accepted_parameters & PARAM_JOURNAL) != 0 && "--journal" == arg {
                journal = true;
            } else if (accepted_parameters & PARAM_LIVE_STATS) != 0 && "--live-stats" == arg {
                live_stats = true;
            } else if (accepted_parameters & PARAM_CHECK_OPTIONS) != 0 && "--check-options" == arg {
                check_options = true;
            } else if (accepted_parameters & PARAM_IGNORE_DEVICES) != 0 && "--ignore-devices" == arg
            {
                if ignore_devices.is_some() {
                    return Err(String::from(ERROR_DUPLICATE_IGNORE_DEVICES));
                }
                match iter.next() {
                    Some(value) => {
                        ignore_devices = Some(value.into());
                    }
                    _ => {
                        return Err(String::from("Missing parameter for --ignore-devices"));
                    }
                }
            } else if (accepted_parameters & PARAM_DAYS) != 0 && "--days" == arg {
                if days.is_some() {
                    return Err(String::from(ERROR_DUPLICATE_DAYS));
                }
                match iter.next() {
                    Some(value) => {
                        let value = value.into();
                        let count = value.parse().ok().filter(|&count: &u32| count > 0);
                        if count.is_none() {
                            return Err(format!("Invalid number of days: {}", value));
                        }
                        days = count;
                    }
                    _ => {
                        return Err(String::from("Missing parameter for --days"));
                    }
                }
            } else if (accepted_parameters & PARAM_SERIAL) != 0 && "-s" == arg {
                // same as passing the serial without "-s", but with the same syntax as adb
                if serial.is_some() {
                    return Err(String::from(ERROR_DUPLICATE_SERIAL));
                }
                match iter.next() {
                    Some(value) => {
                        serial = Some(value.into());
                    }
                    _ => {
                        return Err(String::from("Missing parameter for -s"));
                    }
                }
            } else if arg.starts_with('-') {
                // do not consider it as a serial
                return Err(format!("Unexpected option: \"{}\"", arg));
            } else if (accepted_parameters & PARAM_SERIAL) != 0 && serial.is_none() {
                serial = Some(arg);
            } else {
                return Err(format!("Unexpected argument: \"{}\"", arg));
            }
        }
        if port == 0 {
            port = DEFAULT_PORT;
        }
        Ok(Self {
            serial,
            dns_servers,
            routes,
            port,
            ipv6,
            json,
            yes,
            journal,
            days,
            live_stats,
            ignore_devices,
            check_options,
        })
    }

    pub fn serial(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    pub fn dns_servers(&self) -> Option<&str> {
        self.dns_servers.as_deref()
    }

    pub fn routes(&self) -> Option<&str> {
        self.routes.as_deref()
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn ipv6(&self) -> bool {
        self.ipv6
    }

    pub fn json(&self) -> bool {
        self.json
    }

    pub fn yes(&self) -> bool {
        self.yes
    }

    pub fn journal(&self) -> bool {
        self.journal
    }

    pub fn days(&self) -> Option<u32> {
        self.days
    }

    pub fn live_stats(&self) -> bool {
        self.live_stats
    }

    pub fn ignore_devices(&self) -> Option<&str> {
        self.ignore_devices.as_deref()
    }

    pub fn check_options(&self) -> bool {
        self.check_options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the parameters of the command "start"
    const ACCEPT_ALL: u16 =
        PARAM_SERIAL | PARAM_DNS_SERVERS | PARAM_ROUTES | PARAM_PORT | PARAM_IPV6;

    #[test]
    fn test_no_args() {
        let args = CommandLineArguments::parse(ACCEPT_ALL, Vec::<&str>::new()).unwrap();
        assert!(args.serial.is_none());
        assert!(args.dns_servers.is_none());
    }

    #[test]
    fn test_serial_only() {
        let raw_args = vec!["myserial"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!("myserial", args.serial.unwrap());
    }

    #[test]
    fn test_invalid_paramater() {
        let raw_args = vec!["myserial", "other"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_dns_servers_only() {
        let raw_args = vec!["-d", "8.8.8.8"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert!(args.serial.is_none());
        assert_eq!("8.8.8.8", args.dns_servers.unwrap());
    }

    #[test]
    fn test_serial_and_dns_servers() {
        let raw_args = vec!["myserial", "-d", "8.8.8.8"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!("myserial", args.serial.unwrap());
        assert_eq!("8.8.8.8", args.dns_servers.unwrap());
    }

    #[test]
    fn test_dns_servers_and_serial() {
        let raw_args = vec!["-d", "8.8.8.8", "myserial"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!("myserial", args.serial.unwrap());
        assert_eq!("8.8.8.8", args.dns_servers.unwrap());
    }

    #[test]
    fn test_serial_with_no_dns_servers_parameter() {
        let raw_args = vec!["myserial", "-d"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_no_dns_servers_parameter() {
        let raw_args = vec!["-d"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_invalid_dns_servers_parameter() {
        for dns_servers in ["", "dns.google", "8.8.8.8,foo", "8.8.8.8, 1.1.1.1"] {
            assert!(CommandLineArguments::parse(ACCEPT_ALL, vec!["-d", dns_servers]).is_err());
        }
        let raw_args = vec!["-d", "8.8.8.8,2001:db8::53"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!(Some("8.8.8.8,2001:db8::53"), args.dns_servers());
    }

    #[test]
    fn test_routes_parameter() {
        let raw_args = vec!["-r", "1.2.3.0/24"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!("1.2.3.0/24", args.routes.unwrap());
    }

    #[test]
    fn test_invalid_routes_parameter() {
        for routes in ["10.0.0.1/8", "1.2.3.0/33", "0.0.0.0/0,abc", ""] {
            assert!(CommandLineArguments::parse(ACCEPT_ALL, vec!["-r", routes]).is_err());
        }
    }

    #[test]
    fn test_no_routes_parameter() {
        let raw_args = vec!["-r"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_port_parameter() {
        let raw_args = vec!["-p", "1234"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!(1234, args.port());
    }

    #[test]
    fn test_default_port() {
        let raw_args = vec!["myserial"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!(DEFAULT_PORT, args.port());
    }

    #[test]
    fn test_no_port_parameter() {
        let raw_args = vec!["-p"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_invalid_port_value() {
        let raw_args = vec!["-p", "abc"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_invalid_port_zero() {
        let raw_args = vec!["-p", "0"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_invalid_port_too_large() {
        let raw_args = vec!["-p", "65536"];
        assert!(CommandLineArguments::parse(ACCEPT_ALL, raw_args).is_err());
    }

    #[test]
    fn test_ipv6_parameter() {
        let args = CommandLineArguments::parse(ACCEPT_ALL, vec!["myserial"]).unwrap();
        assert!(!args.ipv6());

        for raw_args in [
            vec!["-6"],
            vec!["--ipv6"],
            vec!["-6", "-p", "1234", "myserial"],
        ] {
            let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
            assert!(args.ipv6());
        }
        // the option is not a serial
        let args = CommandLineArguments::parse(ACCEPT_ALL, vec!["-6", "myserial"]).unwrap();
        assert_eq!(Some("myserial"), args.serial());
    }

    #[test]
    fn test_duplicate_ipv6_parameter() {
        assert!(CommandLineArguments::parse(ACCEPT_ALL, vec!["-6", "--ipv6"]).is_err());
    }

    #[test]
    fn test_unexpected_ipv6_parameter() {
        assert!(CommandLineArguments::parse(PARAM_PORT, vec!["-6"]).is_err());
    }

    #[test]
    fn test_ipv6_routes_parameter() {
        let raw_args = vec!["-r", "0.0.0.0/0,fd00::/64"];
        let args = CommandLineArguments::parse(ACCEPT_ALL, raw_args).unwrap();
        assert_eq!(Some("0.0.0.0/0,fd00::/64"), args.routes());
        // only -6 adds a route for the whole IPv6 traffic
        assert!(!args.ipv6());

        for routes in ["fd00::/129", "::ffff:10.0.0.1/128"] {
            assert!(CommandLineArguments::parse(ACCEPT_ALL, vec!["-r", routes]).is_err());
        }
    }

    #[test]
    fn serial_option() {
        let parse = |args: Vec<&str>| CommandLineArguments::parse(PARAM_SERIAL | PARAM_PORT, args);
        let args = parse(vec!["-s", "emulator-5554", "-p", "1234"]).unwrap();
        assert_eq!(Some("emulator-5554"), args.serial());
        assert_eq!(1234, args.port());

        assert!(parse(vec!["-s"]).is_err());
        assert!(parse(vec!["-s", "a", "-s", "b"]).is_err());
        assert!(parse(vec!["a", "-s", "b"]).is_err());
        assert!(parse(vec!["-s", "a", "b"]).is_err());
        assert!(CommandLineArguments::parse(PARAM_PORT, vec!["-s", "a"]).is_err());
    }

    #[test]
    fn unknown_option_is_not_a_serial() {
        for option in ["--jsn", "-6", "--json", "--yes"] {
            assert!(CommandLineArguments::parse(PARAM_SERIAL, vec![option]).is_err());
        }
    }

    #[test]
    fn journal_option() {
        let parse = |args: Vec<&str>| CommandLineArguments::parse(PARAM_JOURNAL | PARAM_PORT, args);
        assert!(!parse(vec![]).unwrap().journal());
        let args = parse(vec!["--journal", "-p", "1234"]).unwrap();
        assert!(args.journal());
        assert_eq!(1234, args.port());
        assert!(CommandLineArguments::parse(ACCEPT_ALL, vec!["--journal"]).is_err());
    }

    #[test]
    fn days_option() {
        let parse = |args: Vec<&str>| CommandLineArguments::parse(PARAM_DAYS | PARAM_JSON, args);
        assert_eq!(None, parse(vec![]).unwrap().days());
        let args = parse(vec!["--days", "7", "--json"]).unwrap();
        assert_eq!(Some(7), args.days());
        assert!(args.json());
        for invalid in [
            vec!["--days"],
            vec!["--days", "0"],
            vec!["--days", "-1"],
            vec!["--days", "a"],
            vec!["--days", "--json"],
            vec!["--days", "1", "--days", "2"],
        ] {
            assert!(parse(invalid).is_err());
        }
        assert!(CommandLineArguments::parse(PARAM_JSON, vec!["--days", "1"]).is_err());
    }

    #[test]
    fn json_and_yes_options() {
        let args = CommandLineArguments::parse(PARAM_SERIAL | PARAM_JSON, vec!["--json", "a"]);
        let args = args.unwrap();
        assert!(args.json());
        assert!(!args.yes());
        assert_eq!(Some("a"), args.serial());
        for option in ["-y", "--yes"] {
            let args = CommandLineArguments::parse(PARAM_YES, vec![option]).unwrap();
            assert!(args.yes());
        }
        assert!(
            !CommandLineArguments::parse(PARAM_JSON, Vec::<String>::new())
                .unwrap()
                .json()
        );
    }
}
