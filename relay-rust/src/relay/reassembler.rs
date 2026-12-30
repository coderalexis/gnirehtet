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

//! Reassembly of the fragmented IP packets (RFC 791 and RFC 8200, section 4.5).

use log::*;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use super::checksum;
use super::ip_packet::MAX_IPV4_PACKET_LENGTH;
use super::ipv6_header::IPV6_HEADER_LENGTH;
use super::stats::COUNTERS;

const TAG: &str = "Reassembler";

const MORE_FRAGMENTS: u16 = 0x2000;
const OFFSET_MASK: u16 = 0x1FFF;
const IPV6_FRAGMENT: u8 = 44;
const IPV6_FRAGMENT_HEADER_LENGTH: usize = 8;

/// Maximum number of incomplete packets, to limit the memory (at most 64 KiB each).
const MAX_PACKETS: usize = 16;
/// Delay after which an incomplete packet is dropped.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Identify the packet a fragment belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    V4 {
        source: Ipv4Addr,
        destination: Ipv4Addr,
        protocol: u8,
        id: u16,
    },
    V6 {
        source: Ipv6Addr,
        destination: Ipv6Addr,
        id: u32,
    },
}

pub struct Fragment<'a> {
    key: Key,
    // the IP header, as it must be in the whole packet (except the length and the checksum)
    header: Vec<u8>,
    offset: usize,
    more: bool,
    data: &'a [u8],
}

impl<'a> Fragment<'a> {
    /// Parse a valid IP packet. Return `None` if it is not a fragment.
    pub fn parse(raw: &'a [u8]) -> Option<Self> {
        if raw[0] >> 4 == 4 {
            Self::parse_ipv4(raw)
        } else {
            Self::parse_ipv6(raw)
        }
    }

    fn parse_ipv4(raw: &'a [u8]) -> Option<Self> {
        let flags_and_offset = u16::from_be_bytes([raw[6], raw[7]]);
        let more = flags_and_offset & MORE_FRAGMENTS != 0;
        let offset = usize::from(flags_and_offset & OFFSET_MASK) * 8;
        if !more && offset == 0 {
            return None;
        }
        let header_length = usize::from(raw[0] & 0xF) * 4;
        let (header, data) = raw.split_at(header_length);
        let mut header = header.to_vec();
        header[6..8].fill(0);
        Some(Self {
            key: Key::V4 {
                source: read_array(&raw[12..]).into(),
                destination: read_array(&raw[16..]).into(),
                protocol: raw[9],
                id: u16::from_be_bytes([raw[4], raw[5]]),
            },
            header,
            offset,
            more,
            data,
        })
    }

    fn parse_ipv6(raw: &'a [u8]) -> Option<Self> {
        // the other extension headers are not supported
        if raw[6] != IPV6_FRAGMENT {
            return None;
        }
        let (header, payload) = raw.split_at(IPV6_HEADER_LENGTH);
        let (fragment_header, data) = payload.split_at_checked(IPV6_FRAGMENT_HEADER_LENGTH)?;
        let mut header = header.to_vec();
        header[6] = fragment_header[0]; // next header
        let offset_and_more = u16::from_be_bytes([fragment_header[2], fragment_header[3]]);
        Some(Self {
            key: Key::V6 {
                source: read_array(&raw[8..]).into(),
                destination: read_array(&raw[24..]).into(),
                id: u32::from_be_bytes(read_array(&fragment_header[4..])),
            },
            header,
            offset: usize::from(offset_and_more & !7),
            more: offset_and_more & 1 != 0,
            data,
        })
    }

    fn end(&self) -> usize {
        self.offset + self.data.len()
    }

    fn is_valid(&self) -> bool {
        // only the length of the last one may be anything
        let is_length_valid =
            !self.data.is_empty() && (!self.more || self.data.len().is_multiple_of(8));
        is_length_valid && self.end() <= self.max_data_length()
    }

    fn max_data_length(&self) -> usize {
        match self.key {
            Key::V4 { .. } => MAX_IPV4_PACKET_LENGTH - self.header.len(),
            Key::V6 { .. } => usize::from(u16::MAX),
        }
    }
}

fn read_array<const N: usize>(raw: &[u8]) -> [u8; N] {
    let mut array = [0; N];
    array.copy_from_slice(&raw[..N]);
    array
}

