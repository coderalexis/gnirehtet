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

extern crate chrono;
extern crate ctrlc;
#[macro_use]
extern crate log;
extern crate relaylib;

mod adb;
mod adb_monitor;
mod checks;
mod cli_args;
mod execution_error;
mod ignored_devices;
mod install_adb;
mod ipv6;
mod journal_report;
mod json;
mod logger;
mod process_timeout;
mod routes;
mod starting_devices;
mod status;
mod status_report;
mod system_dns;
#[cfg(test)]
mod test_utils;
mod zip;

use crate::adb_monitor::AdbMonitor;
use crate::checks::Check;
use crate::cli_args::CommandLineArguments;
use crate::execution_error::{Cmd, CommandExecutionError, ProcessIoError, ProcessStatusError};
use crate::journal_report::Summary;
use crate::starting_devices::StartingDevices;
use crate::status::Device;
use crate::status_report::{AdbReport, DeviceDetails, DeviceReport, DnsServer, Report};
use chrono::Utc;
use relaylib::journal::{self, ErrorCategory, Event, StopReason};
use relaylib::live_stats;
use std::env;
use std::io;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{self, exit};
use std::thread;
use std::time::{Duration, Instant};

const TAG: &str = "Main";
const REQUIRED_APK_VERSION_CODE: &str = "15";

// exit codes, documented in README.md
const EXIT_UNKNOWN_COMMAND: i32 = 1;
const EXIT_INVALID_ARGUMENTS: i32 = 2;
const EXIT_EXECUTION_ERROR: i32 = 3;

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

const COMMANDS: &[&dyn Command] = &[
    &InstallCommand,
    &UninstallCommand,
    &ReinstallCommand,
    &RunCommand,
    &AutorunCommand,
    &StartCommand,
    &AutostartCommand,
    &StopCommand,
    &RestartCommand,
    &TunnelCommand,
    &RelayCommand,
    &StatusCommand,
    &JournalCommand,
    &InstallAdbCommand,
];

trait Command {
    fn command(&self) -> &'static str;
    fn accepted_parameters(&self) -> u16;
    fn description(&self) -> &'static str;
    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError>;
}

struct InstallCommand;
struct UninstallCommand;
struct ReinstallCommand;
struct RunCommand;
struct AutorunCommand;
struct StartCommand;
struct AutostartCommand;
struct StopCommand;
struct RestartCommand;
struct TunnelCommand;
struct RelayCommand;
struct StatusCommand;
struct JournalCommand;
struct InstallAdbCommand;

impl Command for InstallCommand {
    fn command(&self) -> &'static str {
        "install"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
    }

    fn description(&self) -> &'static str {
        "Install the client on the Android device and exit.\n\
         If several devices are connected via adb, then serial must be\n\
         specified."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_install(args.serial())
    }
}

impl Command for UninstallCommand {
    fn command(&self) -> &'static str {
        "uninstall"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
    }

    fn description(&self) -> &'static str {
        "Uninstall the client from the Android device and exit.\n\
         If several devices are connected via adb, then serial must be\n\
         specified."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_uninstall(args.serial())
    }
}

impl Command for ReinstallCommand {
    fn command(&self) -> &'static str {
        "reinstall"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
    }

    fn description(&self) -> &'static str {
        "Uninstall then install."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_reinstall(args.serial())
    }
}

impl Command for RunCommand {
    fn command(&self) -> &'static str {
        "run"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
            | cli_args::PARAM_DNS_SERVERS
            | cli_args::PARAM_ROUTES
            | cli_args::PARAM_PORT
            | cli_args::PARAM_IPV6
            | cli_args::PARAM_JOURNAL
            | cli_args::PARAM_LIVE_STATS
    }

    fn description(&self) -> &'static str {
        "Enable reverse tethering for exactly one device:\n  \
         - install the client if necessary;\n  \
         - start the client;\n  \
         - start the relay server;\n  \
         - set up the tunnel again whenever the device is plugged back;\n  \
         - on Ctrl+C, stop both the relay server and the client.\n\
         If --journal is given, then record usage statistics in a file on\n\
         this computer (see the command journal).\n\
         If --live-stats is given, then also print the traffic counters every\n\
         second, as JSON, for another program."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_run(args.serial(), &args.into())
    }
}

impl Command for AutorunCommand {
    fn command(&self) -> &'static str {
        "autorun"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_DNS_SERVERS
            | cli_args::PARAM_ROUTES
            | cli_args::PARAM_PORT
            | cli_args::PARAM_IPV6
            | cli_args::PARAM_JOURNAL
            | cli_args::PARAM_LIVE_STATS
            | cli_args::PARAM_IGNORE_DEVICES
            | cli_args::PARAM_CHECK_OPTIONS
    }

    fn description(&self) -> &'static str {
        "Enable reverse tethering for all devices:\n  \
         - monitor devices and start clients (autostart);\n  \
         - start the relay server.\n\
         If --journal is given, then record usage statistics in a file on\n\
         this computer (see the command journal).\n\
         If --live-stats is given, then also print the traffic counters every\n\
         second, as JSON, for another program.\n\
         If --ignore-devices is given, then do not start the devices whose\n\
         serial is in this file (one per line). It is read again whenever a\n\
         device is detected.\n\
         If --check-options is given, then only check that the other options\n\
         are valid, and exit without starting anything."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        if args.check_options() {
            // they have already been parsed, otherwise an error would have been reported
            return Ok(());
        }
        cmd_autorun(&args.into())
    }
}

