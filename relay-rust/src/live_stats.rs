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

//! Print the counters every second on the standard output, only if this is requested, for a program
//! which displays them.
//!
//! The format is documented in `DEVELOP.md`. The counters are read by a separate thread, so the relay
//! server does not even know that they are printed.

use crate::relay::stats::Snapshot;
use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

/// Version of the format: it must be incremented if a key is removed, or if its meaning changes (but
/// not if a key is added).
const SCHEMA: u64 = 1;
const INTERVAL: Duration = Duration::from_secs(1);

/// Start to print the counters, until the end of the program or until nobody reads them anymore.
pub fn start() -> io::Result<()> {
    let start = Instant::now();
    let print = move || loop {
        let line = to_line(start.elapsed(), &Snapshot::take());
        // contrary to println!(), do not panic if the output is closed
        let mut stdout = io::stdout().lock();
        if stdout
            .write_all(line.as_bytes())
            .and_then(|_| stdout.flush())
            .is_err()
        {
            return;
        }
        drop(stdout);
        thread::sleep(INTERVAL);
    };
    thread::Builder::new()
        .name("live-stats".to_string())
        .spawn(print)?;
    Ok(())
}

fn to_line(uptime: Duration, snapshot: &Snapshot) -> String {
    format!(
        "{{\"e\":\"stats\",\"schema\":{},\"uptime_ms\":{},\"down_bytes\":{},\"down_packets\":{},\
         \"up_bytes\":{},\"up_packets\":{},\"clients\":{},\"tcp_active\":{},\"udp_active\":{}}}\n",
        SCHEMA,
        uptime.as_millis(),
        snapshot.down_bytes,
        snapshot.down_packets,
        snapshot.up_bytes,
        snapshot.up_packets,
        snapshot.clients(),
        snapshot.tcp_active(),
        snapshot.udp_active(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_line() {
        let snapshot = Snapshot {
            down_bytes: 5_000_000_000,
            down_packets: 4,
            up_bytes: 300,
            up_packets: 2,
            clients_connected: 3,
            clients_disconnected: 1,
            tcp_opened: 9,
            tcp_closed: 4,
            udp_opened: 1,
            ..Snapshot::default()
        };
        assert_eq!(
            "{\"e\":\"stats\",\"schema\":1,\"uptime_ms\":61005,\"down_bytes\":5000000000,\
             \"down_packets\":4,\"up_bytes\":300,\"up_packets\":2,\"clients\":2,\"tcp_active\":5,\
             \"udp_active\":1}\n",
            to_line(Duration::from_millis(61005), &snapshot)
        );
    }
}
