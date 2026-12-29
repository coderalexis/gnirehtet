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

//! Execute the commands of `gnirehtet`.

use crate::platform;
use crate::status::Status;
use std::env;
use std::ffi::OsStr;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Far more than necessary, even if a device or a DNS server does not answer.
const TIMEOUT: Duration = Duration::from_secs(30);
/// The application may have to be installed first.
const START_TIMEOUT: Duration = Duration::from_secs(120);
const WAIT_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Debug)]
pub struct Cli {
    directory: PathBuf,
    program: PathBuf,
}

impl Cli {
    /// Use the command line which is in the same directory as this program.
    pub fn find() -> io::Result<Self> {
        let current = env::current_exe()?;
        Self::in_directory(current.parent().unwrap_or(Path::new(".")))
    }

    pub fn in_directory(directory: &Path) -> io::Result<Self> {
        let program = directory.join(format!("gnirehtet{}", platform::EXECUTABLE_SUFFIX));
        if program.is_file() {
            Ok(Self {
                directory: directory.to_path_buf(),
                program,
            })
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is missing", program.display()),
            ))
        }
    }

    pub fn command<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&self, args: I) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            // the application (gnirehtet.apk) is searched in the current directory
            .current_dir(&self.directory)
            .stdin(Stdio::null());
        platform::hide_console(&mut command);
        command
    }

    pub fn status(&self) -> Result<Status, String> {
        // the logs are printed on the standard error
        let mut command = self.command(["status", "--json"]);
        command.stderr(Stdio::null());
        let output = execute(command, TIMEOUT)
            .map_err(|err| format!("could not execute gnirehtet status: {}", err))?;
        Status::parse(&output.stdout)
    }

    /// Start the client on a device, once the relay server is started.
    pub fn start(&self, serial: &str) -> io::Result<()> {
        self.execute_on_device("start", serial, START_TIMEOUT)
    }

    /// Stop the client on a device.
    pub fn stop(&self, serial: &str) -> io::Result<()> {
        self.execute_on_device("stop", serial, TIMEOUT)
    }

    fn execute_on_device(&self, name: &str, serial: &str, timeout: Duration) -> io::Result<()> {
        let mut command = self.command([name, "-s", serial]);
        command.stderr(Stdio::null());
        let output = execute(command, timeout)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "gnirehtet {} failed ({})",
                name, output.status
            )))
        }
    }

    /// Return the summary printed by `gnirehtet journal`.
    pub fn journal(&self) -> io::Result<String> {
        let mut command = self.command(["journal"]);
        command.stderr(Stdio::null());
        let output = execute(command, TIMEOUT)?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(io::Error::other(format!(
                "gnirehtet journal failed ({})",
                output.status
            )))
        }
    }
}

struct Output {
    status: ExitStatus,
    stdout: String,
}

/// Execute a command, and kill it if it takes too long.
fn execute(mut command: Command, timeout: Duration) -> io::Result<Output> {
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let mut pipe = child.stdout.take().expect("the output is redirected");
    let stdout = Arc::new(Mutex::new(Vec::new()));
    let reader = {
        let stdout = stdout.clone();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count @ 1..) = pipe.read(&mut buffer) {
                stdout.lock().unwrap().extend(&buffer[..count]);
            }
        })
    };
    let Some(status) = wait_timeout(&mut child, timeout)? else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "it does not answer",
        ));
    };
    // If the command started the adb server, then it may keep the pipe open forever: do not wait for
    // its end. Everything the command wrote is already available.
    let deadline = Instant::now() + Duration::from_millis(500);
    while !reader.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let stdout = String::from_utf8_lossy(&stdout.lock().unwrap()).into_owned();
    Ok(Output { status, stdout })
}

/// Return `None` if the process is still running after the timeout.
pub fn wait_timeout(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(WAIT_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_program() {
        let err = Cli::in_directory(Path::new("this-directory-does-not-exist")).unwrap_err();
        assert_eq!(io::ErrorKind::NotFound, err.kind());
        assert!(err.to_string().contains("gnirehtet"));
    }
}
