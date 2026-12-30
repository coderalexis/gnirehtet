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

//! What is checked by the command `status`: the messages, and how to fix the problems.
//!
//! They are the same in the text and in the JSON reports.

use crate::adb::AdbNotFound;
use crate::execution_error::CommandExecutionError;
use std::fmt::Display;
use std::net::IpAddr;
use std::time::Duration;

/// How long to wait for the answer of adb to each command.
pub const ADB_TIMEOUT: Duration = Duration::from_secs(10);

macro_rules! codes {
    ($($code:ident: $id:literal;)*) => {
        /// Identify what is wrong more precisely than the check, so that another program can translate
        /// the message and the hint. The identifiers must not change.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Code { $($code,)* }

        impl Code {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$code,)*];

            /// Identifier used by `status --json`.
            pub fn id(self) -> &'static str {
                match self { $(Self::$code => $id,)* }
            }
        }
    };
}

// The other programs only know the ones of testdata/status/problem-codes.txt
codes! {
    AdbNotFound: "adb_not_found";
    AdbVariableInvalid: "adb_variable_invalid";
    AdbFailed: "adb_failed";
    AdbTimeout: "adb_timeout";
    NoDevice: "no_device";
    DeviceUnauthorized: "device_unauthorized";
    DeviceOffline: "device_offline";
    DeviceNoPermissions: "device_no_permissions";
    DeviceNotFound: "device_not_found";
    DeviceState: "device_state";
    DeviceNoAnswer: "device_no_answer";
    ClientNotInstalled: "client_not_installed";
    ClientVersion: "client_version";
    TunnelMissing: "tunnel_missing";
    TunnelPort: "tunnel_port";
    RelayNotListening: "relay_not_listening";
    VpnInactive: "vpn_inactive";
    DnsNoAnswer: "dns_no_answer";
}

/// The result of a check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// Identifier of the check in the JSON report.
    pub id: &'static str,
    pub ok: bool,
    pub message: String,
    /// How to fix it, if it is not `ok` (possibly empty).
    pub hint: &'static str,
    /// What is wrong, if it is not `ok`.
    pub code: Code,
    /// The values contained in the message, if it is not `ok`.
    pub args: Vec<String>,
}

impl Check {
    fn new(
        id: &'static str,
        ok: bool,
        message: impl Into<String>,
        hint: &'static str,
        code: Code,
        args: &[&dyn Display],
    ) -> Self {
        Self {
            id,
            ok,
            message: message.into(),
            hint: if ok { "" } else { hint },
            code,
            args: args.iter().map(|arg| arg.to_string()).collect(),
        }
    }
}

pub fn device(connected: bool) -> Check {
    Check::new(
        "device",
        connected,
        if connected {
            "The device is connected via adb"
        } else {
            "No device is available via adb"
        },
        "check the USB cable and that adb debugging is enabled (see 'adb devices'); if several \
         devices are connected, pass the serial",
        Code::NoDevice,
        &[],
    )
}

/// Report that there is no device at all (for the JSON report, which contains all the devices).
pub fn any_device(connected: bool) -> Check {
    Check::new(
        "device",
        connected,
        if connected {
            "A device is connected via adb"
        } else {
            "No device is available via adb"
        },
        "check the USB cable and that adb debugging is enabled (see 'adb devices')",
        Code::NoDevice,
        &[],
    )
}

/// Explain how to make a device usable, from the state reported by adb.
pub fn device_state_hint(state: &str) -> &'static str {
    match state {
        "unauthorized" => "accept the USB debugging request on the device",
        "offline" => "unplug it and plug it back",
        _ => "",
    }
}

/// Check the state reported by adb (for the JSON report, which contains all the devices).
pub fn device_state(state: &str, ready: bool) -> Check {
    let (code, args): (_, &[&dyn Display]) = match state {
        "unauthorized" => (Code::DeviceUnauthorized, &[]),
        "offline" => (Code::DeviceOffline, &[]),
        "no permissions" => (Code::DeviceNoPermissions, &[]),
        "not_found" => (Code::DeviceNotFound, &[]),
        _ => (Code::DeviceState, &[&state]),
    };
    Check::new(
        "device_state",
        ready,
        format!("The state of the device is '{}'", state),
        device_state_hint(state),
        code,
        args,
    )
}

/// Check that the commands executed on a usable device work (for the JSON report).
pub fn device_answer(answers: bool) -> Check {
    Check::new(
        "device_answer",
        answers,
        if answers {
            "The device answers to adb"
        } else {
            "The device does not answer to adb"
        },
        "unplug it and plug it back",
        Code::DeviceNoAnswer,
        &[],
    )
}

/// Check the version code of the client, or `None` if it is not installed.
pub fn client(version_code: Option<&str>, required: &str) -> Check {
    const HINT: &str = "run 'gnirehtet install'";
    let (ok, message) = match version_code {
        Some(version_code) if version_code == required => {
            (true, "The client is installed on the device".to_string())
        }
        Some(version_code) => (
            false,
            format!(
                "The client installed on the device has version code {} (expected {})",
                version_code, required
            ),
        ),
        None => (
            false,
            "The client is not installed on the device".to_string(),
        ),
    };
    match version_code {
        Some(version_code) => {
            let args: [&dyn Display; 2] = [&version_code, &required];
            Check::new("client", ok, message, HINT, Code::ClientVersion, &args)
        }
        None => Check::new("client", ok, message, HINT, Code::ClientNotInstalled, &[]),
    }
}

