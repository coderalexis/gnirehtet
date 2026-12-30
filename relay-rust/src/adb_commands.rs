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

//! Execute adb.

use crate::adb;
use crate::checks;
use crate::execution_error::{Cmd, CommandExecutionError, ProcessIoError, ProcessStatusError};
use crate::process_timeout;
use crate::TAG;
use std::io;
use std::process;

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

pub fn exec_adb<S: Into<String>>(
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

/// Execute adb and return what it printed on its standard output.
pub fn adb_output<S: Into<String>>(
    serial: Option<&str>,
    args: Vec<S>,
) -> Result<String, CommandExecutionError> {
    adb_output_with(serial, args, |command| command.output())
}

/// Same as `adb_output()`, but give up if adb does not answer.
///
/// This is only for the command `status`, which must always print its report.
pub fn query_adb(serial: Option<&str>, args: &[&str]) -> Result<String, CommandExecutionError> {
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