impl Command for StartCommand {
    fn command(&self) -> &'static str {
        "start"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
            | cli_args::PARAM_DNS_SERVERS
            | cli_args::PARAM_ROUTES
            | cli_args::PARAM_PORT
            | cli_args::PARAM_IPV6
    }

    fn description(&self) -> &'static str {
        "Start a client on the Android device and exit.\n\
         If several devices are connected via adb, then serial must be\n\
         specified.\n\
         If -d is given, then make the Android device use the specified\n\
         DNS server(s). Otherwise, use the DNS servers of this computer\n\
         (or 8.8.8.8, Google public DNS, if they cannot be detected).\n\
         If -r is given, then only reverse tether the specified routes.\n\
         Otherwise, use 0.0.0.0/0 (redirect the whole IPv4 traffic).\n\
         If -6 (or --ipv6) is given, then also redirect the whole IPv6\n\
         traffic (::/0). This computer must have IPv6 connectivity:\n\
         otherwise, an error is reported, and only IPv4 is redirected.\n\
         An IPv6 route given by -r also enables IPv6, but only for this\n\
         route.\n\
         If -p is given, then make the relay server listen on the specified\n\
         port. Otherwise, use port 31416.\n\
         If the client is already started, then do nothing, and ignore\n\
         the other parameters.\n\
         10.0.2.2 (and fd00::1 if IPv6 is enabled) is mapped to the host\n\
         'localhost'."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_start(args.serial(), &args.into())
    }
}

impl Command for AutostartCommand {
    fn command(&self) -> &'static str {
        "autostart"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_DNS_SERVERS
            | cli_args::PARAM_ROUTES
            | cli_args::PARAM_PORT
            | cli_args::PARAM_IPV6
            | cli_args::PARAM_IGNORE_DEVICES
    }

    fn description(&self) -> &'static str {
        "Listen for device connexions and start a client on every detected\n\
         device.\n\
         Accept the same parameters as the start command (excluding the\n\
         serial, which will be taken from the detected device).\n\
         If --ignore-devices is given, then do not start the devices whose\n\
         serial is in this file (one per line). It is read again whenever a\n\
         device is detected."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_autostart(&args.into())
    }
}

impl Command for StopCommand {
    fn command(&self) -> &'static str {
        "stop"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
    }

    fn description(&self) -> &'static str {
        "Stop the client on the Android device and exit.\n\
         If several devices are connected via adb, then serial must be\n\
         specified."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_stop(args.serial())
    }
}

impl Command for RestartCommand {
    fn command(&self) -> &'static str {
        "restart"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
            | cli_args::PARAM_DNS_SERVERS
            | cli_args::PARAM_ROUTES
            | cli_args::PARAM_PORT
            | cli_args::PARAM_IPV6
    }

    fn description(&self) -> &'static str {
        "Stop then start."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_stop(args.serial())?;
        cmd_start(args.serial(), &args.into())?;
        Ok(())
    }
}

impl Command for TunnelCommand {
    fn command(&self) -> &'static str {
        "tunnel"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL | cli_args::PARAM_PORT
    }

    fn description(&self) -> &'static str {
        "Set up the 'adb reverse' tunnel.\n\
         If a device is unplugged then plugged back while gnirehtet is\n\
         active, resetting the tunnel is sufficient to get the\n\
         connection back."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_tunnel(args.serial(), args.port())
    }
}

impl Command for RelayCommand {
    fn command(&self) -> &'static str {
        "relay"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_PORT | cli_args::PARAM_JOURNAL | cli_args::PARAM_LIVE_STATS
    }

    fn description(&self) -> &'static str {
        "Start the relay server in the current terminal.\n\
         If --journal is given, then record usage statistics in a file on\n\
         this computer (see the command journal).\n\
         If --live-stats is given, then also print the traffic counters every\n\
         second, as JSON, for another program."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        // if the port is not available, then the relay server will report it
        if is_journal_requested(args.journal()) && check_port_available(args.port()).is_ok() {
            start_journal(journal::Command::Relay, None);
            stop_journal_on_ctrlc();
        }
        start_live_stats(args.live_stats())?;
        cmd_relay(args.port())
    }
}

impl Command for StatusCommand {
    fn command(&self) -> &'static str {
        "status"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_SERIAL
            | cli_args::PARAM_DNS_SERVERS
            | cli_args::PARAM_PORT
            | cli_args::PARAM_JSON
    }

    fn description(&self) -> &'static str {
        "Check every link of the chain (device, client, tunnel, relay\n\
         server, VPN, DNS servers) and report what is wrong, then exit.\n\
         If --json is given, then print a report intended to be parsed. It\n\
         contains all the devices, unless the serial is specified."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        if args.json() {
            cmd_status_json(args.serial(), args.dns_servers(), args.port());
        } else {
            cmd_status(args.serial(), args.dns_servers(), args.port());
        }
        Ok(())
    }
}

