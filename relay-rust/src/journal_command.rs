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

//! Usage journal: start and stop to write it, and command `journal`.

use crate::execution_error::CommandExecutionError;
use crate::journal_report::{self, Summary};
use crate::TAG;
use chrono::Utc;
use relaylib::journal::{self, ErrorCategory, Event, StopReason};
use std::io;
use std::process::exit;

/// Indicate whether the usage journal must be written, according to the option `--journal` and to the
/// environment.
pub fn is_journal_requested(option: bool) -> bool {
    option || journal_report::environment_directory().is_some()
}

pub fn start_journal(command: journal::Command, ipv6: Option<bool>) {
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

/// Write the end of the journal on Ctrl+C, for the commands which do not handle it otherwise.
pub fn stop_journal_on_ctrlc() {
    ctrlc::set_handler(|| {
        journal::stop(StopReason::Interrupted);
        exit(0);
    })
    .expect("Error setting Ctrl-C handler");
}

/// Write an error to the journal, without its details.
pub fn record_error(err: &CommandExecutionError, category: ErrorCategory) {
    journal::record(Event::Error(match err {
        CommandExecutionError::AdbNotFound(_) => ErrorCategory::AdbNotFound,
        _ => category,
    }));
}

pub fn cmd_journal(last_days: Option<u32>, json: bool) -> Result<(), CommandExecutionError> {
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