struct IncompletePacket {
    key: Key,
    created: Instant,
    // header of the first fragment
    header: Option<Vec<u8>>,
    data: Vec<u8>,
    // disjoint ranges of data received, in order
    ranges: Vec<(usize, usize)>,
    received: usize,
    // known once the last fragment is received
    length: Option<usize>,
}

impl IncompletePacket {
    fn new(key: Key, now: Instant) -> Self {
        Self {
            key,
            created: now,
            header: None,
            data: Vec::new(),
            ranges: Vec::new(),
            received: 0,
            length: None,
        }
    }

    /// Return false if the fragment is not consistent with the previous ones.
    fn add(&mut self, fragment: Fragment) -> bool {
        let (start, end) = (fragment.offset, fragment.end());
        let index = self.ranges.partition_point(|range| range.0 < start);
        if self.ranges.get(index) == Some(&(start, end)) {
            // the same one received twice
            return true;
        }
        let overlaps_previous = index > 0 && self.ranges[index - 1].1 > start;
        let overlaps_next = self.ranges.get(index).is_some_and(|range| range.0 < end);
        if overlaps_previous || overlaps_next {
            // the packet must be dropped (RFC 5722)
            return false;
        }
        if !fragment.more {
            if self.length.is_some() || self.data.len() > end {
                return false;
            }
            self.length = Some(end);
        } else if self.length.is_some_and(|length| end > length) {
            return false;
        }
        if start == 0 {
            self.header = Some(fragment.header);
        }
        if self.data.len() < end {
            self.data.resize(end, 0);
        }
        self.data[start..end].copy_from_slice(fragment.data);
        self.ranges.insert(index, (start, end));
        self.received += end - start;
        true
    }

    fn is_complete(&self) -> bool {
        // the ranges are disjoint
        self.length == Some(self.received)
    }

    /// Return `None` if the packet is too long. `Fragment::is_valid()` is not sufficient over IPv4: the
    /// header of the first fragment may contain more options than the one of the others.
    fn into_packet(self) -> Option<Vec<u8>> {
        let mut raw = self.header.expect("The first fragment is missing");
        let header_length = raw.len();
        raw.extend(self.data);
        match self.key {
            Key::V4 { .. } => {
                let length = u16::try_from(raw.len()).ok()?;
                raw[2..4].copy_from_slice(&length.to_be_bytes());
                raw[10..12].fill(0);
                let checksum = !checksum::fold(checksum::sum(&raw[..header_length]));
                raw[10..12].copy_from_slice(&checksum.to_be_bytes());
            }
            Key::V6 { .. } => {
                let length = u16::try_from(raw.len() - header_length).ok()?;
                raw[4..6].copy_from_slice(&length.to_be_bytes());
            }
        }
        Some(raw)
    }
}

/// Store the fragments received from a client, until their packets are complete.
#[derive(Default)]
pub struct Reassembler {
    // from the oldest to the most recent
    packets: Vec<IncompletePacket>,
}

impl Reassembler {
    /// Add a fragment, and return the whole packet if it is complete.
    pub fn add(&mut self, fragment: Fragment, now: Instant) -> Option<Vec<u8>> {
        self.clean_expired(now);
        if !fragment.is_valid() {
            debug!(target: TAG, "Dropping an invalid fragment of {:?}", fragment.key);
            COUNTERS.ignored.increment();
            return None;
        }
        let key = fragment.key;
        let index = match self.packets.iter().position(|packet| packet.key == key) {
            Some(index) => index,
            None => {
                if self.packets.len() == MAX_PACKETS {
                    debug!(target: TAG, "Too many incomplete packets, dropping the oldest");
                    self.packets.remove(0);
                }
                self.packets.push(IncompletePacket::new(key, now));
                self.packets.len() - 1
            }
        };
        if !self.packets[index].add(fragment) {
            debug!(target: TAG, "Inconsistent fragments, dropping {:?}", key);
            COUNTERS.ignored.increment();
            self.packets.remove(index);
            return None;
        }
        if self.packets[index].is_complete() {
            let packet = self.packets.remove(index).into_packet();
            if packet.is_none() {
                debug!(target: TAG, "Dropping {:?}, which is too long", key);
                COUNTERS.ignored.increment();
            }
            return packet;
        }
        None
    }

