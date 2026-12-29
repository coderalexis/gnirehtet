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

//! Usage journal: a local file describing how the relay server is used, only written if the user asks
//! for it.
//!
//! The format is documented in `DEVELOP.md`.
//!
//! It must never contain any address, port, name or serial. This is why nothing in this module
//! accepts an arbitrary text: an event only contains numbers and constants.

use crate::relay::stats::Snapshot;
use chrono::{DateTime, SecondsFormat, Utc};
use log::*;
use std::env;
use std::fmt::{Display, Write as _};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const TAG: &str = "Journal";

/// Version of the format: it must be incremented if a key is removed, or if its meaning changes (but
/// not if a key or an event is added).
pub const SCHEMA: u64 = 1;

const COUNTERS_INTERVAL: Duration = Duration::from_secs(60);

static JOURNAL: Mutex<Option<Journal>> = Mutex::new(None);
// to avoid locking the mutex if there is no journal
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Command which starts the relay server.
#[derive(Clone, Copy)]
pub enum Command {
    Run,
    Autorun,
    Relay,
}

impl Command {
    fn id(self) -> &'static str {
        match self {
            Command::Run => "run",
            Command::Autorun => "autorun",
            Command::Relay => "relay",
        }
    }
}

#[derive(Clone, Copy)]
pub enum StopReason {
    Interrupted,
    Error,
}

impl StopReason {
    fn id(self) -> &'static str {
        match self {
            StopReason::Interrupted => "interrupted",
            StopReason::Error => "error",
        }
    }
}

#[derive(Clone, Copy)]
pub enum ErrorCategory {
    /// The adb executable is not found.
    AdbNotFound,
    /// The adb server does not list the devices (anymore).
    AdbServer,
    /// The tunnel cannot be set up.
    Tunnel,
    /// The client cannot be installed or started.
    StartClient,
    /// The VPN is not active on the device some time after the client has been started.
    VpnInactive,
    /// The connection to a client failed.
    ClientConnection,
    /// A client sent something which is not an IP packet.
    ClientData,
    /// The relay server cannot be started, or it stopped.
    Relay,
}

