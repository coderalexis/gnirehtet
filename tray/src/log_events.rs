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

//! Detect that something may have changed from the output of `gnirehtet autorun`.
//!
//! This is only used to know when to execute `gnirehtet status --json` again, and to display the last
//! error: the state is never deduced from the logs. If their format changes, then a change is just
//! detected later.
//!
//! The logs contain the addresses of all the connections, so they are never stored.

use std::time::{Duration, Instant};

/// `gnirehtet status` opens a connection to check the relay server. As in the journal, a client is
/// ignored if it is disconnected before this delay (otherwise, each check would trigger another one).
const MIN_CLIENT_DURATION: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogEvent {
    ClientConnected(u32),
    ClientDisconnected(u32),
    /// A message about adb.
    Adb,
    /// Another message about the devices.
    Device,
}

/// A line which is worth being considered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub event: LogEvent,
    /// The message, if this is an error.
    pub error: Option<String>,
}

impl LogLine {
    /// Parse a line like `2026-12-28 10:00:00.123 INFO TunnelServer: Client #0 connected`.
    ///
    /// Return `None` if it has another format, or if it is about the traffic.
    pub fn parse(line: &str) -> Option<Self> {
        let mut tokens = line.trim_end().splitn(5, ' ');
        let level = tokens.nth(2)?;
        let target = tokens.next()?.strip_suffix(':')?;
        let message = tokens.next()?;
        let event = match target {
            "TunnelServer" => Self::parse_client(message)?,
            "AdbMonitor" => LogEvent::Adb,
            "Main" => LogEvent::Device,
            _ => return None,
        };
        Some(Self {
            event,
            error: (level == "ERROR").then(|| message.to_string()),
        })
    }

    fn parse_client(message: &str) -> Option<LogEvent> {
        let (id, action) = message.strip_prefix("Client #")?.split_once(' ')?;
        let id = id.parse().ok()?;
        match action {
            "connected" => Some(LogEvent::ClientConnected(id)),
            "disconnected" => Some(LogEvent::ClientDisconnected(id)),
            _ => None,
        }
    }
}

/// Decide which events are worth checking the status.
#[derive(Default)]
pub struct ActivityDetector {
    // the clients which may only be connected by "gnirehtet status"
    recent_clients: Vec<(u32, Instant)>,
    // adb is retried forever if it does not work: only consider the first message
    adb_failing: bool,
}

impl ActivityDetector {
    /// Return `true` if something may have changed.
    pub fn on_event(&mut self, event: &LogEvent, now: Instant) -> bool {
        match event {
            LogEvent::Adb => !std::mem::replace(&mut self.adb_failing, true),
            LogEvent::Device => {
                self.adb_failing = false;
                true
            }
            LogEvent::ClientConnected(id) => {
                self.recent_clients.push((*id, now));
                false
            }
            LogEvent::ClientDisconnected(id) => {
                let count = self.recent_clients.len();
                self.recent_clients.retain(|(recent, _)| recent != id);
                self.recent_clients.len() == count
            }
        }
    }

    /// Return `true` if a client is connected for long enough. It must be called regularly.
    pub fn on_tick(&mut self, now: Instant) -> bool {
        let count = self.recent_clients.len();
        self.recent_clients
            .retain(|(_, since)| now.duration_since(*since) < MIN_CLIENT_DURATION);
        self.recent_clients.len() != count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lines() {
        let event = |line| LogLine::parse(line).map(|line| line.event);
        assert_eq!(
            Some(LogEvent::ClientConnected(12)),
            event("2026-12-28 10:00:00.123 INFO TunnelServer: Client #12 connected\r")
        );
        assert_eq!(
            Some(LogEvent::ClientDisconnected(0)),
            event("2026-12-28 10:00:00.123 INFO TunnelServer: Client #0 disconnected")
        );
        assert_eq!(
            Some(LogEvent::Device),
            event("2026-12-28 10:00:00.123 INFO Main: Starting client...")
        );
        let error =
            "2026-12-28 10:00:00.123 ERROR AdbMonitor: Could not restart adb daemon: adb not found";
        assert_eq!(
            Some(LogLine {
                event: LogEvent::Adb,
                error: Some("Could not restart adb daemon: adb not found".to_string()),
            }),
            LogLine::parse(error)
        );
        for ignored in [
            "",
            "Starting: Intent { act=com.genymobile.gnirehtet.START }",
            "2026-12-28 10:00:00.123 INFO TcpConnection: 10.0.0.2:4 -> 1.2.3.4:443 Open",
            "2026-12-28 10:00:00.123 ERROR TcpConnection: 10.0.0.2:4 -> 1.2.3.4:443 Cannot read",
            "2026-12-28 10:00:00.123 INFO TunnelServer: Client #x connected",
            "2026-12-28 10:00:00.123 INFO TunnelServer: something else",
        ] {
            assert_eq!(None, LogLine::parse(ignored), "{}", ignored);
        }
    }

    #[test]
    fn ignore_connections_of_status() {
        let mut detector = ActivityDetector::default();
        let start = Instant::now();
        assert!(!detector.on_event(&LogEvent::ClientConnected(1), start));
        assert!(!detector.on_event(&LogEvent::ClientDisconnected(1), start));
        assert!(!detector.on_tick(start + Duration::from_secs(5)));
    }

    #[test]
    fn detect_clients() {
        let mut detector = ActivityDetector::default();
        let start = Instant::now();
        assert!(!detector.on_event(&LogEvent::ClientConnected(1), start));
        assert!(!detector.on_tick(start + Duration::from_millis(900)));
        assert!(detector.on_tick(start + Duration::from_secs(1)));
        assert!(!detector.on_tick(start + Duration::from_secs(2)));
        assert!(detector.on_event(
            &LogEvent::ClientDisconnected(1),
            start + Duration::from_secs(9)
        ));
    }

    #[test]
    fn only_consider_first_failure_of_adb() {
        let mut detector = ActivityDetector::default();
        let now = Instant::now();
        assert!(detector.on_event(&LogEvent::Adb, now));
        assert!(!detector.on_event(&LogEvent::Adb, now));
        assert!(detector.on_event(&LogEvent::Device, now));
        assert!(detector.on_event(&LogEvent::Adb, now));
    }
}
