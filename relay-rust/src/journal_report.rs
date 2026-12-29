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

//! Command `journal`: summary of the usage journal written by the relay server (see `journal.rs`).

use crate::json::{FlatObject, Json};
use chrono::{DateTime, Days, NaiveDate, SecondsFormat, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Version of the format of `journal --json`: it must be incremented if a field is removed, or if its
/// meaning changes (but not if a field is added).
const SCHEMA: u32 = 1;

const ENVIRONMENT_VARIABLE: &str = "GNIREHTET_JOURNAL";
/// Period covered by the counters of an event `minute`.
const MINUTE_S: u64 = 60;

/// Return the directory given by the environment variable, which also enables the journal.
pub fn environment_directory() -> Option<PathBuf> {
    environment_directory_from(|name| env::var_os(name))
}

fn environment_directory_from<F: Fn(&str) -> Option<OsString>>(get_var: F) -> Option<PathBuf> {
    get_var(ENVIRONMENT_VARIABLE)
        .filter(|directory| !directory.is_empty())
        .map(PathBuf::from)
}

/// Return the directory of the journal, or `None` if the system does not define any location.
pub fn directory() -> Option<PathBuf> {
    directory_from(env::consts::OS, |name| env::var_os(name))
}

fn directory_from<F: Fn(&str) -> Option<OsString>>(os: &str, get_var: F) -> Option<PathBuf> {
    if let Some(directory) = environment_directory_from(&get_var) {
        return Some(directory);
    }
    let base = |name| {
        get_var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    match os {
        "windows" => Some(base("LOCALAPPDATA")?.join("gnirehtet").join("journal")),
        "macos" => Some(base("HOME")?.join("Library").join("Logs").join("gnirehtet")),
        _ => {
            let state = base("XDG_STATE_HOME")
                .or_else(|| Some(base("HOME")?.join(".local").join("state")))?;
            Some(state.join("gnirehtet").join("journal"))
        }
    }
}

/// What happened during a day, or several ones.
#[derive(Clone, Default)]
struct Totals {
    // time of the first and of the last event
    period: Option<(DateTime<Utc>, DateTime<Utc>)>,
    // indexes of the executions of the relay server
    sessions: BTreeSet<usize>,
    connected_s: u64,
    // durations between a disconnection and the next connection
    gaps_s: Vec<u64>,
    down_bytes: u64,
    up_bytes: u64,
    // maximum during one minute
    peak_down_bytes: u64,
    peak_up_bytes: u64,
    tcp_opened: u64,
    tcp_failed: u64,
    data_packets: u64,
    resent_fast: u64,
    resent_timeout: u64,
    bad_checksum: u64,
    buffer_drops: u64,
    errors: BTreeMap<String, u64>,
}

impl Totals {
    fn extend_period(&mut self, start: DateTime<Utc>, end: DateTime<Utc>) {
        let period = self.period.get_or_insert((start, end));
        *period = (period.0.min(start), period.1.max(end));
    }

    fn add(&mut self, other: &Self) {
        if let Some((start, end)) = other.period {
            self.extend_period(start, end);
        }
        self.sessions.extend(&other.sessions);
        self.connected_s += other.connected_s;
        self.gaps_s.extend(&other.gaps_s);
        self.down_bytes += other.down_bytes;
        self.up_bytes += other.up_bytes;
        self.peak_down_bytes = self.peak_down_bytes.max(other.peak_down_bytes);
        self.peak_up_bytes = self.peak_up_bytes.max(other.peak_up_bytes);
        self.tcp_opened += other.tcp_opened;
        self.tcp_failed += other.tcp_failed;
        self.data_packets += other.data_packets;
        self.resent_fast += other.resent_fast;
        self.resent_timeout += other.resent_timeout;
        self.bad_checksum += other.bad_checksum;
        self.buffer_drops += other.buffer_drops;
        for (category, count) in &other.errors {
            *self.errors.entry(category.clone()).or_default() += count;
        }
    }

    fn add_minute(&mut self, minute: &FlatObject) {
        let count = |key| minute.number(key).unwrap_or(0);
        let (down_bytes, up_bytes) = (count("down_bytes"), count("up_bytes"));
        self.down_bytes += down_bytes;
        self.up_bytes += up_bytes;
        self.peak_down_bytes = self.peak_down_bytes.max(down_bytes);
        self.peak_up_bytes = self.peak_up_bytes.max(up_bytes);
        self.tcp_opened += count("tcp_opened");
        self.tcp_failed += count("tcp_failed");
        self.data_packets += count("data_packets");
        self.resent_fast += count("resent_fast");
        self.resent_timeout += count("resent_timeout");
        self.bad_checksum += count("bad_checksum");
        self.buffer_drops += count("buffer_drops");
    }

    fn median_gap_s(&self) -> Option<u64> {
        let mut gaps = self.gaps_s.clone();
        gaps.sort_unstable();
        let last = gaps.len().checked_sub(1)?;
        // the same item twice if their number is odd
        Some((gaps[last / 2] + gaps[last.div_ceil(2)]) / 2)
    }

    fn max_gap_s(&self) -> Option<u64> {
        self.gaps_s.iter().copied().max()
    }

    fn resent(&self) -> u64 {
        self.resent_fast + self.resent_timeout
    }

    fn resent_percent(&self) -> f64 {
        if self.data_packets == 0 {
            0.0
        } else {
            self.resent() as f64 * 100.0 / self.data_packets as f64
        }
    }

    fn error_count(&self) -> u64 {
        self.errors.values().sum()
    }

    fn to_json_fields(&self) -> Vec<(&'static str, Json)> {
        let time = |time: &DateTime<Utc>| Json::string(&format_time(*time));
        let errors: Vec<_> = self.errors.iter().collect();
        vec![
            (
                "from",
                Json::optional(&self.period, |(start, _)| time(start)),
            ),
            ("to", Json::optional(&self.period, |(_, end)| time(end))),
            ("sessions", Json::Number(self.sessions.len() as u64)),
            ("connected_s", Json::Number(self.connected_s)),
            ("reconnections", Json::Number(self.gaps_s.len() as u64)),
            (
                "median_gap_s",
                Json::optional(&self.median_gap_s(), |gap| Json::Number(*gap)),
            ),
            (
                "max_gap_s",
                Json::optional(&self.max_gap_s(), |gap| Json::Number(*gap)),
            ),
            ("down_bytes", Json::Number(self.down_bytes)),
            ("up_bytes", Json::Number(self.up_bytes)),
            (
                "peak_down_bytes_per_s",
                Json::Number(self.peak_down_bytes / MINUTE_S),
            ),
            (
                "peak_up_bytes_per_s",
                Json::Number(self.peak_up_bytes / MINUTE_S),
            ),
            ("tcp_opened", Json::Number(self.tcp_opened)),
            ("tcp_failed", Json::Number(self.tcp_failed)),
            ("data_packets", Json::Number(self.data_packets)),
            ("resent_packets", Json::Number(self.resent())),
            ("resent_percent", Json::Decimal(self.resent_percent())),
            ("resent_fast", Json::Number(self.resent_fast)),
            ("resent_timeout", Json::Number(self.resent_timeout)),
            ("bad_checksum", Json::Number(self.bad_checksum)),
            ("buffer_drops", Json::Number(self.buffer_drops)),
            (
                "errors",
                Json::array(&errors, |(category, count)| {
                    Json::Object(vec![
                        ("category", Json::string(category)),
                        ("count", Json::Number(**count)),
                    ])
                }),
            ),
        ]
    }
}

/// An execution of the relay server, while it is being read.
struct Session {
    index: usize,
    // time of the last event
    last: DateTime<Utc>,
    // the connections and the disconnections of the clients: they are only handled at the end, because
    // some of them must be ignored
    client_events: Vec<ClientEvent>,
}

struct ClientEvent {
    time: DateTime<Utc>,
    client: Option<u64>,
    connected: bool,
}

#[derive(Default)]
struct Reader {
    days: BTreeMap<NaiveDate, Totals>,
    session: Option<Session>,
    session_count: usize,
    invalid_lines: u64,
}

impl Reader {
    fn read_line(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let object = FlatObject::parse(line);
        let fields = object.as_ref().and_then(|object| {
            let time: DateTime<Utc> = object.string("t")?.parse().ok()?;
            Some((time, object.string("e")?, object))
        });
        match fields {
            Some((time, event, object)) => self.read_event(time, event, object),
            // typically, the relay server has been killed while it was writing
            None => self.invalid_lines += 1,
        }
    }

    fn read_event(&mut self, time: DateTime<Utc>, event: &str, object: &FlatObject) {
        match event {
            "start" => self.end_session(None),
            "stop"
            | "minute"
            | "error"
            | "client_connected"
            | "client_disconnected"
            | "device_connected"
            | "device_disconnected" => (),
            // written by a more recent version
            _ => return,
        }
        // the start is missing if the user deleted a file
        let session = self.session.get_or_insert_with(|| {
            self.session_count += 1;
            Session {
                index: self.session_count,
                last: time,
                client_events: Vec::new(),
            }
        });
        session.last = time;
        let day = self.days.entry(time.date_naive()).or_default();
        day.sessions.insert(session.index);
        day.extend_period(time, time);
        match event {
            "client_connected" => session.client_events.push(ClientEvent {
                time,
                client: object.number("client"),
                connected: true,
            }),
            "client_disconnected" => {
                let client = object.number("client");
                if object.number("duration_s") == Some(0) {
                    // This is not the application, or it could not use the connection. In particular,
                    // `gnirehtet status` connects to the relay server to check that it is listening.
                    session
                        .client_events
                        .retain(|event| client.is_none() || event.client != client);
                } else {
                    session.client_events.push(ClientEvent {
                        time,
                        client,
                        connected: false,
                    });
                }
            }
            "minute" => day.add_minute(object),
            "error" => {
                let category = object.string("category").unwrap_or("unknown");
                *day.errors.entry(category.to_string()).or_default() += 1;
            }
            "stop" => self.end_session(Some(time)),
            _ => (),
        }
    }

    /// End the current session, at the time of its last event if it is not known.
    fn end_session(&mut self, time: Option<DateTime<Utc>>) {
        let Some(session) = self.session.take() else {
            return;
        };
        let mut clients: usize = 0;
        // since when at least one client is connected
        let mut connected_since = None;
        // the disconnections which are not followed by a connection yet
        let mut disconnections = Vec::new();
        for ClientEvent {
            time, connected, ..
        } in session.client_events
        {
            if connected {
                clients += 1;
                connected_since.get_or_insert(time);
                // the last one: the other ones may be from devices which are not used anymore
                if let Some(disconnection) = disconnections.pop() {
                    let day = self.days.entry(time.date_naive()).or_default();
                    day.gaps_s.push(seconds_between(disconnection, time));
                }
            } else {
                disconnections.push(time);
                clients = clients.saturating_sub(1);
                if clients == 0 {
                    if let Some(start) = connected_since.take() {
                        self.add_connected(session.index, start, time);
                    }
                }
            }
        }
        if let Some(start) = connected_since {
            self.add_connected(session.index, start, time.unwrap_or(session.last));
        }
    }

    /// Count the time during which a client was connected, for each day.
    fn add_connected(&mut self, session: usize, mut start: DateTime<Utc>, end: DateTime<Utc>) {
        while start < end {
            let date = start.date_naive();
            let midnight = date
                .checked_add_days(Days::new(1))
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .map_or(end, |midnight| midnight.and_utc());
            let day_end = end.min(midnight);
            let day = self.days.entry(date).or_default();
            day.sessions.insert(session);
            day.extend_period(start, day_end);
            day.connected_s += seconds_between(start, day_end);
            start = day_end;
        }
    }
}

/// The clock may have been changed in the meantime.
fn seconds_between(start: DateTime<Utc>, end: DateTime<Utc>) -> u64 {
    u64::try_from((end - start).num_seconds()).unwrap_or(0)
}

/// Summary of the journal.
pub struct Summary {
    directory: PathBuf,
    // only the last days, if it is defined
    last_days: Option<u32>,
    total: Totals,
    days: BTreeMap<NaiveDate, Totals>,
    invalid_lines: u64,
}

impl Summary {
    /// Read all the files. If `last_days` is defined, only consider this number of days (including
    /// `today`).
    pub fn read(directory: &Path, last_days: Option<u32>, today: NaiveDate) -> io::Result<Self> {
        let mut reader = Reader::default();
        for path in list_files(directory)? {
            let content = fs::read(path)?;
            for line in String::from_utf8_lossy(&content).lines() {
                reader.read_line(line);
            }
        }
        reader.end_session(None);

        // everything has been read, because a session may have started before
        let first_day = last_days.map(|days| {
            today
                .checked_sub_days(Days::new(u64::from(days).saturating_sub(1)))
                .unwrap_or(NaiveDate::MIN)
        });
        let mut days = reader.days;
        days.retain(|date, _| first_day.is_none_or(|first_day| *date >= first_day));
        let mut total = Totals::default();
        days.values().for_each(|day| total.add(day));
        Ok(Self {
            directory: directory.to_path_buf(),
            last_days,
            total,
            days,
            invalid_lines: reader.invalid_lines,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty()
    }

    pub fn to_json(&self) -> String {
        let mut fields = vec![
            ("schema", Json::number(SCHEMA)),
            (
                "directory",
                Json::string(&self.directory.display().to_string()),
            ),
            (
                "last_days",
                Json::optional(&self.last_days, |days| Json::number(*days)),
            ),
            ("invalid_lines", Json::Number(self.invalid_lines)),
        ];
        fields.extend(self.total.to_json_fields());
        let days: Vec<_> = self.days.iter().collect();
        let days = Json::array(&days, |(date, day)| {
            let mut fields = vec![("date", Json::string(&date.to_string()))];
            fields.extend(day.to_json_fields());
            Json::Object(fields)
        });
        fields.push(("days", days));
        Json::Object(fields).to_text()
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        let mut line = |name: &str, value: String| {
            let _ = writeln!(text, "{:<23}{}", format!("{}:", name), value);
        };
        let total = &self.total;
        line("Journal", self.directory.display().to_string());
        if let Some((start, end)) = total.period {
            const FORMAT: &str = "%Y-%m-%d %H:%M";
            let (start, end) = (start.format(FORMAT), end.format(FORMAT));
            line("Period", format!("{} to {} (UTC)", start, end));
        }
        line("Sessions", total.sessions.len().to_string());
        line("Time connected", format_duration(total.connected_s));
        let mut reconnections = total.gaps_s.len().to_string();
        if let (Some(median), Some(max)) = (total.median_gap_s(), total.max_gap_s()) {
            let _ = write!(
                reconnections,
                " (median time {}, maximum {})",
                format_duration(median),
                format_duration(max)
            );
        }
        line("Reconnections", reconnections);
        for (name, bytes, peak) in [
            ("Downloaded", total.down_bytes, total.peak_down_bytes),
            ("Uploaded", total.up_bytes, total.peak_up_bytes),
        ] {
            let (bytes, peak) = (format_bytes(bytes), format_bytes(peak / MINUTE_S));
            let value = format!("{} (peak {}/s over one minute)", bytes, peak);
            line(name, value);
        }
        line(
            "TCP connections",
            format!("{} opened, {} failed", total.tcp_opened, total.tcp_failed),
        );
        line(
            "Retransmitted packets",
            format!(
                "{} of {} ({:.3}%): {} reported by the device, {} after a timeout",
                total.resent(),
                total.data_packets,
                total.resent_percent(),
                total.resent_fast,
                total.resent_timeout
            ),
        );
        line("Invalid checksums", total.bad_checksum.to_string());
        line(
            "Packets dropped",
            format!("{} (buffer full)", total.buffer_drops),
        );
        let errors: Vec<_> = total
            .errors
            .iter()
            .map(|(category, count)| format!("{} {}", count, category))
            .collect();
        line(
            "Errors",
            if errors.is_empty() {
                "none".to_string()
            } else {
                errors.join(", ")
            },
        );
        if self.invalid_lines > 0 {
            line("Invalid lines", format!("{} (ignored)", self.invalid_lines));
        }

        text.push('\n');
        let mut row = |cells: [String; 9]| {
            let widths = [10, 13, 9, 12, 12, 9, 9, 9, 8];
            let mut line = String::new();
            for (cell, width) in cells.iter().zip(widths) {
                let _ = write!(line, "{:>1$}", cell, width);
            }
            let _ = writeln!(text, "{}", line);
        };
        row([
            "Day (UTC)",
            "Connected",
            "Reconn.",
            "Downloaded",
            "Uploaded",
            "TCP",
            "Failed",
            "Resent",
            "Errors",
        ]
        .map(String::from));
        for (date, day) in &self.days {
            row([
                date.to_string(),
                format_duration(day.connected_s),
                day.gaps_s.len().to_string(),
                format_bytes(day.down_bytes),
                format_bytes(day.up_bytes),
                day.tcp_opened.to_string(),
                day.tcp_failed.to_string(),
                day.resent().to_string(),
                day.error_count().to_string(),
            ]);
        }
        text
    }
}

/// List the files of the journal, in chronological order.
fn list_files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("journal-") && name.ends_with(".jsonl") {
            paths.push(entry.path());
        }
    }
    paths.sort();
    Ok(paths)
}

fn format_time(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn format_duration(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{} h {:02} min", hours, minutes)
    } else if minutes > 0 {
        format!("{} min {:02} s", minutes, seconds)
    } else {
        format!("{} s", seconds)
    }
}

/// 1 MB = 10^6 bytes.
fn format_bytes(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{} B", bytes),
        1_000..1_000_000 => format!("{:.1} kB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::TempDir;

    fn testdata() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("testdata")
            .join("journal")
    }

    fn date(date: &str) -> NaiveDate {
        date.parse().unwrap()
    }

    fn read_testdata(last_days: Option<u32>, today: &str) -> Summary {
        let mut summary = Summary::read(&testdata(), last_days, date(today)).unwrap();
        // it depends on this computer
        summary.directory = PathBuf::from("testdata");
        summary
    }

    /// Compare a report with the expected one.
    fn assert_report(name: &str, report: &str) {
        let expected = fs::read_to_string(testdata().join(name)).unwrap();
        assert_eq!(expected.trim_end(), report.trim_end(), "{}", report);
    }

    #[test]
    fn reports() {
        let summary = read_testdata(None, "2026-12-28");
        assert_report("report.txt", &summary.to_text());
        assert_report("report.json", &summary.to_json());
    }

    #[test]
    fn totals() {
        let summary = read_testdata(None, "2026-12-28");
        let total = &summary.total;
        assert_eq!(3, total.sessions.len());
        assert_eq!(vec![7, 20, 30, 92], total.gaps_s);
        assert_eq!(Some((20 + 30) / 2), total.median_gap_s());
        assert_eq!(Some(92), total.max_gap_s());
        assert_eq!(1_200_000_000, total.peak_down_bytes);
        assert_eq!(120_000_000, total.peak_up_bytes);
        assert_eq!((13, 7), (total.resent_fast, total.resent_timeout));
        assert_eq!(Some(&2), total.errors.get("tunnel"));
        assert_eq!(2, summary.invalid_lines);
        // the clients connected at midnight are counted on both days, the simultaneous ones once
        let connected: Vec<_> = summary.days.values().map(|day| day.connected_s).collect();
        assert_eq!(vec![1800 + 5388, 2400, 590 + 580 + 120 + 29], connected);
    }

    #[test]
    fn last_days() {
        let dates = |last_days, today| -> Vec<_> {
            let summary = read_testdata(Some(last_days), today);
            summary.days.keys().map(NaiveDate::to_string).collect()
        };
        assert_eq!(["2026-12-03"], dates(1, "2026-12-03")[..]);
        assert_eq!(["2026-12-03"], dates(2, "2026-12-03")[..]);
        assert_eq!(["2026-12-01", "2026-12-03"], dates(3, "2026-12-03")[..]);
        assert_eq!(3, dates(u32::MAX, "2026-12-03").len());

        // the session started the day before
        let summary = read_testdata(Some(3), "2026-12-03");
        assert_eq!(3, summary.total.sessions.len());
        assert_eq!(2400 + 590 + 580 + 120 + 29, summary.total.connected_s);
        assert_eq!(1_203_004_010, summary.total.down_bytes);

        assert!(read_testdata(Some(1), "2026-12-04").is_empty());
        assert!(read_testdata(Some(1), "2026-12-04")
            .to_json()
            .contains("\"median_gap_s\": null"));
    }

    #[test]
    fn only_the_files_of_the_journal() {
        let directory = TempDir::new("journal-files");
        let path = directory.path();
        let read = |directory: &Path| Summary::read(directory, None, date("2026-12-28"));
        assert!(read(&path.join("missing")).unwrap().is_empty());
        assert!(read(path).unwrap().is_empty());
        for name in ["other.jsonl", "journal-2026-12.jsonl.bak"] {
            fs::write(path.join(name), "abc").unwrap();
        }
        let summary = read(path).unwrap();
        assert!(summary.is_empty());
        assert_eq!(0, summary.invalid_lines);
        // this is not a directory
        assert!(read(&path.join("other.jsonl")).is_err());
    }

    /// The user may delete a file while the relay server is running.
    #[test]
    fn missing_start() {
        let directory = TempDir::new("journal-missing-start");
        let content =
            "{\"t\":\"2026-12-28T10:00:00Z\",\"e\":\"client_disconnected\",\"client\":0}\n\
                       {\"t\":\"2026-12-28T10:00:05Z\",\"e\":\"client_connected\",\"client\":1}\n\
                       {\"t\":\"2026-12-28T10:00:15Z\",\"e\":\"stop\"}\n";
        fs::write(directory.path().join("journal-2026-12.jsonl"), content).unwrap();
        let summary = Summary::read(directory.path(), None, date("2026-12-28")).unwrap();
        assert_eq!(1, summary.total.sessions.len());
        assert_eq!(vec![5], summary.total.gaps_s);
        assert_eq!(10, summary.total.connected_s);
    }

    #[test]
    fn default_directories() {
        let directory = |os: &str, variables: &[(&str, &str)]| {
            directory_from(os, |name| {
                let variable = variables.iter().find(|variable| variable.0 == name);
                variable.map(|variable| variable.1.into())
            })
        };
        let path = |parts: &[&str]| Some(parts.iter().collect::<PathBuf>());
        assert_eq!(
            path(&["local", "gnirehtet", "journal"]),
            directory("windows", &[("LOCALAPPDATA", "local"), ("HOME", "home")])
        );
        assert_eq!(
            path(&["state", "gnirehtet", "journal"]),
            directory("linux", &[("XDG_STATE_HOME", "state"), ("HOME", "home")])
        );
        for variables in [
            &[("HOME", "home")][..],
            &[("XDG_STATE_HOME", ""), ("HOME", "home")],
        ] {
            assert_eq!(
                path(&["home", ".local", "state", "gnirehtet", "journal"]),
                directory("linux", variables)
            );
        }
        assert_eq!(
            path(&["home", "Library", "Logs", "gnirehtet"]),
            directory("macos", &[("HOME", "home"), ("XDG_STATE_HOME", "state")])
        );
        for os in ["windows", "linux", "macos"] {
            assert_eq!(None, directory(os, &[]));
            let custom = [("GNIREHTET_JOURNAL", "custom"), ("HOME", "home")];
            assert_eq!(path(&["custom"]), directory(os, &custom));
        }
        // an empty value neither enables the journal nor changes its directory
        let empty = [("GNIREHTET_JOURNAL", ""), ("HOME", "home")];
        assert_eq!(
            path(&["home", "Library", "Logs", "gnirehtet"]),
            directory("macos", &empty)
        );
        assert_eq!(None, environment_directory_from(|_| Some("".into())));
        assert_eq!(None, environment_directory_from(|_| None));
    }

    #[test]
    fn units() {
        assert_eq!("999 B", format_bytes(999));
        assert_eq!("1.0 kB", format_bytes(1000));
        assert_eq!("12.3 MB", format_bytes(12_345_678));
        assert_eq!("1.50 GB", format_bytes(1_500_000_000));
        assert_eq!("59 s", format_duration(59));
        assert_eq!("1 min 05 s", format_duration(65));
        assert_eq!("27 h 02 min", format_duration(27 * 3600 + 125));
    }
}
