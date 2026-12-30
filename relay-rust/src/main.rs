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
mod adb_commands;
mod adb_monitor;
mod checks;
mod cli_args;
mod client_commands;
mod execution_error;
mod ignored_devices;
mod install_adb;
mod ipv6;
mod journal_command;
mod journal_report;
mod json;
mod logger;
mod process_timeout;
mod relay_command;
mod routes;
mod run_commands;
mod starting_devices;
mod status;
mod status_command;
mod status_report;
mod system_dns;
#[cfg(test)]
mod test_utils;
mod zip;

use crate::cli_args::CommandLineArguments;
use crate::client_commands::{
    cmd_install, cmd_reinstall, cmd_start, cmd_stop, cmd_tunnel, cmd_uninstall,
};
use crate::execution_error::CommandExecutionError;
use crate::journal_command::{
    cmd_journal, is_journal_requested, start_journal, stop_journal_on_ctrlc,
};
use crate::relay_command::{check_port_available, cmd_relay, start_live_stats};
use crate::run_commands::{cmd_autorun, cmd_autostart, cmd_run};
use crate::status_command::{cmd_status, cmd_status_json};
use relaylib::journal;
use std::env;
use std::process::exit;

const TAG: &str = "Main";
const REQUIRED_APK_VERSION_CODE: &str = "15";

// exit codes, documented in README.md
const EXIT_UNKNOWN_COMMAND: i32 = 1;
const EXIT_INVALID_ARGUMENTS: i32 = 2;
const EXIT_EXECUTION_ERROR: i32 = 3;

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
}