impl Command for JournalCommand {
    fn command(&self) -> &'static str {
        "journal"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_JSON | cli_args::PARAM_DAYS
    }

    fn description(&self) -> &'static str {
        "Print a summary of the usage statistics recorded by run, autorun or\n\
         relay with --journal, then exit.\n\
         They are never recorded by default, and never sent anywhere. They do\n\
         not contain any address, name or serial.\n\
         If --days is given, then only consider the last N days (UTC),\n\
         including today.\n\
         If --json is given, then print a report intended to be parsed."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        cmd_journal(args.days(), args.json())
    }
}

impl Command for InstallAdbCommand {
    fn command(&self) -> &'static str {
        "install-adb"
    }

    fn accepted_parameters(&self) -> u16 {
        cli_args::PARAM_YES
    }

    fn description(&self) -> &'static str {
        "Download adb from the official website (dl.google.com), and install\n\
         it next to gnirehtet.\n\
         This is never done automatically: the command describes what it\n\
         will do and asks for a confirmation, unless -y (or --yes) is given."
    }

    fn execute(&self, args: &CommandLineArguments) -> Result<(), CommandExecutionError> {
        install_adb::install(args.yes()).map_err(CommandExecutionError::Other)
    }
}

/// Parameters of the commands which start a client.
#[derive(Clone)]
struct StartOptions {
    dns_servers: Option<String>,
    routes: Option<String>,
    ipv6: bool,
    port: u16,
    journal: bool,
    live_stats: bool,
    ignore_devices: Option<String>,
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

fn cmd_install(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    info!(target: TAG, "Installing gnirehtet client...");
    exec_adb(serial, vec!["install".into(), "-r".into(), get_apk_path()?])
}

fn cmd_uninstall(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    info!(target: TAG, "Uninstalling gnirehtet client...");
    exec_adb(serial, vec!["uninstall", "com.genymobile.gnirehtet"])
}

fn cmd_reinstall(serial: Option<&str>) -> Result<(), CommandExecutionError> {
    cmd_uninstall(serial)?;
    cmd_install(serial)?;
    Ok(())
}

fn cmd_run(serial: Option<&str>, options: &StartOptions) -> Result<(), CommandExecutionError> {
    check_port_available(options.port)?;

    // another device may be connected later: always use the same one until the end
    let serial = match serial {
        Some(serial) => Some(serial.to_string()),
        None => get_default_serial()?,
    };
    let serial = serial.as_deref();

    if is_journal_requested(options.journal) {
        start_journal(journal::Command::Run, Some(is_ipv6_requested(options)));
    }

    start_live_stats(options.live_stats)?;

    // start in parallel so that the relay server is ready when the client connects
    async_start(serial, options);
    async_keep_tunnel(serial, options.port);

    let ctrlc_serial = serial.map(String::from);
    ctrlc::set_handler(move || {
        info!(target: TAG, "Interrupted");
        // stopping the client may take some time, or fail
        journal::stop(StopReason::Interrupted);

        let serial = ctrlc_serial.as_ref().map(String::as_ref);
        if let Err(err) = cmd_stop(serial) {
            error!(target: TAG, "Cannot stop client: {}", err);
        }

        exit(0);
    })
    .expect("Error setting Ctrl-C handler");

    cmd_relay(options.port)
}

fn cmd_autorun(options: &StartOptions) -> Result<(), CommandExecutionError> {
    check_port_available(options.port)?;

    if is_journal_requested(options.journal) {
        start_journal(journal::Command::Autorun, Some(is_ipv6_requested(options)));
        stop_journal_on_ctrlc();
    }
    start_live_stats(options.live_stats)?;

    {
        let options = options.clone();
        thread::spawn(move || {
            if let Err(err) = cmd_autostart(&options) {
                error!(target: TAG, "Cannot auto start clients: {}", err);
            }
        });
    }

    cmd_relay(options.port)
}

fn cmd_start(serial: Option<&str>, options: &StartOptions) -> Result<(), CommandExecutionError> {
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

fn cmd_autostart(options: &StartOptions) -> Result<(), CommandExecutionError> {
    let options = options.clone();
    let starting_devices = StartingDevices::default();
    let mut adb_monitor = AdbMonitor::new(Box::new(move |serial: &str| {
        if is_ignored(&options, serial) {
            info!(target: TAG, "Ignoring device {}", serial);
            return;
        }
        let serial = serial.to_string();
        let options = options.clone();
        let starting_devices = starting_devices.clone();
        thread::spawn(move || {
            let start = || {
                wait_until_booted(&serial)
                    .and_then(|_| {
                        // this may have been changed while the device was starting
                        if is_ignored(&options, &serial) {
                            return Ok(());
                        }
                        cmd_start(Some(&serial), &options)
                    })
                    .inspect_err(|err| {
                        error!(target: TAG, "Cannot start client on device {}: {}", serial, err);
                        record_error(err, ErrorCategory::StartClient);
                    })
                    .is_ok()
            };
            if starting_devices.run(&serial, start) && !is_ignored(&options, &serial) {
                check_vpn(Some(&serial));
            }
        });
    }));
    adb_monitor.monitor();
    Ok(())
}

/// Indicate whether the user does not want to start the client on this device automatically.
fn is_ignored(options: &StartOptions, serial: &str) -> bool {
    let Some(ref path) = options.ignore_devices else {
        return false;
    };
    ignored_devices::contains(Path::new(path), serial).unwrap_or_else(|err| {
        error!(target: TAG, "Cannot read the ignored devices from {}: {}", path, err);
        false
    })
}

/// Wait until the application can be started: a device is available via adb several seconds before
/// the end of its boot.
///
/// In addition, if it is protected (by a PIN code for example), then no application can be started
/// before the user unlocks it for the first time.
fn wait_until_booted(serial: &str) -> Result<(), CommandExecutionError> {
    const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
    const BOOT_INTERVAL: Duration = Duration::from_secs(1);
    const LOCKED_INTERVAL: Duration = Duration::from_secs(3);

    let deadline = Instant::now() + BOOT_TIMEOUT;
    let mut waiting = false;
    // if the device is disconnected, then this is an error: it will be detected again
    while adb_output(Some(serial), vec!["shell", "getprop", "sys.boot_completed"])?.trim() != "1" {
        if !waiting {
            info!(target: TAG, "Device {} is starting, waiting...", serial);
            waiting = true;
        }
        if Instant::now() > deadline {
            warn!(target: TAG, "Device {} is still starting, trying anyway", serial);
            return Ok(());
        }
        thread::sleep(BOOT_INTERVAL);
    }

    let mut waiting = false;
    // this command does not exist before Android 7, neither does this kind of protection
    while adb_output(
        Some(serial),
        vec!["shell", "am", "get-started-user-state", "0"],
    )
    .is_ok_and(|state| status::is_user_locked(&state))
    {
        if !waiting {
            info!(
                target: TAG,
                "Device {} has been restarted: unlock it to start the client", serial
            );
            waiting = true;
        }
        thread::sleep(LOCKED_INTERVAL);
    }
    Ok(())
}

/// Return the serial of the device used by adb by default, or `None` if there is no device yet.
///
/// If there are several ones, this is an error.
fn get_default_serial() -> Result<Option<String>, CommandExecutionError> {
    if let Ok(output) = adb_output(None, vec!["get-serialno"]) {
        let serial = output.trim();
        if !serial.is_empty() && serial != "unknown" {
            return Ok(Some(serial.to_string()));
        }
    }
    let output = adb_output(None, vec!["devices"]).unwrap_or_default();
    check_single_device(&status::parse_devices(&output))?;
    Ok(None)
}

fn check_single_device(devices: &[Device]) -> Result<(), CommandExecutionError> {
    if devices.len() > 1 {
        let serials: Vec<_> = devices
            .iter()
            .map(|device| device.serial.as_str())
            .collect();
        return Err(CommandExecutionError::Other(format!(
            "several devices are connected via adb, pass the serial of one of them: {}",
            serials.join(", ")
        )));
    }
    Ok(())
}

/// Fail before changing anything on the device if the relay server cannot be started.
fn check_port_available(port: u16) -> Result<(), CommandExecutionError> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|err| {
        let message = format!(
            "cannot listen on port {} (is another relay server already started?): {}",
            port, err
        );
        io::Error::new(err.kind(), message)
    })?;
    Ok(())
}

