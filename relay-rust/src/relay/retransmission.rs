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

use std::collections::VecDeque;

/// Maximum number of ranges reported by the client which are stored. The next ones are ignored, so
/// their data may be sent again needlessly.
const MAX_SACKED_RANGES: usize = 64;

/// Number of duplicate ACKs indicating that a packet has been lost (RFC 5681), if the client does
/// not report what it received.
const DUP_ACKS_THRESHOLD: u8 = 3;

/// Range of sequence numbers (the end is excluded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: u32,
    pub end: u32,
}

/// Data sent again, not acknowledged yet.
struct Resent {
    range: Range,
    // end of all the data sent at that time
    sent_end: u32,
}

/// Decide which data must be sent again to the client.
///
/// The client reports the data received after a missing packet (SACK, RFC 2018). The tunnel is a
/// TCP connection, so the packets are neither lost nor reordered before they reach the device.
/// Therefore, if some data have been received, then everything sent before them and not received is
/// lost: there is no need to wait for several duplicate ACKs. This also applies to the data which
/// have already been sent again. Everything else is considered as still in transit, and must not be
/// sent again: the client replies to the data it already has by duplicate ACKs, which must not be
/// mistaken for a new loss.
///
/// If the client does not support SACK, only the first missing packet is known: it is sent again
/// after 3 duplicate ACKs or a timeout. For the same reason as above, once it is acknowledged, if
/// something sent before it is not, then the next packet is missing too (like NewReno, RFC 6582).
///
/// The sequence numbers wrap around, so they are always compared relatively to `acked`.
#[derive(Default)]
pub struct Retransmission {
    // the client supports SACK
    sack: bool,
    // everything before is acknowledged
    acked: u32,
    // end of all the data sent
    sent_end: u32,
    // ranges received by the client after a missing packet, sorted and disjoint
    sacked: Vec<Range>,
    // everything not received before this sequence number is lost, even if nothing sent after it has
    // been received
    lost_end: u32,
    // the data currently sent again, in the order of their transmission
    resent: VecDeque<Resent>,
    dup_acks: u8,
    // end of the data sent when some of them were sent again for the last time without knowing what
    // the client received. Until then, the duplicate ACKs do not indicate a new loss.
    recover: Option<u32>,
    // the first missing packet is sent again on every acknowledgement, until `recover`
    first_only: bool,
    // `recover` follows a timeout, so the client may have received the data sent again twice
    after_timeout: bool,
    // number of consecutive timeouts
    timeouts: u32,
}

impl Retransmission {
    /// `sequence_number` is the one of the first byte. `sack` indicates whether the client supports
    /// SACK.
    pub fn new(sequence_number: u32, sack: bool) -> Self {
        Self {
            sack,
            acked: sequence_number,
            sent_end: sequence_number,
            lost_end: sequence_number,
            ..Self::default()
        }
    }

    fn offset(&self, sequence_number: u32) -> u32 {
        sequence_number.wrapping_sub(self.acked)
    }

    fn contains(&self, outer: &Range, inner: &Range) -> bool {
        self.offset(outer.start) <= self.offset(inner.start)
            && self.offset(inner.end) <= self.offset(outer.end)
    }

    /// `end` is the sequence number following the new data sent.
    pub fn on_sent(&mut self, end: u32) {
        self.sent_end = end;
    }

    pub fn on_resent(&mut self, range: Range) {
        self.resent.push_back(Resent {
            range,
            sent_end: self.sent_end,
        });
        if self.first_only {
            self.recover = Some(self.sent_end);
        }
    }

    /// Handle an acknowledgement, which must not be after the data sent.
    ///
    /// `sacked` contains the ranges reported by the client. `duplicate_candidate` must be false if
    /// the packet may not be considered as a duplicate ACK. `max_length` is the maximum length of a
    /// packet.
    ///
    /// Return whether the client received something new.
    pub fn on_ack(
        &mut self,
        ack: u32,
        sacked: &[Range],
        duplicate_candidate: bool,
        max_length: u32,
    ) -> bool {
        let advanced = ack != self.acked;
        if advanced {
            self.advance(ack);
        }
        let mut progress = advanced;
        for range in sacked {
            progress |= self.add_sacked(*range);
        }
        if progress {
            self.timeouts = 0;
            self.detect_lost_retransmissions();
        }
        if advanced {
            self.dup_acks = 0;
        }

        if !self.sacked.is_empty() {
            // the lost data are known
            self.first_only = false;
        } else if advanced && self.first_only {
            // partial acknowledgement: the next packet is missing too
            self.lose_first(max_length);
        } else if !advanced && duplicate_candidate && ack != self.sent_end {
            self.dup_acks = self.dup_acks.saturating_add(1);
            if self.dup_acks == DUP_ACKS_THRESHOLD && self.recover.is_none() {
                self.recover = Some(self.sent_end);
                self.first_only = true;
                self.after_timeout = false;
                self.lose_first(max_length);
            }
        }
        progress
    }

