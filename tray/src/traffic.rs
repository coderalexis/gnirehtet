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

//! The traffic, from the counters printed every second by `gnirehtet autorun --live-stats`.

use crate::json::Value;

const SCHEMA: u32 = 1;

/// The counters since the start of the relay server (their format is documented in `DEVELOP.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub uptime_ms: u64,
    pub down_bytes: u64,
    pub up_bytes: u64,
}

impl Stats {
    /// Parse a line, or return `None` if this is something else (typically a log).
    pub fn parse(line: &str) -> Option<Self> {
        if !line.starts_with('{') {
            return None;
        }
        let value = Value::parse(line)?;
        if value.get("e")?.as_str()? != "stats" || value.get("schema")?.as_u32()? != SCHEMA {
            return None;
        }
        let number = |key| value.get(key)?.as_u64();
        Some(Self {
            uptime_ms: number("uptime_ms")?,
            down_bytes: number("down_bytes")?,
            up_bytes: number("up_bytes")?,
        })
    }
}

/// What to display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    /// Bytes per second (download, upload), or `None` if they are not known.
    pub speeds: Option<(u64, u64)>,
    /// Bytes since the user connected.
    pub down_total: u64,
    pub up_total: u64,
}

/// Compute the speeds and the totals.
#[derive(Default)]
pub struct Meter {
    traffic: Traffic,
    previous: Option<Stats>,
}

impl Meter {
    pub fn traffic(&self) -> Traffic {
        self.traffic
    }

    pub fn on_stats(&mut self, stats: Stats) {
        // the relay server may have been started again after a failure, in the same session
        let previous = self
            .previous
            .filter(|previous| {
                stats.uptime_ms >= previous.uptime_ms
                    && stats.down_bytes >= previous.down_bytes
                    && stats.up_bytes >= previous.up_bytes
            })
            .unwrap_or_default();
        let down = stats.down_bytes - previous.down_bytes;
        let up = stats.up_bytes - previous.up_bytes;
        self.traffic.down_total += down;
        self.traffic.up_total += up;
        let elapsed = stats.uptime_ms - previous.uptime_ms;
        if elapsed > 0 {
            self.traffic.speeds = Some((per_second(down, elapsed), per_second(up, elapsed)));
        }
        self.previous = Some(stats);
    }

    /// The relay server is stopped: only keep the totals.
    pub fn on_stop(&mut self) {
        self.traffic.speeds = None;
        self.previous = None;
    }
}

fn per_second(bytes: u64, milliseconds: u64) -> u64 {
    bytes.saturating_mul(1000) / milliseconds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(uptime_ms: u64, down_bytes: u64, up_bytes: u64) -> Stats {
        Stats {
            uptime_ms,
            down_bytes,
            up_bytes,
        }
    }

    #[test]
    fn parse_lines() {
        // the line checked by the tests of the relay server
        let line = "{\"e\":\"stats\",\"schema\":1,\"uptime_ms\":61005,\"down_bytes\":5000000000,\
                    \"down_packets\":4,\"up_bytes\":300,\"up_packets\":2,\"clients\":2,\
                    \"tcp_active\":5,\"udp_active\":1}\n";
        assert_eq!(Some(stats(61005, 5_000_000_000, 300)), Stats::parse(line));
        assert_eq!(
            None,
            Stats::parse(&line.replace("\"schema\":1", "\"schema\":2"))
        );
        assert_eq!(None, Stats::parse(&line.replace("\"stats\"", "\"other\"")));
        assert_eq!(None, Stats::parse(&line[..40]));
        let log = "2026-12-28 10:00:00.123 INFO TunnelServer: Client #0 connected";
        assert_eq!(None, Stats::parse(log));
    }

    #[test]
    fn speeds_and_totals() {
        let mut meter = Meter::default();
        assert_eq!(Traffic::default(), meter.traffic());
        meter.on_stats(stats(0, 0, 0));
        assert_eq!(None, meter.traffic().speeds);
        meter.on_stats(stats(1000, 2000, 10));
        assert_eq!(Some((2000, 10)), meter.traffic().speeds);
        // the interval is not exact
        meter.on_stats(stats(3000, 5000, 10));
        assert_eq!(Some((1500, 0)), meter.traffic().speeds);
        assert_eq!(5000, meter.traffic().down_total);
    }

    #[test]
    fn keep_the_totals_after_a_failure() {
        let mut meter = Meter::default();
        meter.on_stats(stats(1000, 2000, 10));
        meter.on_stop();
        assert_eq!(None, meter.traffic().speeds);
        assert_eq!(2000, meter.traffic().down_total);
        meter.on_stats(stats(0, 0, 0));
        meter.on_stats(stats(1000, 500, 5));
        assert_eq!(Some((500, 5)), meter.traffic().speeds);
        assert_eq!(
            (2500, 15),
            (meter.traffic().down_total, meter.traffic().up_total)
        );
        // even if the end has been missed
        meter.on_stats(stats(500, 100, 1));
        assert_eq!(
            (2600, 16),
            (meter.traffic().down_total, meter.traffic().up_total)
        );
        assert_eq!(Some((200, 2)), meter.traffic().speeds);
    }
}
