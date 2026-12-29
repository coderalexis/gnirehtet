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

//! The summary printed by `gnirehtet journal --json` (its format is documented in `DEVELOP.md`).

use crate::json::Value;
use crate::texts::{self, fill, t};

const SCHEMA: u32 = 1;

/// A time, in UTC or local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

impl Time {
    /// Parse a time like `2026-11-30T22:00:00Z`.
    fn parse(text: &str) -> Option<Self> {
        let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
        let mut date = date.split('-').map(|number| number.parse().ok());
        let mut time = time.split(':').map(|number| number.parse().ok());
        let time = Self {
            year: date.next()??,
            month: date.next()??,
            day: date.next()??,
            hour: time.next()??,
            minute: time.next()??,
        };
        let valid = (1..=12).contains(&time.month)
            && (1..=31).contains(&time.day)
            && time.hour < 24
            && time.minute < 60;
        valid.then_some(time)
    }

    pub fn clock(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    pub fn text(&self) -> String {
        let month = t().months.split(' ').nth(usize::from(self.month) - 1);
        let month = month.unwrap_or(texts::UNKNOWN);
        fill(t().date, &[&self.day, &month, &self.clock()])
    }
}

/// The values about the whole period, or about a day (in UTC).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    /// In UTC. `None` if there is nothing in the period.
    pub period: Option<(Time, Time)>,
    pub connected_s: u64,
    pub reconnections: u64,
    pub median_gap_s: Option<u64>,
    pub max_gap_s: Option<u64>,
    pub down_bytes: u64,
    pub up_bytes: u64,
    pub peak_down: u64,
    pub peak_up: u64,
    pub data_packets: u64,
    pub resent_packets: u64,
    pub resent_percent: f64,
    /// Category and count.
    pub errors: Vec<(String, u64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub total: Totals,
    pub days: Vec<Totals>,
}

impl Summary {
    pub fn parse(text: &str) -> Result<Self, String> {
        let value = Value::parse(text).ok_or(t().invalid_report)?;
        if value.get("schema").and_then(Value::as_u32) != Some(SCHEMA) {
            return Err(t().unsupported_version.to_string());
        }
        let summary = || {
            Some(Self {
                total: Totals::from_json(&value)?,
                days: value
                    .get("days")?
                    .as_array()?
                    .iter()
                    .map(Totals::from_json)
                    .collect::<Option<_>>()?,
            })
        };
        summary().ok_or(t().invalid_report.to_string())
    }
}

impl Totals {
    fn from_json(value: &Value) -> Option<Self> {
        let number = |key| value.get(key)?.as_u64();
        let time = |key| Time::parse(value.get(key)?.as_str()?);
        let errors = value.get("errors")?.as_array()?;
        Some(Self {
            period: time("from").zip(time("to")),
            connected_s: number("connected_s")?,
            reconnections: number("reconnections")?,
            median_gap_s: number("median_gap_s"),
            max_gap_s: number("max_gap_s"),
            down_bytes: number("down_bytes")?,
            up_bytes: number("up_bytes")?,
            peak_down: number("peak_down_bytes_per_s")?,
            peak_up: number("peak_up_bytes_per_s")?,
            data_packets: number("data_packets")?,
            resent_packets: number("resent_packets")?,
            resent_percent: value.get("resent_percent")?.as_f64()?,
            errors: errors
                .iter()
                .map(|error| {
                    let category = error.get("category")?.as_str()?.to_string();
                    Some((category, error.get("count")?.as_u64()?))
                })
                .collect::<Option<_>>()?,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::texts::{set_language, Language};

    /// The output of the command line for the journal of its own tests.
    pub fn testdata() -> Summary {
        Summary::parse(include_str!("../../testdata/journal/report.json")).unwrap()
    }

    #[test]
    fn parse_report() {
        let summary = testdata();
        let total = &summary.total;
        let (start, end) = total.period.unwrap();
        assert_eq!("Nov 30, 22:00", start.text());
        assert_eq!(
            (2026, 12, 3, 12, 3),
            (end.year, end.month, end.day, end.hour, end.minute)
        );
        assert_eq!(10_907, total.connected_s);
        assert_eq!(
            (4, Some(25), Some(92)),
            (total.reconnections, total.median_gap_s, total.max_gap_s)
        );
        assert_eq!(
            (1_803_005_510, 20_000_000),
            (total.down_bytes, total.peak_down)
        );
        assert_eq!(
            (20, 100_304, 0.02),
            (
                total.resent_packets,
                total.data_packets,
                total.resent_percent
            )
        );
        assert_eq!(("tunnel".to_string(), 2), total.errors[1]);
        assert_eq!(3, summary.days.len());
        assert_eq!(None, summary.days[1].max_gap_s);
        set_language(Language::Spanish);
        assert_eq!("30 nov, 22:00", start.text());
    }

    #[test]
    fn invalid_reports() {
        for text in ["", "{}", r#"{"schema": 2}"#, r#"{"schema": 1, "days": []}"#] {
            assert!(Summary::parse(text).is_err(), "{}", text);
        }
        for text in [
            "2026-13-01T00:00:00Z",
            "2026-12-01T24:00:00Z",
            "2026-12-01T00:00:00",
            "x",
        ] {
            assert_eq!(None, Time::parse(text), "{}", text);
        }
    }
}
