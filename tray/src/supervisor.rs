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

//! The process which executes `gnirehtet autorun`, and stops everything properly.
//!
//! The program starts another instance of itself with the argument `--supervise`. Closing its standard
//! input is the only way to stop it, so it does not matter whether the user interface requested it,
//! crashed or was killed: in all the cases, the supervisor
//!
//!  1. interrupts `gnirehtet autorun`, as Ctrl+C does, so that it writes the end of its journal;
//!  2. stops the client on the devices, because `autorun` (contrary to `run`) does not do it;
//!  3. checks that the VPN is not active anymore.
//!
//! If the supervisor itself is killed, then the system kills `gnirehtet autorun` (on Windows).

use crate::cli::{wait_timeout, Cli};
use crate::ignored_devices;
use crate::log_events::{ActivityDetector, LogLine};
use crate::platform;
use crate::settings::Settings;
use crate::traffic::Stats;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, PipeReader, Read, Write};
use std::path::Path;
use std::process::Child;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub const ARGUMENT: &str = "--supervise";
const LOCK_FILE_NAME: &str = "supervisor.lock";
/// How often the end of `gnirehtet autorun` is checked (a request to stop is received immediately).
const CHECK_INTERVAL: Duration = Duration::from_millis(500);
/// Only the end of the journal has to be written.
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_ATTEMPTS: u32 = 3;
/// The time necessary for the application to stop the VPN.
const STOP_DELAY: Duration = Duration::from_millis(500);

/// What the supervisor reports on its standard output, one per line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// The status may have changed.
    Activity,
    /// The traffic counters, every second.
    Stats(Stats),
    /// `gnirehtet` printed an error.
    Error(String),
    /// `gnirehtet` stopped, although it was not requested. The clients are about to be stopped.
    Failed,
    /// The VPN of these devices may still be active (it is empty if they are not known).
    NotStopped(String),
}

impl Message {
    pub fn parse(line: &str) -> Option<Self> {
        let line = line.trim_end();
        match line.split_once(' ').unwrap_or((line, "")) {
            ("activity", "") => Some(Message::Activity),
            ("failed", "") => Some(Message::Failed),
            ("stats", text) => {
                let mut numbers = text.split(' ').map_while(|number| number.parse().ok());
                Some(Message::Stats(Stats {
                    uptime_ms: numbers.next()?,
                    down_bytes: numbers.next()?,
                    up_bytes: numbers.next()?,
                }))
            }
            ("error", text) => Some(Message::Error(text.to_string())),
            ("not-stopped", text) => Some(Message::NotStopped(text.to_string())),
            _ => None,
        }
    }

    fn to_line(&self) -> String {
        match self {
            Message::Activity => "activity\n".to_string(),
            Message::Failed => "failed\n".to_string(),
            Message::Stats(stats) => format!(
                "stats {} {} {}\n",
                stats.uptime_ms, stats.down_bytes, stats.up_bytes
            ),
            Message::Error(text) => format!("error {}\n", text),
            Message::NotStopped(text) => format!("not-stopped {}\n", text),
        }
    }

    /// The program which reads the messages may have been killed: this is not an error.
    pub fn send(&self) {
        let mut stdout = io::stdout();
        let _ = stdout
            .write_all(self.to_line().as_bytes())
            .and_then(|_| stdout.flush());
    }
}

enum Event {
    StopRequested,
    Log(LogLine),
    Stats(Stats),
}

/// Execute `gnirehtet autorun` until the standard input is closed.
pub fn run(cli: &Cli, directory: &Path) -> io::Result<()> {
    platform::prepare_supervisor();
    let (sender, receiver) = mpsc::channel();
    watch_input(sender.clone());

    // A previous supervisor may still be stopping the clients: it must not stop the new ones. The lock
    // is released by the system at the end of the process.
    let _lock = lock(directory)?;

    let (reader, writer) = io::pipe()?;
    // the options are the same until the end, even if the user changes the settings
    let mut cli = cli.clone();
    cli.options = Settings::load(directory)?.unwrap_or_default().options;
    let mut command = cli.command(["autorun"]);
    if cli.options.journal {
        command.arg("--journal");
    } else {
        // it would also enable the journal
        command.env_remove("GNIREHTET_JOURNAL");
    }
    command.args(["--live-stats", "--ignore-devices"]);
    // the current directory of the command is different
    command.arg(std::path::absolute(ignored_devices::path(directory))?);
    command.args(cli.options.start_args());
    command.stdout(writer.try_clone()?).stderr(writer);
    let mut child = platform::spawn_supervised(&mut command)?;
    drop(command); // it owns the other end of the pipe
    watch_logs(reader, sender);

    let result = relay_events(&mut child, &receiver);
    // even on error, otherwise the VPN would remain active without any relay server
    terminate(&mut child);
    if let Err(devices) = stop_clients(&cli) {
        Message::NotStopped(devices).send();
    }
    result
}

