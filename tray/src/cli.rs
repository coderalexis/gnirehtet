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

use crate::journal::Summary;
use crate::log_events::LogLine;
use crate::machine::without_prefix;
use crate::platform;
use crate::settings::Options;
use crate::status::Status;
use crate::texts::{fill, t};
use std::env;
use std::ffi::OsStr;
use std::io::{self, PipeReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Far more than necessary, even if a device or a DNS server does not answer.
const TIMEOUT: Duration = Duration::from_secs(30);
/// `gnirehtet status` waits for adb 10 seconds twice, then for each DNS server: let it report this.
const STATUS_TIMEOUT: Duration = Duration::from_secs(60);
/// The application may have to be installed first.
const START_TIMEOUT: Duration = Duration::from_secs(120);
const WAIT_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Debug)]
pub struct Cli {
    directory: PathBuf,
    program: PathBuf,
    /// The ones of the current connection.
    pub options: Options,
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
                options: Options::default(),
            })
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                fill(t().missing_file, &[&program.display()]),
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
        command.args(self.options.status_args());
        command.stderr(Stdio::null());
        let output = execute(command, STATUS_TIMEOUT).map_err(|err| err.to_string())?;
        Status::parse(&output.stdout)
    }

    /// Ask `gnirehtet` whether the options are valid, or return its error.
    pub fn check_options(&self, options: &Options) -> Result<(), String> {
        let mut command = self.command(["autorun", "--check-options"]);
        command.args(options.start_args());
        self.execute_and_explain(command, "autorun", TIMEOUT)
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    /// Start the client on a device, once the relay server is started.
    pub fn start(&self, serial: &str) -> io::Result<()> {
        let mut command = self.command(["start", "-s", serial]);
        command.args(self.options.start_args());
        self.execute_and_explain(command, "start", START_TIMEOUT)?;
        Ok(())
    }

    /// Stop the client on a device.
    pub fn stop(&self, serial: &str) -> io::Result<()> {
        let command = self.command(["stop", "-s", serial]);
        self.execute_and_explain(command, "stop", TIMEOUT)?;
        Ok(())
    }

    /// Return the summary of the usage journal.
    pub fn journal(&self, days: Option<u32>) -> Result<Summary, String> {
        let mut command = self.command(["journal", "--json"]);
        if let Some(days) = days {
            command.args(["--days", &days.to_string()]);
        }
        let output = self
            .execute_and_explain(command, "journal", TIMEOUT)
            .map_err(|err| err.to_string())?;
        Summary::parse(&output)
    }

    /// Start `gnirehtet install-adb`, which displays its conditions, then waits for a confirmation. All
    /// what it prints is written to the pipe.
    pub fn install_adb(&self) -> io::Result<(Child, PipeReader)> {
        let (reader, writer) = io::pipe()?;
        let mut command = self.command(["install-adb"]);
        command
            .stdin(Stdio::piped())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        // the command owns the other end of the pipe, and it is dropped here
        Ok((command.spawn()?, reader))
    }

    /// Return the standard output. On failure, return the error printed by `gnirehtet`.
    fn execute_and_explain(
        &self,
        mut command: Command,
        name: &str,
        timeout: Duration,
    ) -> io::Result<String> {
        let (reader, writer) = io::pipe()?;
        command.stderr(writer);
        let (errors, _) = read_in_background(reader);
        let output = execute(command, timeout)?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        // the end of the output may not have been read yet
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let text = String::from_utf8_lossy(&errors.lock().unwrap()).into_owned();
            if let Some(error) = find_error(&text) {
                return Err(io::Error::other(error));
            }
            if Instant::now() >= deadline {
                let error = fill(t().command_failed, &[&name, &output.status]);
                return Err(io::Error::other(error));
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Find the last error in the logs of `gnirehtet`.
pub fn find_error(output: &str) -> Option<String> {
    output
        // a progress bar only contains carriage returns
        .split(['\n', '\r'])
        .filter_map(|line| LogLine::parse(line)?.error)
        .next_back()
        .map(|error| without_prefix(&error).to_string())
}

struct Output {
    status: ExitStatus,
    stdout: String,
}

/// Read everything a command writes to a pipe. The thread terminates as soon as the command (and the
/// adb server, if it is started) is terminated.
fn read_in_background<R: Read + Send + 'static>(
    mut pipe: R,
) -> (Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let content = Arc::new(Mutex::new(Vec::new()));
    let result = content.clone();
    let thread = thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = pipe.read(&mut buffer) {
            content.lock().unwrap().extend(&buffer[..count]);
        }
    });
    (result, thread)
}

/// Execute a command, and kill it if it takes too long.
fn execute(mut command: Command, timeout: Duration) -> io::Result<Output> {
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let pipe = child.stdout.take().expect("the output is redirected");
    let (stdout, reader) = read_in_background(pipe);
    let Some(status) = wait_timeout(&mut child, timeout)? else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(io::ErrorKind::TimedOut, t().timeout));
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