fn cmd_stop(serial: Option<&str>) -> Result<(), CommandExecutionError> {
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

fn cmd_tunnel(serial: Option<&str>, port: u16) -> Result<(), CommandExecutionError> {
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

/// Set up the "adb reverse" tunnel again whenever the device is detected.
///
/// The tunnel is lost when the device is unplugged. The client keeps trying to connect to the
/// relay server, so restoring the tunnel is sufficient to get the connection back.
///
/// If `serial` is `None`, then the device is selected by adb, which fails if there are several ones:
/// the tunnel of another device must never be changed.
fn async_keep_tunnel(serial: Option<&str>, port: u16) {
    let expected_serial = serial.map(String::from);
    thread::spawn(move || {
        let mut adb_monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            if expected_serial
                .as_ref()
                .is_some_and(|expected| expected != serial)
            {
                // not the device we are reverse tethering
                return;
            }
            debug!(target: TAG, "Device {} detected, setting up the tunnel", serial);
            if let Err(err) = cmd_tunnel(expected_serial.as_deref(), port) {
                warn!(target: TAG, "Cannot set up the tunnel: {}", err);
                record_error(&err, ErrorCategory::Tunnel);
            }
        }));
        adb_monitor.monitor();
    });
}

fn print_check(check: &Check) {
    if check.ok {
        println!("[ OK ] {}", check.message);
    } else {
        println!("[FAIL] {}", check.message);
        if !check.hint.is_empty() {
            println!("       -> {}", check.hint);
        }
    }
}

