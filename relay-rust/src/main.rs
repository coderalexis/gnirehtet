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

// its macros are used by the other modules
#[macro_use]
mod output;

mod adb;
mod adb_commands;
mod adb_monitor;
mod checks;
mod cli_args;
mod client_commands;
mod commands;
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
use crate::commands::{print_command_usage, print_usage, RunCommand, COMMANDS};
use std::env;
use std::process::exit;

const TAG: &str = "Main";
const REQUIRED_APK_VERSION_CODE: &str = "15";

// exit codes, documented in README.md
const EXIT_UNKNOWN_COMMAND: i32 = 1;
const EXIT_INVALID_ARGUMENTS: i32 = 2;
const EXIT_EXECUTION_ERROR: i32 = 3;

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