impl ErrorCategory {
    fn id(self) -> &'static str {
        match self {
            ErrorCategory::AdbNotFound => "adb_not_found",
            ErrorCategory::AdbServer => "adb_server",
            ErrorCategory::Tunnel => "tunnel",
            ErrorCategory::StartClient => "start_client",
            ErrorCategory::VpnInactive => "vpn_inactive",
            ErrorCategory::ClientConnection => "client_connection",
            ErrorCategory::ClientData => "client_data",
            ErrorCategory::Relay => "relay",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Event {
    ClientConnected {
        client: u32,
    },
    ClientDisconnected {
        client: u32,
        duration: Duration,
    },
    /// The devices are numbered in the order of their detection.
    DeviceConnected {
        device: usize,
    },
    DeviceDisconnected {
        device: usize,
    },
    Error(ErrorCategory),
}

/// A line of the journal.
struct Line(String);

impl Line {
    fn new(time: DateTime<Utc>, event: &'static str) -> Self {
        let time = time.to_rfc3339_opts(SecondsFormat::Secs, true);
        Self(format!("{{\"t\":\"{}\",\"e\":\"{}\"", time, event))
    }

    /// Add a number or a boolean.
    fn value<T: Display>(mut self, key: &'static str, value: T) -> Self {
        let _ = write!(self.0, ",\"{}\":{}", key, value);
        self
    }

    /// Add a constant, which does not contain any special character.
    fn constant(mut self, key: &'static str, value: &'static str) -> Self {
        let _ = write!(self.0, ",\"{}\":\"{}\"", key, value);
        self
    }

    fn finish(mut self) -> String {
        self.0.push_str("}\n");
        self.0
    }
}

struct Journal {
    directory: PathBuf,
    // the last file written
    path: Option<PathBuf>,
    started: Instant,
    next_counters: Instant,
    // when the counters have been written for the last time
    previous: Snapshot,
}

impl Journal {
    fn new(directory: PathBuf, now: Instant, snapshot: Snapshot) -> Self {
        Self {
            directory,
            path: None,
            started: now,
            next_counters: now + COUNTERS_INTERVAL,
            previous: snapshot,
        }
    }

    fn write_start(
        &mut self,
        time: DateTime<Utc>,
        command: Command,
        ipv6: Option<bool>,
    ) -> io::Result<()> {
        let mut line = Line::new(time, "start")
            .value("schema", SCHEMA)
            .constant("version", env!("CARGO_PKG_VERSION"))
            .constant("command", command.id());
        if let Some(ipv6) = ipv6 {
            line = line.value("ipv6", ipv6);
        }
        let line = line
            .constant("os", env::consts::OS)
            .constant("arch", env::consts::ARCH);
        self.write(time, line)
    }

    fn write_event(&mut self, time: DateTime<Utc>, event: Event) -> io::Result<()> {
        let line = match event {
            Event::ClientConnected { client } => {
                Line::new(time, "client_connected").value("client", client)
            }
            Event::ClientDisconnected { client, duration } => {
                Line::new(time, "client_disconnected")
                    .value("client", client)
                    .value("duration_s", duration.as_secs())
            }
            Event::DeviceConnected { device } => {
                Line::new(time, "device_connected").value("device", device)
            }
            Event::DeviceDisconnected { device } => {
                Line::new(time, "device_disconnected").value("device", device)
            }
            Event::Error(category) => Line::new(time, "error").constant("category", category.id()),
        };
        self.write(time, line)
    }

    /// Write the counters if a minute has elapsed.
    fn tick(&mut self, now: Instant, time: DateTime<Utc>) -> io::Result<()> {
        if now < self.next_counters {
            return Ok(());
        }
        self.next_counters += COUNTERS_INTERVAL;
        if self.next_counters <= now {
            // this computer has probably been suspended
            self.next_counters = now + COUNTERS_INTERVAL;
        }
        self.write_counters(time, Snapshot::take())
    }

    fn write_counters(&mut self, time: DateTime<Utc>, snapshot: Snapshot) -> io::Result<()> {
        let count = snapshot.since(&self.previous);
        if count == Snapshot::default() {
            return Ok(());
        }
        let line = Line::new(time, "minute")
            .value("down_bytes", count.down_bytes)
            .value("down_packets", count.down_packets)
            .value("up_bytes", count.up_bytes)
            .value("up_packets", count.up_packets)
            .value("tcp_opened", count.tcp_opened)
            .value("tcp_closed", count.tcp_closed)
            .value("tcp_failed", count.tcp_failed)
            .value("data_packets", count.data_packets)
            .value("resent_fast", count.resent_fast)
            .value("resent_timeout", count.resent_timeout)
            .value("bad_checksum", count.bad_checksum)
            .value("ignored", count.ignored)
            .value("reassembled", count.reassembled)
            .value("pings", count.pings)
            .value("buffer_drops", count.buffer_drops)
            .value("clients", snapshot.clients())
            .value("tcp_active", snapshot.tcp_active())
            .value("udp_active", snapshot.udp_active());
        self.previous = snapshot;
        self.write(time, line)
    }

    fn write_stop(
        &mut self,
        now: Instant,
        time: DateTime<Utc>,
        snapshot: Snapshot,
        reason: StopReason,
    ) -> io::Result<()> {
        self.write_counters(time, snapshot)?;
        let duration = now.saturating_duration_since(self.started);
        let line = Line::new(time, "stop")
            .constant("reason", reason.id())
            .value("duration_s", duration.as_secs());
        self.write(time, line)
    }

    /// Append a line to the file of the month.
    ///
    /// The file is not kept open, so that the user may delete it (or the directory) at any time.
    fn write(&mut self, time: DateTime<Utc>, line: Line) -> io::Result<()> {
        let path = self
            .directory
            .join(format!("journal-{}.jsonl", time.format("%Y-%m")));
        let mut text = line.finish();
        fs::create_dir_all(&self.directory)?;
        if self.path.as_ref() != Some(&path) {
            if is_truncated(&path)? {
                // the previous execution has been killed while it was writing
                text.insert(0, '\n');
            }
            self.path = Some(path.clone());
        }
        let mut file = OpenOptions::new().append(true).create(true).open(&path)?;
        file.write_all(text.as_bytes())
    }
}

/// Indicate whether the end of the last line is missing.
fn is_truncated(path: &Path) -> io::Result<bool> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last != *b"\n")
}

fn lock() -> MutexGuard<'static, Option<Journal>> {
    // at worst, something is missing in the journal
    JOURNAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Write something to the journal, if it is enabled. If this fails, then it is disabled: it must
