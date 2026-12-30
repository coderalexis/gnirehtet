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
use std::process::{Command, ExitStatus, Output};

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

/// Execute adb, which prints its output directly.
pub fn exec_adb<S: Into<String>>(
    serial: Option<&str>,
    args: Vec<S>,
) -> Result<(), CommandExecutionError> {
    execute_adb(serial, args, |command| command.status(), |status| *status)?;
    Ok(())
}

/// Execute adb and return what it printed on its standard output.
pub fn adb_output<S: Into<String>>(
    serial: Option<&str>,
    args: Vec<S>,
) -> Result<String, CommandExecutionError> {
    execute_adb(
        serial,
        args,
        |command| command.output(),
        |output| output.status,
    )
    .map(to_text)
}

/// Same as `adb_output()`, but give up if adb does not answer.
///
/// This is only for the command `status`, which must always print its report.
pub fn query_adb(serial: Option<&str>, args: &[&str]) -> Result<String, CommandExecutionError> {
    execute_adb(
        serial,
        args.to_vec(),
        |command| process_timeout::output(command, checks::ADB_TIMEOUT),
        |output| output.status,
    )
    .map(to_text)
}

fn to_text(output: Output) -> String {
    String::from_utf8_lossy(&output.stdout[..]).into_owned()
}

/// Execute adb by calling `execute`, and return its result if the exit status is a success.
fn execute_adb<S, T, F>(
    serial: Option<&str>,
    args: Vec<S>,
    execute: F,
    get_status: fn(&T) -> ExitStatus,
) -> Result<T, CommandExecutionError>
where
    S: Into<String>,
    F: FnOnce(&mut Command) -> io::Result<T>,
{
    let args = create_adb_args(serial, args);
    let adb = adb::find()?.path.display().to_string();
    debug!(target: TAG, "Execute: {:?} {:?}", adb, args);
    match execute(Command::new(&adb).args(&args[..])) {
        Ok(result) => {
            let status = get_status(&result);
            if status.success() {
                Ok(result)
            } else {
                let cmd = Cmd::new(adb, args);
                Err(ProcessStatusError::new(cmd, status).into())
            }
        }
        Err(err) => {
            let cmd = Cmd::new(adb, args);
            Err(ProcessIoError::new(cmd, err).into())
        }
    }
}
