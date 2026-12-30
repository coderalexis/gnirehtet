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

//! Install, start and stop the client on a device, and set up its tunnel.

use crate::adb_commands::{adb_output, exec_adb};
use crate::cli_args::CommandLineArguments;
use crate::execution_error::CommandExecutionError;
use crate::ipv6;
use crate::status;
use crate::system_dns;
use crate::{REQUIRED_APK_VERSION_CODE, TAG};
use relaylib::journal::{self, ErrorCategory, Event};
use std::net::IpAddr;
use std::thread;
use std::time::Duration;

/// Far more than the time necessary to start the VPN, once the user has accepted it.
const VPN_CHECK_DELAY: Duration = Duration::from_secs(10);

#[inline]
fn get_apk_path() -> Result<String, CommandExecutionError> {
    match std::env::var_os("GNIREHTET_APK") {
        Some(path) => path.into_string().map_err(|path| {
            CommandExecutionError::Other(format!(
                "Invalid characters in GNIREHTET_APK: {}",
                path.display()
            ))
        }),
        None => Ok("gnirehtet.apk".to_string()),
    }
}

/// Parameters of the commands which start a client.
#[derive(Clone)]
pub struct StartOptions {
    pub dns_servers: Option<String>,
    pub routes: Option<String>,
    pub ipv6: bool,
    pub port: u16,
    pub journal: bool,
    pub live_stats: bool,
    pub ignore_devices: Option<String>,
}

impl From<&CommandLineArguments> for StartOptions {
    fn from(args: &CommandLineArguments) -> Self {
        Self {
            dns_servers: args.dns_servers().map(String::from),
            routes: args.routes().map(String::from),
            ipv6: args.ipv6(),
            port: args.port(),
            journal: args.journal(),
            live_stats: args.live_stats(),
            ignore_devices: args.ignore_devices().map(String::from),
        }
    }
}

pub fn cmd_install(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    info!(target: TAG, "Installing gnirehtet client...");
    exec_adb(serial, vec!["install".into(), "-r".into(), get_apk_path()?])
}

pub fn cmd_uninstall(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    info!(target: TAG, "Uninstalling gnirehtet client...");
    exec_adb(serial, vec!["uninstall", "com.genymobile.gnirehtet"])
}

pub fn cmd_reinstall(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    cmd_uninstall(serial)?;
    cmd_install(serial)?;
    Ok(())
}

pub fn cmd_start(
    serial: Option<&str>,
    options: &StartOptions,
) -> Result<(), CommandExecutionError> {
    if must_install_client(serial)? {
        cmd_install(serial)?;
        // wait a bit after the app is installed so that intent actions are correctly
        // registered
        thread::sleep(Duration::from_millis(500));
    }

    info!(target: TAG, "Starting client...");
    cmd_tunnel(serial, options.port)?;

    let routes = select_routes(options);
    let dns_servers = select_dns_servers(options, routes.as_deref());

    let mut adb_args = vec![
        "shell",
        "am",
        "start",
        "-a",
        "com.genymobile.gnirehtet.START",
        "-n",
        "com.genymobile.gnirehtet/.GnirehtetActivity",
    ];
    if let Some(ref dns_servers) = dns_servers {
        adb_args.append(&mut vec!["--esa", "dnsServers", dns_servers]);
    }
    if let Some(ref routes) = routes {
        adb_args.append(&mut vec!["--esa", "routes", routes]);
    }
    exec_adb(serial, adb_args)
}

/// Return the routes to send to the client, or `None` to use its default route (IPv4 only).
fn select_routes(options: &StartOptions) -> Option<String> {
    if options.ipv6 {
        match ipv6::add_default_route(options.routes.as_deref(), ipv6::check_connectivity) {
            Ok(routes) => return Some(routes),
            Err(err) => error!(
                target: TAG,
                "This computer has no IPv6 connectivity ({}): ignoring -6, the IPv6 traffic (::/0) of \
                 the device is not redirected",
                err
            ),
        }
    }
    options.routes.clone()
}