/// Check the port of the tunnel, or `None` if it is not set up.
pub fn tunnel(tunnel_port: Option<u16>, port: u16) -> Check {
    match tunnel_port {
        Some(tunnel_port) => Check::new(
            "tunnel",
            tunnel_port == port,
            if tunnel_port == port {
                format!("The tunnel to port {} is set up", port)
            } else {
                format!(
                    "The tunnel targets port {} instead of port {}",
                    tunnel_port, port
                )
            },
            "run 'gnirehtet tunnel' (with the same -p option as the relay server)",
            Code::TunnelPort,
            &[&tunnel_port, &port],
        ),
        None => Check::new(
            "tunnel",
            false,
            "The tunnel is not set up (it is lost when the device is unplugged)",
            "run 'gnirehtet tunnel'",
            Code::TunnelMissing,
            &[],
        ),
    }
}

pub fn relay(listening: bool, port: u16) -> Check {
    Check::new(
        "relay",
        listening,
        if listening {
            format!("The relay server listens on port {}", port)
        } else {
            format!("The relay server does not listen on port {}", port)
        },
        "run 'gnirehtet relay' (or 'gnirehtet run') and keep it open",
        Code::RelayNotListening,
        &[&port],
    )
}

pub fn vpn(active: bool, ipv6: bool) -> Check {
    Check::new(
        "vpn",
        active,
        if !active {
            "The VPN is not active on the device"
        } else if ipv6 {
            "The VPN is active on the device (IPv4 and IPv6)"
        } else {
            "The VPN is active on the device"
        },
        "run 'gnirehtet start' and accept the connection request on the device",
        Code::VpnInactive,
        &[],
    )
}

pub fn dns(server: IpAddr, answers: bool) -> Check {
    Check::new(
        "dns",
        answers,
        if answers {
            format!("The DNS server {} answers from this computer", server)
        } else {
            format!(
                "The DNS server {} does not answer from this computer",
                server
            )
        },
        "it may be blocked on this network: pass reachable DNS servers with -d",
        Code::DnsNoAnswer,
        &[&server],
    )
}

/// Report that adb is not usable (for the JSON report: the text one only prints the error).
pub fn adb_error(error: &CommandExecutionError) -> Check {
    let message = error.to_string();
    let (code, args): (_, &[&dyn Display]) = match error {
        _ if error.is_timeout() => return adb_timeout(),
        CommandExecutionError::AdbNotFound(AdbNotFound::InvalidVariable(value)) => {
            (Code::AdbVariableInvalid, &[value])
        }
        CommandExecutionError::AdbNotFound(AdbNotFound::NotFound(_)) => (Code::AdbNotFound, &[]),
        _ => (Code::AdbFailed, &[&message]),
    };
    Check::new("adb", false, message.as_str(), "", code, args)
}

/// Report that adb had to be killed.
pub fn adb_timeout() -> Check {
    timeout("adb")
}

/// Same as `adb_timeout()`, for a command executed on a device (for the JSON report).
pub fn device_timeout() -> Check {
    timeout("device_answer")
}

fn timeout(id: &'static str) -> Check {
    Check::new(
        id,
        false,
        format!(
            "adb did not answer within {} seconds",
            ADB_TIMEOUT.as_secs()
        ),
        "unplug the device and plug it back, or restart adb with 'adb kill-server'",
        Code::AdbTimeout,
        &[&ADB_TIMEOUT.as_secs()],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution_error::{Cmd, ProcessIoError};
    use crate::status::testdata;
    use std::collections::BTreeSet;
    use std::io;

    /// All the possible problems of the JSON report.
    fn problems() -> Vec<Check> {
        let timeout = ProcessIoError::new(
            Cmd::new("adb", vec!["devices"]),
            io::ErrorKind::TimedOut.into(),
        );
        vec![
            adb_error(&AdbNotFound::NotFound(Vec::new()).into()),
            adb_error(&AdbNotFound::InvalidVariable("value".to_string()).into()),
            adb_error(&CommandExecutionError::Other("error".to_string())),
            adb_error(&timeout.into()),
            device_timeout(),
            any_device(false),
            device_state("unauthorized", false),
            device_state("offline", false),
            device_state("no permissions", false),
            device_state("not_found", false),
            device_state("recovery", false),
            device_answer(false),
            client(None, "15"),
            client(Some("14"), "15"),
            tunnel(None, 31416),
            tunnel(Some(1234), 31416),
            relay(false, 31416),
            vpn(false, false),
            dns(IpAddr::from([8, 8, 8, 8]), false),
        ]
    }

    /// The tests of the tray program check that it translates all the ones of this file.
    #[test]
    fn documented_codes() {
        let problems = problems();
        for code in Code::ALL {
            let is_code = |check: &Check| check.code == *code;
            assert!(problems.iter().any(is_code), "{} is not tested", code.id());
        }
        let actual: BTreeSet<_> = problems
            .iter()
            .map(|check| format!("{} {}", check.code.id(), check.args.len()))
            .collect();
        let expected: BTreeSet<_> = testdata!("status/problem-codes.txt")
            .lines()
            .map(String::from)
            .collect();
        assert_eq!(expected, actual);
    }

    /// The arguments are the values of the message, in the same order.
    #[test]
    fn arguments() {
        for check in problems() {
            assert!(!check.ok);
            let mut rest = check.message.as_str();
            for arg in &check.args {
                let (_, after) = rest.split_once(arg.as_str()).expect(&check.message);
                rest = after;
            }
        }
        assert_eq!(["14", "15"], client(Some("14"), "15").args[..]);
        assert_eq!(["10"], adb_timeout().args[..]);
    }
}