/// never disturb the relay server.
fn with_journal<F: FnOnce(&mut Journal) -> io::Result<()>>(write: F) {
    if ENABLED.load(Ordering::Relaxed) {
        write_or_disable(&mut lock(), write);
    }
}

fn write_or_disable<F: FnOnce(&mut Journal) -> io::Result<()>>(
    journal: &mut Option<Journal>,
    write: F,
) {
    if let Some(Err(err)) = journal.as_mut().map(write) {
        warn!(
            target: TAG,
            "Cannot write the usage journal, it is disabled until the next execution: {}", err
        );
        *journal = None;
        ENABLED.store(false, Ordering::Relaxed);
    }
}

/// Start to write the journal in a directory, which is created if necessary.
///
/// `ipv6` indicates whether the user requested to redirect IPv6, or `None` if this is not known.
pub fn start(directory: PathBuf, command: Command, ipv6: Option<bool>) {
    let journal = Journal::new(directory, Instant::now(), Snapshot::take());
    *lock() = Some(journal);
    ENABLED.store(true, Ordering::Relaxed);
    with_journal(|journal| journal.write_start(Utc::now(), command, ipv6));
}

/// Write an event, if the journal is enabled.
pub fn record(event: Event) {
    with_journal(|journal| journal.write_event(Utc::now(), event));
}

/// Called periodically by the relay server.
pub(crate) fn tick(now: Instant) {
    with_journal(|journal| journal.tick(now, Utc::now()));
}

