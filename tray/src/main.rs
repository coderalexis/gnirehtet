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

//! Icon in the notification area, which drives the command line `gnirehtet`.

// do not open any console
#![windows_subsystem = "windows"]

#[cfg(windows)]
mod windows_ui;

use std::env;
use std::process::ExitCode;
use traylib::cli::Cli;
use traylib::settings;
use traylib::supervisor::{self, Message};

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some(supervisor::ARGUMENT) {
        return supervise();
    }
    start_ui()
}

/// Executed by another instance of this program.
fn supervise() -> ExitCode {
    let result = Cli::find().and_then(|cli| {
        let directory = settings::directory()
            .ok_or_else(|| std::io::Error::other("the directory of the settings is unknown"))?;
        supervisor::run(&cli, &directory)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            Message::Error(err.to_string()).send();
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn start_ui() -> ExitCode {
    windows_ui::run()
}

#[cfg(not(windows))]
fn start_ui() -> ExitCode {
    eprintln!("This program only works on Windows yet: use gnirehtet autorun instead");
    ExitCode::FAILURE
}
