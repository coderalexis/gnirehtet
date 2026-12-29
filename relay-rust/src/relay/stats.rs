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

//! Counters of what the relay server does, written to the usage journal (see `journal.rs`).
//!
//! They are global and always incremented: this is far cheaper than what they count.

use std::sync::atomic::{AtomicU64, Ordering};

pub struct Counter(AtomicU64);

impl Counter {
    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    #[inline]
    pub fn add(&self, count: u64) {
        self.0.fetch_add(count, Ordering::Relaxed);
    }

    #[inline]
    pub fn increment(&self) {
        self.add(1);
    }

    fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

macro_rules! counters {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        pub struct Counters {
            $($(#[$doc])* pub $name: Counter,)*
        }

        /// The values of the counters at some point, or their increase during some time.
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct Snapshot {
            $(pub $name: u64,)*
        }

        pub static COUNTERS: Counters = Counters {
            $($name: Counter::new(),)*
        };

        impl Snapshot {
            pub fn take() -> Self {
                Self {
                    $($name: COUNTERS.$name.get(),)*
                }
            }

            /// Return what has been counted since a previous snapshot.
            pub fn since(&self, previous: &Self) -> Self {
                Self {
                    $($name: self.$name.wrapping_sub(previous.$name),)*
                }
            }
        }
    };
}

counters! {
    /// IP packets sent to the clients, and their length (including the headers).
    down_packets,
    down_bytes,
    /// IP packets received from the clients, and their length (including the headers).
    up_packets,
    up_bytes,
    clients_connected,
    clients_disconnected,
    /// TCP connections established with their destination.
    tcp_opened,
    /// Same as `tcp_opened`, once they are closed.
    tcp_closed,
    /// TCP connections which could not be established.
    tcp_failed,
    udp_opened,
    udp_closed,
    /// TCP packets containing data sent to the clients, including the retransmitted ones.
    data_packets,
    /// Data packets sent again because the client reported that something is missing.
    resent_fast,
    /// Data packets sent again because the client did not acknowledge anything for too long.
    resent_timeout,
    /// Packets received from the clients having an invalid checksum.
    bad_checksum,
    /// Packets received from the clients which are malformed or not supported.
    ignored,
    /// Packets received from the clients as several fragments.
    reassembled,
    /// Echo requests sent to their destination.
    pings,
    /// Packets not sent to a client because its buffer was full (they are lost, contrary to the TCP
    /// data, which are only deferred).
    buffer_drops,
}

impl Snapshot {
    pub fn clients(&self) -> u64 {
        self.clients_connected
            .saturating_sub(self.clients_disconnected)
    }

    pub fn tcp_active(&self) -> u64 {
        self.tcp_opened.saturating_sub(self.tcp_closed)
    }

    pub fn udp_active(&self) -> u64 {
        self.udp_opened.saturating_sub(self.udp_closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn difference() {
        let previous = Snapshot {
            down_bytes: 100,
            pings: 3,
            clients_connected: 1,
            ..Snapshot::default()
        };
        let snapshot = Snapshot {
            down_bytes: 250,
            pings: 3,
            clients_connected: 3,
            clients_disconnected: 1,
            ..Snapshot::default()
        };
        let expected = Snapshot {
            down_bytes: 150,
            clients_connected: 2,
            clients_disconnected: 1,
            ..Snapshot::default()
        };
        assert_eq!(expected, snapshot.since(&previous));
        assert_eq!(Snapshot::default(), snapshot.since(&snapshot));
        assert_eq!(2, snapshot.clients());
    }

    #[test]
    fn active_connections() {
        let snapshot = Snapshot {
            tcp_opened: 5,
            tcp_closed: 2,
            tcp_failed: 4,
            udp_opened: 7,
            udp_closed: 7,
            ..Snapshot::default()
        };
        assert_eq!(3, snapshot.tcp_active());
        assert_eq!(0, snapshot.udp_active());
    }

    #[test]
    fn counters_are_readable() {
        // the other tests may increment them at the same time
        let previous = Snapshot::take();
        COUNTERS.pings.increment();
        COUNTERS.down_bytes.add(1000);
        let increase = Snapshot::take().since(&previous);
        assert!(increase.pings >= 1);
        assert!(increase.down_bytes >= 1000);
    }
}