/// Return when `gnirehtet autorun` is terminated, or must be.
fn relay_events(child: &mut Child, receiver: &Receiver<Event>) -> io::Result<()> {
    let mut detector = ActivityDetector::default();
    loop {
        let activity = match receiver.recv_timeout(CHECK_INTERVAL) {
            Ok(Event::StopRequested) => return Ok(()),
            Ok(Event::Log(line)) => {
                if let Some(error) = line.error {
                    Message::Error(error).send();
                }
                detector.on_event(&line.event, Instant::now())
            }
            Ok(Event::Stats(stats)) => {
                Message::Stats(stats).send();
                false
            }
            Err(RecvTimeoutError::Timeout) => {
                let result = child.try_wait();
                if !matches!(result, Ok(None)) {
                    Message::Failed.send();
                    return result.map(|_| ());
                }
                false
            }
            Err(RecvTimeoutError::Disconnected) => unreachable!("the input is always watched"),
        };
        if detector.on_tick(Instant::now()) || activity {
            Message::Activity.send();
        }
    }
}

fn lock(directory: &Path) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let file = File::create(directory.join(LOCK_FILE_NAME))?;
    file.lock()?;
    Ok(file)
}

fn watch_input(sender: Sender<Event>) {
    thread::spawn(move || {
        // nothing is expected, except its end
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = sender.send(Event::StopRequested);
        // the receiver must never be disconnected
        loop {
            thread::park();
        }
    });
}

fn watch_logs(reader: PipeReader, sender: Sender<Event>) {
    thread::spawn(move || {
        // the adb server may keep the pipe open, so its end is not used to detect anything
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        while let Ok(1..) = reader.by_ref().read_until(b'\n', &mut line) {
            let text = String::from_utf8_lossy(&line);
            let event = Stats::parse(&text)
                .map(Event::Stats)
                .or_else(|| LogLine::parse(&text).map(Event::Log));
            if event.is_some_and(|event| sender.send(event).is_err()) {
                return;
            }
            line.clear();
        }
    });
}

/// Interrupt the process if it is still running, or kill it if this is not possible.
fn terminate(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    if platform::interrupt(child).is_err()
        || !matches!(wait_timeout(child, INTERRUPT_TIMEOUT), Ok(Some(_)))
    {
        // the errors are ignored: stop_clients() checks the result
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Stop the clients once the relay server is terminated. On failure, return the names of the devices.
fn stop_clients(cli: &Cli) -> Result<(), String> {
    let mut remaining = String::new();
    for attempt in 0..STOP_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(STOP_DELAY);
        }
        let Ok(status) = cli.status() else {
            continue;
        };
        if status.relay_listening {
            // Another relay server uses the port. In particular, this is why "gnirehtet autorun" could
            // not start. Its clients must not be stopped.
            return Ok(());
        }
        let serials = if attempt == 0 {
            status.devices_to_stop()
        } else {
            status.devices_with_vpn()
        };
        if serials.is_empty() {
            return Ok(());
        }
        for serial in &serials {
            // the result is checked by the next attempt
            let _ = cli.stop(serial);
        }
        let labels: Vec<_> = status
            .devices
            .iter()
            .filter(|device| serials.contains(&device.serial.as_str()))
            .map(|device| status.label(device))
            .collect();
        remaining = labels.join(", ");
    }
    // the last attempt has not been checked yet
    thread::sleep(STOP_DELAY);
    match cli.status() {
        Ok(status) if status.relay_listening || status.devices_with_vpn().is_empty() => Ok(()),
        _ => Err(remaining),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_messages() {
        for message in [
            Message::Activity,
            Message::Failed,
            Message::Stats(Stats {
                uptime_ms: 1000,
                down_bytes: 5_000_000_000,
                up_bytes: 0,
            }),
            Message::Error("cannot listen on port 31416".to_string()),
            Message::NotStopped("the VPN may still be active".to_string()),
        ] {
            assert_eq!(Some(message.clone()), Message::parse(&message.to_line()));
        }
        assert_eq!(None, Message::parse(""));
        assert_eq!(None, Message::parse("something else"));
        assert_eq!(None, Message::parse("stats 1 2"));
    }
}