    /// Nothing has been acknowledged for too long: everything not received is considered as lost.
    ///
    /// Without SACK, only the first packet is sent again: its acknowledgement will tell which one is
    /// the next missing one.
    pub fn on_timeout(&mut self, max_length: u32) {
        self.timeouts += 1;
        if self.timeouts > 1 {
            // the client is allowed to discard the data it reported (RFC 2018, section 8)
            self.sacked.clear();
        }
        self.dup_acks = 0;
        self.recover = Some(self.sent_end);
        self.after_timeout = true;
        self.first_only = !self.sack;
        if self.sack {
            self.resent.clear();
            self.lost_end = self.sent_end;
        } else {
            self.lose_first(max_length);
        }
    }

    /// Indicate whether the lost data at this sequence number are sent again because of a timeout
    /// (and not because of what the client reported).
    ///
    /// It must be called before `on_resent()`.
    pub fn is_after_timeout(&self, sequence_number: u32) -> bool {
        // everything sent before the timeout is sent again until `recover`
        self.after_timeout
            && self
                .recover
                .is_some_and(|recover| self.offset(sequence_number) < self.offset(recover))
    }

    /// Return the next data to send again, at most `max_length` bytes.
    pub fn next_lost(&self, max_length: u32) -> Option<Range> {
        let highest_sacked = self.sacked.last().map_or(0, |range| self.offset(range.end));
        let limit = highest_sacked.max(self.offset(self.lost_end));
        let mut start = 0;
        while start < limit {
            let mut end = limit.min(start.saturating_add(max_length));
            let mut covered_end = None;
            let resent = self.resent.iter().map(|resent| &resent.range);
            for range in self.sacked.iter().chain(resent) {
                let (range_start, range_end) = (self.offset(range.start), self.offset(range.end));
                if range_start > start {
                    end = end.min(range_start);
                } else if range_end > start {
                    covered_end = Some(range_end);
                    break;
                }
            }
            match covered_end {
                Some(covered_end) => start = covered_end,
                None => {
                    return Some(Range {
                        start: self.acked.wrapping_add(start),
                        end: self.acked.wrapping_add(end),
                    });
                }
            }
        }
        None
    }

    fn lose_first(&mut self, max_length: u32) {
        let length = max_length.min(self.offset(self.sent_end));
        self.lost_end = self.acked.wrapping_add(length);
        self.resent.clear();
    }

    fn advance(&mut self, ack: u32) {
        let length = self.offset(ack);
        // the offsets below are relative to the previous acknowledgement
        let acked = self.acked;
        let offset = |sequence_number: u32| sequence_number.wrapping_sub(acked);
        let trim = |range: &mut Range| {
            if offset(range.start) < length {
                range.start = ack;
            }
        };
        self.sacked.retain(|range| offset(range.end) > length);
        self.sacked.iter_mut().for_each(trim);
        // the data sent again before the last ones received are either received or lost
        let resent = &self.resent;
        let last_received = resent.iter().rposition(|r| offset(r.range.end) <= length);
        self.resent.drain(..last_received.map_or(0, |i| i + 1));
        self.resent.iter_mut().for_each(|r| trim(&mut r.range));
        if offset(self.lost_end) < length {
            self.lost_end = ack;
        }
        if let Some(recover) = self.recover {
            if offset(recover) <= length {
                self.first_only = false;
                // after a timeout, the client may still reply to data it already had
                if offset(recover) < length || !self.after_timeout {
                    self.recover = None;
                }
            }
        }
        self.acked = ack;
    }