/// Write what is not written yet, then the end of the execution. Nothing more is written afterwards.
pub fn stop(reason: StopReason) {
    // locked until the end, otherwise another thread could write something after the last line
    let mut journal = lock();
    write_or_disable(&mut journal, |journal| {
        journal.write_stop(Instant::now(), Utc::now(), Snapshot::take(), reason)
    });
    *journal = None;
    ENABLED.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::TempDir;

    fn read(directory: &TempDir, name: &str) -> String {
        fs::read_to_string(directory.path().join(name)).unwrap()
    }

    fn time(time: &str) -> DateTime<Utc> {
        time.parse().unwrap()
    }

    fn journal(directory: PathBuf) -> Journal {
        Journal::new(directory, Instant::now(), Snapshot::default())
    }

    #[test]
    fn lines() {
        let directory = TempDir::new("journal-lines");
        // it does not exist yet
        let mut journal = journal(directory.path().join("a").join("b"));
        let t = time("2026-12-28T10:00:00.999Z");
        journal.write_start(t, Command::Run, Some(true)).unwrap();
        for event in [
            Event::DeviceConnected { device: 0 },
            Event::ClientConnected { client: 3 },
            Event::ClientDisconnected {
                client: 3,
                duration: Duration::from_millis(61_900),
            },
            Event::DeviceDisconnected { device: 0 },
            Event::Error(ErrorCategory::Tunnel),
        ] {
            journal.write_event(t, event).unwrap();
        }
        let snapshot = Snapshot {
            down_packets: 2,
            down_bytes: 3000,
            tcp_opened: 5,
            tcp_closed: 1,
            ..Snapshot::default()
        };
        let end = journal.started + Duration::from_secs(90);
        journal
            .write_stop(end, t, snapshot, StopReason::Interrupted)
            .unwrap();

        let expected = format!(
            "{{'t':'2026-12-28T10:00:00Z','e':'start','schema':1,'version':'{}','command':'run',\
             'ipv6':true,'os':'{}','arch':'{}'}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'device_connected','device':0}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'client_connected','client':3}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'client_disconnected','client':3,'duration_s':61}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'device_disconnected','device':0}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'error','category':'tunnel'}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'minute','down_bytes':3000,'down_packets':2,\
             'up_bytes':0,'up_packets':0,'tcp_opened':5,'tcp_closed':1,'tcp_failed':0,\
             'data_packets':0,'resent_fast':0,'resent_timeout':0,'bad_checksum':0,'ignored':0,\
             'reassembled':0,'pings':0,'buffer_drops':0,'clients':0,'tcp_active':4,\
             'udp_active':0}}\n\
             {{'t':'2026-12-28T10:00:00Z','e':'stop','reason':'interrupted','duration_s':90}}\n",
            env!("CARGO_PKG_VERSION"),
            env::consts::OS,
            env::consts::ARCH
        );
        let expected = expected.replace('\'', "\"");
        assert_eq!(expected, read(&directory, "a/b/journal-2026-12.jsonl"));
    }

    #[test]
    fn counters_are_written_every_minute_if_they_changed() {
        let directory = TempDir::new("journal-counters");
        let path = directory.path().join("journal-2026-12.jsonl");
        let mut journal = journal(directory.path().to_path_buf());
        let start = journal.started;
        let t = time("2026-12-28T10:00:00Z");

        // the counters are global, so the other tests may change them
        journal.tick(start + Duration::from_secs(59), t).unwrap();
        assert!(!path.exists());
        crate::relay::stats::COUNTERS.pings.increment();
        journal.tick(start + Duration::from_secs(60), t).unwrap();
        assert_eq!(1, read(&directory, "journal-2026-12.jsonl").lines().count());
        assert_eq!(start + Duration::from_secs(120), journal.next_counters);
        // suspended for a long time
        let now = start + Duration::from_secs(10_000);
        journal.tick(now, t).unwrap();
        assert_eq!(now + COUNTERS_INTERVAL, journal.next_counters);

        fs::remove_file(&path).unwrap();
        let mut snapshot = journal.previous.clone();
        journal.write_counters(t, snapshot.clone()).unwrap();
        assert!(!path.exists());
        // only the increase since the previous line
        for pings in [2, 5] {
            snapshot.pings += pings;
            journal.write_counters(t, snapshot.clone()).unwrap();
        }
        let content = read(&directory, "journal-2026-12.jsonl");
        let lines: Vec<_> = content.lines().collect();
        assert_eq!(2, lines.len());
        assert!(lines[0].contains(",\"pings\":2,"));
        assert!(lines[1].contains(",\"pings\":5,"));
    }

    #[test]
    fn one_file_per_month() {
        let directory = TempDir::new("journal-months");
        let mut journal = journal(directory.path().to_path_buf());
        let event = Event::ClientConnected { client: 0 };
        for t in ["2026-12-31T23:59:59Z", "2027-01-01T00:00:00Z"] {
            journal.write_event(time(t), event).unwrap();
        }
        assert_eq!(1, read(&directory, "journal-2026-12.jsonl").lines().count());
        assert_eq!(1, read(&directory, "journal-2027-01.jsonl").lines().count());
    }

    #[test]
    fn previous_content_is_kept() {
        let directory = TempDir::new("journal-append");
        let path = directory.path().join("journal-2026-12.jsonl");
        for (previous, expected) in [("", ""), ("abc\n", "abc\n"), ("abc\n{\"t", "abc\n{\"t\n")] {
            fs::write(&path, previous).unwrap();
            let mut journal = journal(directory.path().to_path_buf());
            for _ in 0..2 {
                let event = Event::Error(ErrorCategory::Relay);
                let t = time("2026-12-28T10:00:00Z");
                journal.write_event(t, event).unwrap();
            }
            let line = "{\"t\":\"2026-12-28T10:00:00Z\",\"e\":\"error\",\"category\":\"relay\"}\n";
            let expected = format!("{}{}{}", expected, line, line);
            assert_eq!(expected, read(&directory, "journal-2026-12.jsonl"));
        }
    }

    #[test]
    fn deleted_directory() {
        let directory = TempDir::new("journal-deleted");
        let path = directory.path().join("journal");
        let mut journal = journal(path.clone());
        for _ in 0..2 {
            let event = Event::ClientConnected { client: 0 };
            let t = time("2026-12-28T10:00:00Z");
            journal.write_event(t, event).unwrap();
            assert!(path.join("journal-2026-12.jsonl").exists());
            fs::remove_dir_all(&path).unwrap();
        }
    }

    #[test]
    fn disabled_on_error() {
        let directory = TempDir::new("journal-error");
        // the directory cannot be created, because there is a file having the same name
        let path = directory.path().join("file");
        fs::write(&path, "").unwrap();
        let mut journal = Some(journal(path));
        let mut calls = 0;
        for _ in 0..2 {
            write_or_disable(&mut journal, |journal| {
                calls += 1;
                journal.write_event(Utc::now(), Event::ClientConnected { client: 0 })
            });
            assert!(journal.is_none());
        }
        // there is no other attempt
        assert_eq!(1, calls);
    }
}
