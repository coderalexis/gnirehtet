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

//! There is no user interface on these systems yet, but the supervisor works (and is tested).

use std::io;
use std::process::{Child, Command};

pub const EXECUTABLE_SUFFIX: &str = "";

pub fn hide_console(_command: &mut Command) {}

pub fn prepare_supervisor() {}

/// If this program is killed, then the child is not: it has no equivalent of the jobs of Windows
/// which works on all these systems.
pub fn spawn_supervised(command: &mut Command) -> io::Result<Child> {
    command.spawn()
}

/// Ask a program to stop, as Ctrl+C does.
pub fn interrupt(child: &Child) -> io::Result<()> {
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("could not interrupt the program"))
    }
}