    /// Return whether the range contains something new.
    fn add_sacked(&mut self, range: Range) -> bool {
        let (start, end) = (self.offset(range.start), self.offset(range.end));
        if start == 0 || start >= end || end > self.offset(self.sent_end) {
            // invalid, or already acknowledged (RFC 2883)
            return false;
        }
        if self.sacked.iter().any(|other| self.contains(other, &range)) {
            return false;
        }
        // merge it with the ranges it touches
        let mut merged = range;
        let mut ranges = Vec::with_capacity(self.sacked.len() + 1);
        for &other in &self.sacked {
            if self.offset(other.end) < start || self.offset(other.start) > end {
                ranges.push(other);
            } else {
                if self.offset(other.start) < self.offset(merged.start) {
                    merged.start = other.start;
                }
                if self.offset(other.end) > self.offset(merged.end) {
                    merged.end = other.end;
                }
            }
        }
        if ranges.len() >= MAX_SACKED_RANGES {
            return false;
        }
        let merged_start = self.offset(merged.start);
        let index = ranges.partition_point(|other| self.offset(other.start) < merged_start);
        ranges.insert(index, merged);
        self.sacked = ranges;
        true
    }

    /// Forget the data sent again which are received or lost, so that the latter are sent again.
    fn detect_lost_retransmissions(&mut self) {
        let Some(highest_sacked) = self.sacked.last().map(|range| self.offset(range.end)) else {
            return;
        };
        let is_received = |resent: &Resent| {
            let range = &resent.range;
            self.sacked
                .iter()
                .any(|sacked| self.contains(sacked, range))
        };
        // some data sent after these ones have been received
        let is_overtaken = |resent: &Resent| self.offset(resent.sent_end) < highest_sacked;
        let last = self
            .resent
            .iter()
            .rposition(|resent| is_received(resent) || is_overtaken(resent));
        self.resent.drain(..last.map_or(0, |i| i + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: u32 = 100;
    // the sequence numbers wrap around during the tests
    const START: u32 = 0u32.wrapping_sub(5 * LENGTH);

    fn packets(first: u32, end: u32) -> Range {
        Range {
            start: START.wrapping_add(first * LENGTH),
            end: START.wrapping_add(end * LENGTH),
        }
    }

    fn sent(count: u32) -> Retransmission {
        sent_to(count, true)
    }

    fn sent_to(count: u32, sack: bool) -> Retransmission {
        let mut retransmission = Retransmission::new(START, sack);
        retransmission.on_sent(packets(0, count).end);
        retransmission
    }

    fn ack(retransmission: &mut Retransmission, packet: u32, sacked: &[Range]) -> bool {
        retransmission.on_ack(packets(0, packet).end, sacked, true, LENGTH)
    }

    /// Send again everything lost.
    fn resend(retransmission: &mut Retransmission) -> Vec<Range> {
        let mut ranges = Vec::new();
        while let Some(range) = retransmission.next_lost(LENGTH) {
            retransmission.on_resent(range);
            ranges.push(range);
        }
        ranges
    }

    #[test]
    fn only_missing_packets_are_sent_again() {
        let mut retransmission = sent(20);
        assert!(resend(&mut retransmission).is_empty());
        assert!(ack(&mut retransmission, 2, &[packets(3, 4)]));
        assert_eq!([packets(2, 3)], resend(&mut retransmission)[..]);
        assert!(ack(&mut retransmission, 2, &[packets(3, 5)]));
        assert!(resend(&mut retransmission).is_empty());
        // two consecutive packets are missing
        assert!(ack(&mut retransmission, 2, &[packets(7, 8), packets(3, 5)]));
        assert_eq!(
            [packets(5, 6), packets(6, 7)],
            resend(&mut retransmission)[..]
        );
        assert!(ack(&mut retransmission, 5, &[packets(7, 20)]));
        assert!(ack(&mut retransmission, 20, &[]));
        assert!(resend(&mut retransmission).is_empty());
    }

    #[test]
    fn lost_retransmission_is_sent_again() {
        // detected thanks to new data
        let mut retransmission = sent(10);
        ack(&mut retransmission, 2, &[packets(3, 10)]);
        assert_eq!([packets(2, 3)], resend(&mut retransmission)[..]);
        retransmission.on_sent(packets(0, 11).end);
        ack(&mut retransmission, 2, &[packets(3, 11)]);
        assert_eq!([packets(2, 3)], resend(&mut retransmission)[..]);

        // detected thanks to another retransmission
        let mut retransmission = sent(10);
        ack(&mut retransmission, 2, &[packets(5, 10), packets(3, 4)]);
        assert_eq!(2, resend(&mut retransmission).len());
        ack(&mut retransmission, 2, &[packets(3, 10)]);
        assert_eq!([packets(2, 3)], resend(&mut retransmission)[..]);
    }

    #[test]
    fn duplicate_acks_without_sack() {
        let mut retransmission = sent_to(10, false);
        for _ in 0..2 {
            assert!(!ack(&mut retransmission, 0, &[]));
            assert!(resend(&mut retransmission).is_empty());
        }
        ack(&mut retransmission, 0, &[]);
        assert_eq!([packets(0, 1)], resend(&mut retransmission)[..]);
        for _ in 0..10 {
            ack(&mut retransmission, 0, &[]);
            assert!(resend(&mut retransmission).is_empty());
        }
        // another packet is missing
        assert!(ack(&mut retransmission, 4, &[]));
        assert_eq!([packets(4, 5)], resend(&mut retransmission)[..]);
        assert!(ack(&mut retransmission, 10, &[]));
        assert!(resend(&mut retransmission).is_empty());
    }

    #[test]
    fn loss_just_after_a_recovery_without_sack() {
        let mut retransmission = sent_to(10, false);
        for _ in 0..3 {
            ack(&mut retransmission, 0, &[]);
        }
        assert_eq!([packets(0, 1)], resend(&mut retransmission)[..]);
        ack(&mut retransmission, 10, &[]);
        // the first packet sent after the recovery is lost
        retransmission.on_sent(packets(0, 20).end);
        for _ in 0..3 {
            ack(&mut retransmission, 10, &[]);
        }
        assert_eq!([packets(10, 11)], resend(&mut retransmission)[..]);
    }

    #[test]
    fn duplicate_acks_after_timeout() {
        let mut retransmission = sent(10);
        retransmission.on_timeout(LENGTH);
        assert_eq!(10, resend(&mut retransmission).len());
        // the client had received everything except the first packet: it replies to the other ones
        // by duplicate ACKs, while new packets are in transit
        ack(&mut retransmission, 10, &[]);
        retransmission.on_sent(packets(0, 20).end);
        for _ in 0..9 {
            ack(&mut retransmission, 10, &[packets(3, 4)]);
            ack(&mut retransmission, 10, &[]);
            assert!(resend(&mut retransmission).is_empty());
        }
    }

    #[test]
    fn timeout() {
        let mut retransmission = sent(4);
        ack(&mut retransmission, 0, &[packets(1, 2)]);
        assert_eq!([packets(0, 1)], resend(&mut retransmission)[..]);
        retransmission.on_timeout(LENGTH);
        let expected = [packets(0, 1), packets(2, 3), packets(3, 4)];
        assert_eq!(expected, resend(&mut retransmission)[..]);
        // the client may have discarded the data received out of order
        retransmission.on_timeout(LENGTH);
        assert_eq!(4, resend(&mut retransmission).len());
    }

    #[test]
    fn cause_of_retransmission() {
        for sack in [true, false] {
            let mut retransmission = sent_to(10, sack);
            for _ in 0..3 {
                let sacked = [packets(1, 2)];
                ack(&mut retransmission, 0, if sack { &sacked } else { &[] });
            }
            assert!(!retransmission.is_after_timeout(packets(0, 1).start));
            assert_eq!([packets(0, 1)], resend(&mut retransmission)[..]);

            retransmission.on_timeout(LENGTH);
            let range = retransmission.next_lost(LENGTH).unwrap();
            assert!(retransmission.is_after_timeout(range.start));
            resend(&mut retransmission);

            // the packets sent after the recovery are not concerned by this timeout
            ack(&mut retransmission, 10, &[]);
            retransmission.on_sent(packets(0, 20).end);
            assert!(!retransmission.is_after_timeout(packets(10, 11).start));
        }
    }

    #[test]
    fn invalid_ranges_are_ignored() {
        let mut retransmission = sent(10);
        ack(&mut retransmission, 4, &[]);
        let invalid = [
            packets(2, 3),
            packets(3, 5),
            packets(4, 6),
            packets(6, 6),
            packets(7, 6),
            packets(8, 11),
        ];
        assert!(!ack(&mut retransmission, 4, &invalid));
        assert!(resend(&mut retransmission).is_empty());
    }

    #[test]
    fn number_of_ranges_is_limited() {
        let mut retransmission = sent(1000);
        for i in 0..400 {
            ack(&mut retransmission, 0, &[packets(2 * i + 1, 2 * i + 2)]);
        }
        assert_eq!(MAX_SACKED_RANGES, retransmission.sacked.len());
        ack(&mut retransmission, 1000, &[]);
        assert!(retransmission.sacked.is_empty());
    }

    /// Transfer packets through a link which loses some of them randomly, to a client which keeps
    /// the packets received out of order.
    ///
    /// Return the number of lost packets, retransmitted packets and timeouts.
    fn simulate_random(seed: u32, loss_percent: u32, sack: bool) -> (u32, u32, u32) {
        let mut random = seed;
        simulate(sack, |_| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 16) % 100 < loss_percent
        })
    }

    /// `is_lost` is called for every packet, with the number of packets sent before.
    fn simulate<F: FnMut(u32) -> bool>(sack: bool, mut is_lost: F) -> (u32, u32, u32) {
        const COUNT: u32 = 500;
        const WINDOW: u32 = 64;
        const DELAY: usize = 20;
        let mut retransmission = Retransmission::new(START, sack);
        let (mut next, mut acked) = (0, 0);
        let mut received = vec![false; COUNT as usize];
        let mut link = VecDeque::from(vec![None; DELAY]);
        let (mut lost, mut resent, mut timeouts, mut idle) = (0, 0, 0, 0);
        while acked < COUNT {
            // at most one packet is sent and one is received per iteration
            let packet = if let Some(range) = retransmission.next_lost(LENGTH) {
                assert_eq!(LENGTH, range.end.wrapping_sub(range.start));
                retransmission.on_resent(range);
                resent += 1;
                Some(range.start.wrapping_sub(START) / LENGTH)
            } else if next < COUNT.min(acked + WINDOW) {
                next += 1;
                retransmission.on_sent(packets(0, next).end);
                Some(next - 1)
            } else {
                None
            };
            let is_lost = packet.is_some() && is_lost(next + resent - 1);
            lost += u32::from(is_lost);
            link.push_back(packet.filter(|_| !is_lost));
            idle += 1;
            if let Some(packet) = link.pop_front().unwrap() {
                idle = 0;
                received[packet as usize] = true;
                let is_missing = |i: &u32| !received[*i as usize];
                acked = (acked..COUNT).find(is_missing).unwrap_or(COUNT);
                let mut ranges = Vec::new();
                if sack && packet > acked {
                    // only the last range
                    let start = (acked..packet).rev().find(is_missing).unwrap() + 1;
                    let end = (packet..COUNT).find(is_missing).unwrap_or(COUNT);
                    ranges.push(packets(start, end));
                }
                ack(&mut retransmission, acked, &ranges);
            }
            if idle > 2 * DELAY {
                idle = 0;
                timeouts += 1;
                assert!(timeouts < COUNT, "No progress");
                retransmission.on_timeout(LENGTH);
            }
        }
        (lost, resent, timeouts)
    }

    #[test]
    fn random_losses() {
        for seed in 0..20 {
            for loss_percent in [0, 1, 2, 14, 50] {
                let (lost, resent, timeouts) = simulate_random(seed, loss_percent, true);
                assert!(resent >= lost);
                if timeouts == 0 {
                    // nothing is sent again needlessly
                    assert_eq!(lost, resent);
                }
                let (lost, resent, _) = simulate_random(seed, loss_percent, false);
                assert!(resent >= lost);
            }
            let (_, _, timeouts) = simulate_random(seed, 1, true);
            assert!(timeouts <= 2, "{timeouts}");
        }
    }

    /// The number of packets sent again must not make the same one be lost every time.
    #[test]
    fn periodic_losses() {
        for interval in 2..70 {
            for sack in [false, true] {
                let (lost, resent, timeouts) = simulate(sack, |i| i % interval == interval - 1);
                assert!(resent >= lost);
                assert!(timeouts <= lost, "{interval}: {timeouts}");
            }
        }
    }
}