fn cmd_status(serial: Option<&str>, dns_servers: Option<&str>, port: u16) {
    let mut timed_out = false;
    // Return `None` if adb does not answer: nothing is known, so the check must not be printed. This
    // problem is only printed once.
    let mut query = |serial: Option<&str>, args: &[&str]| match query_adb(serial, args) {
        Err(err) if err.is_timeout() => {
            if !timed_out {
                print_check(&checks::adb_timeout());
            }
            timed_out = true;
            None
        }
        result => Some(result.unwrap_or_default()),
    };

    let mut device_connected = false;
    if let Some(state) = query(serial, &["get-state"]) {
        device_connected = state.trim() == "device";
        print_check(&checks::device(device_connected));
    }

    if device_connected {
        if let Some(dumpsys) = query(
            serial,
            &["shell", "dumpsys", "package", "com.genymobile.gnirehtet"],
        ) {
            let version_code = status::parse_version_code(&dumpsys);
            print_check(&checks::client(version_code, REQUIRED_APK_VERSION_CODE));
        }

        if let Some(reverse_list) = query(serial, &["reverse", "--list"]) {
            let tunnel_port = status::parse_reverse_port(&reverse_list);
            print_check(&checks::tunnel(tunnel_port, port));
        }
    }

    print_check(&checks::relay(status::is_listening(port), port));

    if device_connected {
        if let Some(ip_addr) = query(serial, &["shell", "ip", "addr"]) {
            let vpn = status::parse_vpn(&ip_addr);
            let ipv6 = vpn.as_ref().is_some_and(|vpn| vpn.ipv6);
            print_check(&checks::vpn(vpn.is_some(), ipv6));
        }
    }

    let (servers, _) = get_dns_servers(dns_servers);
    for server in servers {
        let answers = status::dns_server_answers(server).unwrap_or(false);
        print_check(&checks::dns(server, answers));
    }

    // IPv6 is optional, so its absence is not a failure
    match ipv6::check_connectivity() {
        Ok(()) => println!("[INFO] This computer has IPv6 connectivity (see -6)"),
        Err(err) => println!(
            "[INFO] This computer has no IPv6 connectivity, so -6 cannot be used ({})",
            err
        ),
    }

    // Nothing more is printed for a single device which is available
    if let Err(err) = adb::find() {
        println!("[INFO] {}", err);
    } else if let Some(output) = query(None, &["devices"]) {
        print!(
            "{}",
            describe_devices(&status::parse_devices(&output), serial)
        );
    }
}

/// Describe the devices which are not usable, and indicate if there are several ones.
fn describe_devices(devices: &[Device], serial: Option<&str>) -> String {
    let mut text = String::new();
    for device in devices {
        if serial.is_some_and(|serial| serial != device.serial) {
            continue;
        }
        if device.state == status::DEVICE_READY {
            continue;
        }
        text.push_str(&format!(
            "[INFO] The state of the device {} is '{}'",
            device.serial, device.state
        ));
        let hint = checks::device_state_hint(&device.state);
        if !hint.is_empty() {
            text.push_str(&format!(" ({})", hint));
        }
        text.push('\n');
    }
    if serial.is_none() && devices.len() > 1 {
        text.push_str(&format!(
            "[INFO] {} devices are connected via adb: pass a serial, or use --json to check all of \
             them\n",
            devices.len()
        ));
    }
    text
}

/// Return the DNS servers to check and the identifier of their source, used by `status --json`.
fn get_dns_servers(dns_servers: Option<&str>) -> (Vec<IpAddr>, &'static str) {
    if let Some(dns_servers) = dns_servers {
        // already checked by the parser of the command line
        let servers = system_dns::parse_list(dns_servers).unwrap_or_default();
        return (servers, "option");
    }
    // the IPv6 servers are usable by the device only if they are reachable from this computer
    let detected = system_dns::servers(|_| ipv6::check_connectivity().is_ok());
    if detected.is_empty() {
        (vec![Ipv4Addr::new(8, 8, 8, 8).into()], "default")
    } else {
        (detected, "detected")
    }
}

fn cmd_status_json(serial: Option<&str>, dns_servers: Option<&str>, port: u16) {
    logger::use_only_stderr();
    let (adb, devices) = report_adb(serial);
    let (dns_servers, dns_source) = get_dns_servers(dns_servers);
    let report = Report {
        required_version_code: REQUIRED_APK_VERSION_CODE
            .parse()
            .expect("invalid version code"),
        adb,
        relay_port: port,
        relay_listening: status::is_listening(port),
        dns_source,
        dns_servers: dns_servers
            .into_iter()
            .map(|server| DnsServer {
                address: server,
                answers: status::dns_server_answers(server).unwrap_or(false),
            })
            .collect(),
        ipv6_connectivity: ipv6::check_connectivity().map_err(|err| err.to_string()),
        devices,
    };
    println!("{}", report.to_json());
}

/// Check adb and the devices (only one if `serial` is defined).
fn report_adb(serial: Option<&str>) -> (AdbReport, Vec<DeviceReport>) {
    let mut report = AdbReport::default();
    match adb::find() {
        Ok(adb) => {
            report.location = Some((adb.path.display().to_string(), adb.source.id()));
        }
        Err(err) => report.error = Some(checks::adb_error(&err.into())),
    }
    let mut devices = Vec::new();
    if report.location.is_some() {
        // at the same time, so that the delays are not added if adb does not answer
        let (version, list) = thread::scope(|scope| {
            let version = scope.spawn(|| query_adb(None, &["version"]));
            let list = query_adb(None, &["devices"]);
            (version.join().expect("cannot execute adb"), list)
        });
        match version {
            Ok(output) => report.version = status::parse_adb_version(&output),
            Err(err) if err.is_timeout() => report.error = Some(checks::adb_error(&err)),
            // the other command fails too if adb is not usable
            Err(_) => {}
        }
        match list {
            Ok(output) => devices = status::parse_devices(&output),
            Err(err) => report.error = Some(checks::adb_error(&err)),
        }
    }
    if let Some(serial) = serial {
        devices.retain(|device| device.serial == serial);
        if devices.is_empty() {
            devices.push(Device {
                serial: serial.to_string(),
                state: "not_found".to_string(),
            });
        }
    }
    let devices = thread::scope(|scope| {
        let threads: Vec<_> = devices
            .into_iter()
            .map(|device| scope.spawn(|| report_device(device)))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("cannot check the device"))
            .collect()
    });
    (report, devices)
}