    pub fn clean_expired(&mut self, now: Instant) {
        self.packets
            .retain(|packet| now.saturating_duration_since(packet.created) < TIMEOUT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::ip_packet::IpPacket;

    /// Create a valid UDP packet.
    fn create_packet(ipv6: bool, payload_length: usize) -> Vec<u8> {
        let udp_length = 8 + payload_length as u16;
        let mut raw = if ipv6 {
            let mut raw = vec![6 << 4, 0, 0, 0, 0, 0, 17, 64];
            raw[4..6].copy_from_slice(&udp_length.to_be_bytes());
            for last in [2, 1] {
                raw.extend([0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, last]);
            }
            raw
        } else {
            let mut raw = vec![4 << 4 | 5, 0, 0, 0, 0, 0, 0, 0, 64, 17, 0, 0];
            raw[2..4].copy_from_slice(&(20 + udp_length).to_be_bytes());
            raw.extend([10, 0, 0, 2, 10, 0, 2, 2]);
            raw
        };
        raw.extend([0x9c, 0x40, 0, 80]);
        raw.extend(udp_length.to_be_bytes());
        raw.extend([0, 0]);
        raw.extend((0..payload_length).map(|i| ((i * 7) >> 3) as u8));
        IpPacket::parse(&mut raw).unwrap().compute_checksums();
        raw
    }

    /// Create the fragment containing a part of a packet.
    fn fragment(packet: &[u8], id: u8, start: usize, end: usize) -> Vec<u8> {
        let ipv6 = packet[0] >> 4 == 6;
        let (header, data) = packet.split_at(if ipv6 { 40 } else { 20 });
        let more = end < data.len();
        let mut raw = header.to_vec();
        if ipv6 {
            raw[6] = 44;
            raw[4..6].copy_from_slice(&((8 + end - start) as u16).to_be_bytes());
            raw.extend([17, 0]);
            raw.extend((start as u16 | u16::from(more)).to_be_bytes());
            raw.extend([0, 0, 0, id]);
        } else {
            raw[2..4].copy_from_slice(&((20 + end - start) as u16).to_be_bytes());
            raw[5] = id;
            let flags = if more { MORE_FRAGMENTS } else { 0 };
            raw[6..8].copy_from_slice(&((start as u16 / 8) | flags).to_be_bytes());
        }
        raw.extend(&data[start..end]);
        raw
    }

    fn add(reassembler: &mut Reassembler, raw: &[u8], now: Instant) -> Option<Vec<u8>> {
        let fragment = Fragment::parse(raw).expect("Not a fragment");
        reassembler.add(fragment, now)
    }

    #[test]
    fn whole_packets_are_not_fragments() {
        for ipv6 in [false, true] {
            assert!(Fragment::parse(&create_packet(ipv6, 100)).is_none());
        }
        // "don't fragment"
        let mut packet = create_packet(false, 100);
        packet[6] = 0x40;
        assert!(Fragment::parse(&packet).is_none());
    }

    #[test]
    fn any_order() {
        let now = Instant::now();
        // the UDP packets contain 8 bytes of header
        let ranges = [(0, 40), (40, 48), (48, 101)];
        for ipv6 in [false, true] {
            let packet = create_packet(ipv6, 93);
            for order in [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ] {
                let mut reassembler = Reassembler::default();
                let fragments = order.map(|i| fragment(&packet, 0, ranges[i].0, ranges[i].1));
                assert_eq!(None, add(&mut reassembler, &fragments[0], now));
                assert_eq!(None, add(&mut reassembler, &fragments[1], now));
                // twice the same one
                assert_eq!(None, add(&mut reassembler, &fragments[0], now));
                let result = add(&mut reassembler, &fragments[2], now);
                assert_eq!(Some(&packet), result.as_ref());
                assert!(reassembler.packets.is_empty());
            }
        }
    }

    #[test]
    fn interleaved_packets() {
        let now = Instant::now();
        let mut reassembler = Reassembler::default();
        let packets = [create_packet(false, 100), create_packet(true, 100)];
        for id in 0..4 {
            for packet in &packets {
                assert_eq!(
                    None,
                    add(&mut reassembler, &fragment(packet, id, 0, 64), now)
                );
            }
        }
        for id in 0..4 {
            for packet in &packets {
                let mut expected = packet.clone();
                if expected[0] >> 4 == 4 {
                    expected[5] = id;
                    IpPacket::parse(&mut expected).unwrap().compute_checksums();
                }
                let last = fragment(packet, id, 64, 108);
                assert_eq!(Some(expected), add(&mut reassembler, &last, now));
            }
        }
    }

    #[test]
    fn too_long_because_of_the_options() {
        let now = Instant::now();
        // the data would fit after a header without options, but the first fragment has 40 bytes of them
        let packet = create_packet(false, 65515 - 8);
        let mut first = fragment(&packet, 0, 0, 1480);
        first.splice(20..20, [1; 40]);
        first[0] = 4 << 4 | 15;
        let length = first.len() as u16;
        first[2..4].copy_from_slice(&length.to_be_bytes());

        let mut reassembler = Reassembler::default();
        assert_eq!(None, add(&mut reassembler, &first, now));
        let last = fragment(&packet, 0, 1480, 65515);
        assert!(add(&mut reassembler, &last, now).is_none());
        assert!(reassembler.packets.is_empty());
    }

    #[test]
    fn maximum_length() {
        let now = Instant::now();
        for ipv6 in [false, true] {
            // length of the UDP packet, including its header
            let length = if ipv6 { 65535 } else { 65515 };
            let packet = create_packet(ipv6, length - 8);
            let mut reassembler = Reassembler::default();
            let mut result = None;
            for start in (0..length).step_by(1480) {
                assert_eq!(None, result);
                let end = length.min(start + 1480);
                result = add(&mut reassembler, &fragment(&packet, 0, start, end), now);
            }
            assert!(Some(packet) == result);
        }
    }

    #[test]
    fn invalid_fragments() {
        let now = Instant::now();
        for ipv6 in [false, true] {
            let mut reassembler = Reassembler::default();
            let packet = create_packet(ipv6, 65000);
            // the length is not a multiple of 8, or it is empty
            for (start, end) in [(0, 63), (64, 64)] {
                let raw = fragment(&packet, 1, start, end);
                assert_eq!(None, add(&mut reassembler, &raw, now));
            }
            // the end exceeds the maximum length
            let mut raw = fragment(&packet, 1, 0, 1000);
            if ipv6 {
                raw[42..44].copy_from_slice(&0xfff9u16.to_be_bytes());
            } else {
                raw[6..8].copy_from_slice(&0x3fffu16.to_be_bytes());
            }
            assert_eq!(None, add(&mut reassembler, &raw, now));
            assert!(reassembler.packets.is_empty());
        }
    }

    #[test]
    fn overlapping_fragments() {
        let now = Instant::now();
        let packet = create_packet(false, 192);
        for (start, end) in [(0, 72), (56, 64), (64, 136), (56, 200)] {
            let mut reassembler = Reassembler::default();
            add(&mut reassembler, &fragment(&packet, 1, 0, 64), now);
            add(&mut reassembler, &fragment(&packet, 1, 128, 192), now);
            assert_eq!(1, reassembler.packets.len());
            let raw = fragment(&packet, 1, start, end);
            assert_eq!(None, add(&mut reassembler, &raw, now));
            assert!(reassembler.packets.is_empty(), "{start}-{end}");
        }
    }

    #[test]
    fn data_after_the_end() {
        let now = Instant::now();
        let (packet, longer) = (create_packet(false, 92), create_packet(false, 192));
        let end = fragment(&packet, 1, 96, 100);
        let after = fragment(&longer, 1, 104, 112);
        for order in [[&end, &after], [&after, &end]] {
            let mut reassembler = Reassembler::default();
            assert_eq!(None, add(&mut reassembler, order[0], now));
            assert_eq!(1, reassembler.packets.len());
            assert_eq!(None, add(&mut reassembler, order[1], now));
            assert!(reassembler.packets.is_empty());
        }
    }

    #[test]
    fn incomplete_packets_expire() {
        let now = Instant::now();
        let packet = create_packet(true, 100);
        let mut reassembler = Reassembler::default();
        add(&mut reassembler, &fragment(&packet, 1, 0, 64), now);
        let later = now + TIMEOUT;
        assert_eq!(
            None,
            add(&mut reassembler, &fragment(&packet, 1, 64, 108), later)
        );
        reassembler.clean_expired(later + TIMEOUT);
        assert!(reassembler.packets.is_empty());
    }

    #[test]
    fn number_of_incomplete_packets_is_limited() {
        let now = Instant::now();
        let packet = create_packet(true, 100);
        let mut reassembler = Reassembler::default();
        for id in 0..=MAX_PACKETS as u8 {
            add(&mut reassembler, &fragment(&packet, id, 0, 64), now);
        }
        assert_eq!(MAX_PACKETS, reassembler.packets.len());
        // the most recent one is still there
        let last = fragment(&packet, MAX_PACKETS as u8, 64, 108);
        assert_eq!(Some(packet), add(&mut reassembler, &last, now));
    }
}