/// Return the DNS servers to send to the client, or `None` to use its default one.
fn select_dns_servers(options: &StartOptions, routes: Option<&str>) -> Option<String> {
    let dns_servers = match options.dns_servers {
        Some(ref dns_servers) => dns_servers,
        None => return detect_dns_servers(routes),
    };
    let (usable, unreachable) = ipv6::split_dns_servers(dns_servers, routes);
    if unreachable.is_empty() {
        return Some(dns_servers.clone());
    }
    warn!(
        target: TAG,
        "Ignoring DNS servers {}: there is no IPv6 route to them (see -6 and -r)",
        unreachable.join(",")
    );
    if usable.is_empty() {
        detect_dns_servers(routes)
    } else {
        Some(usable.join(","))
    }
}

pub fn cmd_stop(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    info!(target: TAG, "Stopping client...");
    exec_adb(
        serial,
        vec![
            "shell",
            "am",
            "start",
            "-a",
            "com.genymobile.gnirehtet.STOP",
            "-n",
            "com.genymobile.gnirehtet/.GnirehtetActivity",
        ],
    )
}

pub fn cmd_tunnel(serial: Option<&str>, port: u16) -> Result<(), CommandExecutionError> {
    exec_adb(
        serial,
        vec![
            "reverse",
            "localabstract:gnirehtet",
            format!("tcp:{}", port).as_str(),
        ],
    )
}

/// Detect the DNS servers of this computer, in the format expected by the client.
///
/// The IPv6 ones are only used if the client has a route to them. Otherwise, this is not a problem:
/// the IPv4 servers resolve IPv6 addresses too.
fn detect_dns_servers(routes: Option<&str>) -> Option<String> {
    let servers = system_dns::servers(|address| ipv6::is_routed(routes, address));
    if servers.is_empty() {
        info!(
            target: TAG,
            "Cannot detect the DNS servers of this computer, using 8.8.8.8 (use -d to set them)"
        );
        return None;
    }
    let servers = join_addresses(&servers);
    info!(
        target: TAG,
        "Using the DNS servers of this computer: {} (use -d to override)", servers
    );
    Some(servers)
}

fn join_addresses(addresses: &[IpAddr]) -> String {
    addresses
        .iter()
        .map(IpAddr::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Indicate whether the user requested to redirect IPv6 (this computer may not support it).
pub fn is_ipv6_requested(options: &StartOptions) -> bool {
    // the routes are already checked by the parser of the command line
    options.ipv6
        || options
            .routes
            .as_ref()
            .is_some_and(|routes| routes.contains(':'))
}

/// Report that the client did not start the VPN: it only writes the reason to the logs of the device.
///
/// It blocks, so it must only be called from a background thread. For this reason, the command
/// `start` does not call it.
pub fn check_vpn(serial: Option<&str>) {
    thread::sleep(VPN_CHECK_DELAY);
    // if the device has been disconnected in the meantime, then this is not a problem of the client
    if let Ok(ip_addr) = adb_output(serial, vec!["shell", "ip", "addr"]) {
        if status::parse_vpn(&ip_addr).is_none() {
            warn!(
                target: TAG,
                "The VPN is not active on the device{}: accept the connection request if it is \
                 displayed, otherwise see 'gnirehtet status' and 'adb logcat -s GnirehtetActivity \
                 GnirehtetService'",
                serial.map(|serial| format!(" {}", serial)).unwrap_or_default()
            );
            journal::record(Event::Error(ErrorCategory::VpnInactive));
        }
    }
}

fn must_install_client(serial: Option<&str>) -> Result<bool, CommandExecutionError> {
    info!(target: TAG, "Checking gnirehtet client...");
    let dumpsys = adb_output(
        serial,
        vec!["shell", "dumpsys", "package", "com.genymobile.gnirehtet"],
    )?;
    // read the versionCode of the installed package
    Ok(status::parse_version_code(&dumpsys) != Some(REQUIRED_APK_VERSION_CODE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_args;

    #[test]
    fn ipv6_requested() {
        let is_requested = |args: Vec<&str>| {
            let parameters = cli_args::PARAM_ROUTES | cli_args::PARAM_IPV6;
            let args = CommandLineArguments::parse(parameters, args).unwrap();
            is_ipv6_requested(&(&args).into())
        };
        assert!(!is_requested(vec![]));
        assert!(!is_requested(vec!["-r", "0.0.0.0/0"]));
        assert!(is_requested(vec!["-6"]));
        assert!(is_requested(vec!["-r", "0.0.0.0/0,fd00::/64"]));
    }
}
