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

/// Decide which data packets are deliberately not sent to the client, to test the retransmission.
///
/// One packet out of `interval` is lost, whether it is retransmitted or not, so that both a
/// retransmission triggered by duplicate ACKs and one triggered by a timeout (when the
/// retransmitted packet is lost too) are tested.
///
/// However, all the packets following a lost one are sent again (go-back-N), so if their number is
/// a multiple of the interval, the very same packet would be lost on every retransmission, and the
/// connection would be blocked forever. Therefore, the first packet which is not acknowledged may
/// be lost at most once when it is retransmitted: every second retransmission is guaranteed to
/// make progress.
pub struct ForcedLoss {
    // 0 to never lose any packet
    interval: u32,
    // number of packets, including the lost ones
    packets: u32,
    // sequence number of the last retransmitted packet which has been lost while it was the first
    // one not acknowledged
    lost_retransmission: Option<u32>,
}

impl ForcedLoss {
    pub fn new(interval: u32) -> Self {
        Self {
            interval,
            packets: 0,
            lost_retransmission: None,
        }
    }

    /// Indicate whether the next packet must be lost. It must be called exactly once per packet.
    ///
    /// `first_retransmission` indicates whether the packet is a retransmission of the first packet
    /// which is not acknowledged.
    pub fn must_lose(&mut self, sequence_number: u32, first_retransmission: bool) -> bool {
        if self.interval == 0 {
            return false;
        }
        self.packets = self.packets.wrapping_add(1);
        if !self.packets.is_multiple_of(self.interval) {
            return false;
        }
        if first_retransmission {
            if self.lost_retransmission == Some(sequence_number) {
                return false;
            }
            self.lost_retransmission = Some(sequence_number);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Simulate the transmission of packets (one unit of sequence number each) to a client which
    /// keeps the packets received out of order, by a sender which sends again everything not
    /// acknowledged after a loss.
    ///
    /// Return the number of times the window has been sent, or `None` if the packets are never all
    /// received.
    fn simulate(interval: u32, window: usize, count: usize) -> Option<usize> {
        let mut forced_loss = ForcedLoss::new(interval);
        let mut received = vec![false; count];
        let mut acknowledged = 0;
        let mut send_max = 0;
        for round in 1..=4 * count {
            let in_window = received.iter_mut().enumerate();
            for (i, received) in in_window.skip(acknowledged).take(window) {
                let first_retransmission = i == acknowledged && i < send_max;
                if !forced_loss.must_lose(i as u32, first_retransmission) {
                    *received = true;
                }
                send_max = send_max.max(i + 1);
            }
            while acknowledged < count && received[acknowledged] {
                acknowledged += 1;
            }
            if acknowledged == count {
                return Some(round);
            }
        }
        None
    }

    #[test]
    fn no_packet_is_lost_if_disabled() {
        let mut forced_loss = ForcedLoss::new(0);
        assert!((0..1000).all(|i| !forced_loss.must_lose(i, false)));
    }

    #[test]
    fn one_packet_out_of_interval() {
        let mut forced_loss = ForcedLoss::new(7);
        for i in 1..=100u32 {
            assert_eq!(i.is_multiple_of(7), forced_loss.must_lose(i, false));
        }
    }

    #[test]
    fn retransmission_is_lost_at_most_once() {
        let mut forced_loss = ForcedLoss::new(1);
        assert!(forced_loss.must_lose(42, false));
        // the retransmission may be lost too, but only once
        assert!(forced_loss.must_lose(42, true));
        assert!(!forced_loss.must_lose(42, true));
        assert!(!forced_loss.must_lose(42, true));
        // this does not concern the other packets
        assert!(forced_loss.must_lose(43, false));
        assert!(forced_loss.must_lose(43, true));
        assert!(!forced_loss.must_lose(43, true));
    }

    #[test]
    fn no_packet_is_starved() {
        // this window blocked a connection forever: its size is a multiple of the interval
        assert!(simulate(7, 21, 1000).is_some());
        for interval in 1..=32 {
            for window in 1..=70 {
                assert!(
                    simulate(interval, window, 200).is_some(),
                    "interval={}, window={}",
                    interval,
                    window
                );
            }
        }
    }
}