fn report_device(device: Device) -> DeviceReport {
    const COMMANDS: [&[&str]; 5] = [
        &["shell", "dumpsys", "package", "com.genymobile.gnirehtet"],
        &["reverse", "--list"],
        &["shell", "ip", "addr"],
        &["shell", "dumpsys", "connectivity"],
        &[
            "shell",
            "getprop ro.product.manufacturer; getprop ro.product.model",
        ],
    ];
    let details = (device.state == status::DEVICE_READY).then(|| {
        let serial = Some(device.serial.as_str());
        // at the same time, so that the delays are not added if the device does not answer
        let results = thread::scope(|scope| {
            COMMANDS
                .map(|args| scope.spawn(move || query_adb(serial, args)))
                .map(|thread| thread.join().expect("cannot execute adb"))
        });
        let timed_out = results
            .iter()
            .any(|result| matches!(result, Err(err) if err.is_timeout()));
        let [package, reverse, ip_addr, connectivity, properties] = results.map(Result::ok);
        DeviceDetails::parse(
            package.as_deref(),
            reverse.as_deref(),
            ip_addr.as_deref(),
            connectivity.as_deref(),
            properties.as_deref(),
            timed_out,
        )
    });
    DeviceReport {
        serial: device.serial,
        state: device.state,
        details,
    }
}

fn cmd_relay(port: u16) -> Result<(), CommandExecutionError> {
    /// Write the end of the journal, even in case of panic: the relay server only stops on error.
    struct JournalGuard;

    impl Drop for JournalGuard {
        fn drop(&mut self) {
            journal::record(Event::Error(ErrorCategory::Relay));
            journal::stop(StopReason::Error);
        }
    }

    let _guard = JournalGuard;
    info!(target: TAG, "Starting relay server on port {}...", port);
    relaylib::relay(port)?;
    Ok(())
}

/// Indicate whether the usage journal must be written, according to the option `--journal` and to the
/// environment.
fn is_journal_requested(option: bool) -> bool {
    option || journal_report::environment_directory().is_some()
}

fn start_journal(command: journal::Command, ipv6: Option<bool>) {
    match journal_report::directory() {
        Some(directory) => {
            info!(
                target: TAG,
                "Recording the usage journal in {}", directory.display()
            );
            journal::start(directory, command, ipv6);
        }
        None => warn!(
            target: TAG,
            "Cannot record the usage journal: its directory is unknown, set GNIREHTET_JOURNAL"
        ),
    }
}

/// Print the counters for another program, if it is requested.
fn start_live_stats(requested: bool) -> io::Result<()> {
    if requested {
        live_stats::start()?;
    }
    Ok(())
}

/// Write the end of the journal on Ctrl+C, for the commands which do not handle it otherwise.
fn stop_journal_on_ctrlc() {
    ctrlc::set_handler(|| {
        journal::stop(StopReason::Interrupted);
        exit(0);
    })
    .expect("Error setting Ctrl-C handler");
}

/// Indicate whether the user requested to redirect IPv6 (this computer may not support it).
fn is_ipv6_requested(options: &StartOptions) -> bool {
    // the routes are already checked by the parser of the command line
    options.ipv6
        || options
            .routes
            .as_ref()
            .is_some_and(|routes| routes.contains(':'))
}

/// Write an error to the journal, without its details.
fn record_error(err: &CommandExecutionError, category: ErrorCategory) {
    journal::record(Event::Error(match err {
        CommandExecutionError::AdbNotFound(_) => ErrorCategory::AdbNotFound,
        _ => category,
    }));
}

fn cmd_journal(last_days: Option<u32>, json: bool) -> Result<(), CommandExecutionError> {
    let directory = journal_report::directory().ok_or_else(|| {
        CommandExecutionError::Other(
            "the directory of the journal is unknown, set GNIREHTET_JOURNAL".to_string(),
        )
    })?;
    let summary = Summary::read(&directory, last_days, Utc::now().date_naive()).map_err(|err| {
        let message = format!("cannot read {}: {}", directory.display(), err);
        io::Error::new(err.kind(), message)
    })?;
    if json {
        println!("{}", summary.to_json());
    } else if !summary.is_empty() {
        print!("{}", summary.to_text());
    } else {
        println!(
            "Nothing is recorded{} in {}",
            last_days
                .map(|days| format!(" for the last {} day(s)", days))
                .unwrap_or_default(),
            directory.display()
        );
        println!(
            "The usage journal is disabled by default: add --journal to 'gnirehtet run', 'autorun' or \
             'relay' to enable it"
        );
    }
    Ok(())
}

fn async_start(serial: Option<&str>, options: &StartOptions) {
    let start_serial = serial.map(String::from);
    let options = options.clone();
    thread::spawn(move || match cmd_start(start_serial.as_deref(), &options) {
        Ok(()) => check_vpn(start_serial.as_deref()),
        Err(err) => {
            error!(target: TAG, "Cannot start client: {}", err);
            record_error(&err, ErrorCategory::StartClient);
        }
    });
}

