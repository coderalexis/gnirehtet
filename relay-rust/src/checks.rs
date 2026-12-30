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

use crate::execution_error::CommandExecutionError;
use std::net::IpAddr;
use std::time::Duration;

/// How long to wait for the answer of adb to each command.
pub const ADB_TIMEOUT: Duration = Duration::from_secs(10);

/// The result of a check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// Identifier of the check in the JSON report.
    pub id: &'static str,
    pub ok: bool,
    pub message: String,
    /// How to fix it, if it is not `ok` (possibly empty).
    pub hint: &'static str,
}

impl Check {
    fn new(id: &'static str, ok: bool, message: impl Into<String>, hint: &'static str) -> Self {
        Self {
            id,
            ok,
            message: message.into(),
            hint: if ok { "" } else { hint },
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
    Check::new(
        "device_state",
        ready,
        format!("The state of the device is '{}'", state),
        device_state_hint(state),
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
    Check::new("client", ok, message, HINT)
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
        ),
        None => Check::new(
            "tunnel",
            false,
            "The tunnel is not set up (it is lost when the device is unplugged)",
            "run 'gnirehtet tunnel'",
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
    )
}

/// Report that adb is not usable (for the JSON report: the text one only prints the error).
pub fn adb_error(error: &CommandExecutionError) -> Check {
    if error.is_timeout() {
        adb_timeout()
    } else {
        Check::new("adb", false, error.to_string(), "")
    }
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
    )
}