/// Report that the client did not start the VPN: it only writes the reason to the logs of the device.
///
/// It blocks, so it must only be called from a background thread. For this reason, the command
/// `start` does not call it.
fn check_vpn(serial: Option<&str>) {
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

fn create_adb_args<S: Into<String>>(serial: Option<&str>, args: Vec<S>) -> Vec<String> {
    let mut command = Vec::<String>::new();
    if let Some(serial) = serial {
        command.push("-s".into());
        command.push(serial.to_string());
    }
    for arg in args {
        command.push(arg.into());
    }
    command
}

fn exec_adb<S: Into<String>>(
    serial: Option<&str>,
    args: Vec<S>,
) -> Result<(), CommandExecutionError> {
    let adb_args = create_adb_args(serial, args);
    let adb = adb::find()?.path.display().to_string();
    debug!(target: TAG, "Execute: {:?} {:?}", adb, adb_args);
    match process::Command::new(&adb).args(&adb_args[..]).status() {
        Ok(exit_status) => {
            if exit_status.success() {
                Ok(())
            } else {
                let cmd = Cmd::new(adb, adb_args);
                Err(ProcessStatusError::new(cmd, exit_status).into())
            }
        }
        Err(err) => {
            let cmd = Cmd::new(adb, adb_args);
            Err(ProcessIoError::new(cmd, err).into())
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

/// Execute adb and return what it printed on its standard output.
fn adb_output<S: Into<String>>(
    serial: Option<&str>,
    args: Vec<S>,
) -> Result<String, CommandExecutionError> {
    adb_output_with(serial, args, |command| command.output())
}

/// Same as `adb_output()`, but give up if adb does not answer.
///
/// This is only for the command `status`, which must always print its report.
fn query_adb(serial: Option<&str>, args: &[&str]) -> Result<String, CommandExecutionError> {
    adb_output_with(serial, args.to_vec(), |command| {
        process_timeout::output(command, checks::ADB_TIMEOUT)
    })
}

fn adb_output_with<S, F>(
    serial: Option<&str>,
    args: Vec<S>,
    execute: F,
) -> Result<String, CommandExecutionError>
where
    S: Into<String>,
    F: FnOnce(&mut process::Command) -> io::Result<process::Output>,
{
    let args = create_adb_args(serial, args);
    let adb = adb::find()?.path.display().to_string();
    debug!(target: TAG, "Execute: {:?} {:?}", adb, args);
    match execute(process::Command::new(&adb).args(&args[..])) {
        Ok(output) => {
            if output.status.success() {
                Ok(String::from_utf8_lossy(&output.stdout[..]).into_owned())
            } else {
                let cmd = Cmd::new(adb, args);
                Err(ProcessStatusError::new(cmd, output.status).into())
            }
        }
        Err(err) => {
            let cmd = Cmd::new(adb, args);
            Err(ProcessIoError::new(cmd, err).into())
        }
    }
}

fn print_usage() {
    let mut msg = "Syntax: gnirehtet (".to_string();
    msg.push_str(COMMANDS[0].command());
    for command in &COMMANDS[1..] {
        msg.push('|');
        msg.push_str(command.command());
    }
    msg.push_str(") ...\n");
    for &command in COMMANDS {
        msg.push('\n');
        append_command_usage(&mut msg, command);
    }
    msg.push_str(
        "\nOptions accepted by every command:\n  \
         -v   print debug logs\n  \
         -vv  print debug and trace logs (very verbose)\n",
    );
    eprint!("{}", msg);
}

fn append_command_usage(msg: &mut String, command: &dyn Command) {
    msg.push_str("  gnirehtet ");
    msg.push_str(command.command());
    let accepted_parameters = command.accepted_parameters();
    if (accepted_parameters & cli_args::PARAM_SERIAL) != 0 {
        msg.push_str(" [[-s] SERIAL]");
    }
    if (accepted_parameters & cli_args::PARAM_DNS_SERVERS) != 0 {
        msg.push_str(" [-d DNS[,DNS2,...]]");
    }
    if (accepted_parameters & cli_args::PARAM_PORT) != 0 {
        msg.push_str(" [-p PORT]");
    }
    if (accepted_parameters & cli_args::PARAM_ROUTES) != 0 {
        msg.push_str(" [-r ROUTE[,ROUTE2,...]]");
    }
    if (accepted_parameters & cli_args::PARAM_IPV6) != 0 {
        msg.push_str(" [-6|--ipv6]");
    }
    if (accepted_parameters & cli_args::PARAM_JOURNAL) != 0 {
        msg.push_str(" [--journal]");
    }
    if (accepted_parameters & cli_args::PARAM_LIVE_STATS) != 0 {
        msg.push_str(" [--live-stats]");
    }
    if (accepted_parameters & cli_args::PARAM_IGNORE_DEVICES) != 0 {
        msg.push_str(" [--ignore-devices FILE]");
    }
    if (accepted_parameters & cli_args::PARAM_CHECK_OPTIONS) != 0 {
        msg.push_str(" [--check-options]");
    }
    if (accepted_parameters & cli_args::PARAM_DAYS) != 0 {
        msg.push_str(" [--days N]");
    }
    if (accepted_parameters & cli_args::PARAM_JSON) != 0 {
        msg.push_str(" [--json]");
    }
    if (accepted_parameters & cli_args::PARAM_YES) != 0 {
        msg.push_str(" [-y|--yes]");
    }
    msg.push('\n');
    for desc_line in command.description().split('\n') {
        msg.push_str("      ");
        msg.push_str(desc_line);
        msg.push('\n');
    }
}

fn print_command_usage(command: &dyn Command) {
    let mut msg = String::new();
    append_command_usage(&mut msg, command);
    eprint!("{}", msg);
}

fn main() {
    logger::init().unwrap();
    // the verbosity options are accepted anywhere, by every command
    let mut args = Vec::new();
    for arg in env::args() {
        match arg.as_str() {
            "-v" => logger::set_level(log::LevelFilter::Debug),
            "-vv" => logger::set_level(log::LevelFilter::Trace),
            _ => args.push(arg),
        }
    }
    let mut args = args.into_iter();
    // args.nth(1) will consume the two first arguments (the binary name and the command name)
    if let Some(command_name) = args.nth(1) {
        let command = COMMANDS
            .iter()
            .find(|&&command| command.command() == command_name);
        match command {
            Some(&command) => {
                // args now contains only the command parameters
                let arguments =
                    CommandLineArguments::parse(command.accepted_parameters(), args.collect());
                match arguments {
                    Ok(arguments) => {
                        if let Err(err) = command.execute(&arguments) {
                            error!(target: TAG, "Execution error: {}", err);
                            exit(EXIT_EXECUTION_ERROR);
                        }
                    }
                    Err(err) => {
                        error!(target: TAG, "{}", err);
                        print_command_usage(command);
                        exit(EXIT_INVALID_ARGUMENTS);
                    }
                }
            }
            None => {
                if command_name == "rt" {
                    error!(
                        target: TAG,
                        "The 'rt' command has been renamed to 'run'. Try 'gnirehtet run' instead."
                    );
                    print_command_usage(&RunCommand);
                } else {
                    error!(target: TAG, "Unknown command: {}", command_name);
                    print_usage();
                }
                exit(EXIT_UNKNOWN_COMMAND);
            }
        }
    } else {
        print_usage();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_description() {
        let devices = status::parse_devices(status::testdata!("adb/devices-mixed.txt"));
        let all = describe_devices(&devices, None);
        let expected =
            "[INFO] The state of the device R58M00000AB is 'unauthorized' (accept the USB \
                        debugging request on the device)\n";
        assert!(all.starts_with(expected));
        assert!(!all.contains("emulator-5554"));
        assert!(all.contains("4 devices are connected"));
        assert_eq!(expected, describe_devices(&devices, Some("R58M00000AB")));

        // the output must not change if everything is fine
        assert_eq!("", describe_devices(&devices, Some("emulator-5554")));
        assert_eq!("", describe_devices(&devices[1..2], None));
        assert_eq!("", describe_devices(&[], None));
    }

    #[test]
    fn single_device() {
        let devices = status::parse_devices(status::testdata!("adb/devices.txt"));
        let err = check_single_device(&devices).unwrap_err().to_string();
        assert!(err.ends_with("one of them: R58M00000AB, emulator-5554"));
        assert!(check_single_device(&devices[..1]).is_ok());
        assert!(check_single_device(&[]).is_ok());
    }

    #[test]
    fn journal_option_of_the_commands_which_start_the_relay() {
        let commands: Vec<_> = COMMANDS
            .iter()
            .filter(|command| {
                CommandLineArguments::parse(command.accepted_parameters(), vec!["--journal"])
                    .is_ok_and(|args| args.journal())
            })
            .map(|command| command.command())
            .collect();
        assert_eq!(["run", "autorun", "relay"], commands[..]);
    }

    #[test]
    fn options_for_another_program() {
        let accepting = |args: &[&str]| -> Vec<_> {
            COMMANDS
                .iter()
                .filter(|command| {
                    CommandLineArguments::parse(command.accepted_parameters(), args.to_vec())
                        .is_ok()
                })
                .map(|command| command.command())
                .collect()
        };
        assert_eq!(
            ["run", "autorun", "relay"],
            accepting(&["--live-stats"])[..]
        );
        assert_eq!(
            ["autorun", "autostart"],
            accepting(&["--ignore-devices", "file"])[..]
        );
        assert!(accepting(&["--ignore-devices"]).is_empty());
    }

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

    #[test]
    fn port_not_available() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let err = check_port_available(port).unwrap_err().to_string();
        assert!(err.contains(&format!("cannot listen on port {}", port)));
    }

    /// The relay server must be able to listen on the port just after it has been checked.
    #[test]
    fn port_available_after_check() {
        // The other tests, executed in parallel, may use a port which has just been released, so try
        // several ones: they would all fail if the check itself prevented to use the port.
        let mut errors = Vec::new();
        for _ in 0..10 {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            let result = check_port_available(port)
                .map_err(|err| err.to_string())
                .and_then(|_| {
                    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|err| err.to_string())
                });
            match result {
                Ok(_) => return,
                Err(err) => errors.push(err),
            }
        }
        panic!("{:?}", errors);
    }
}
