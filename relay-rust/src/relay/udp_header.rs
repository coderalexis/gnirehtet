/*
 * Copyright (C) 2017 Genymobile
 * Copyright (C) 2026 David MANZI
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

use super::ipv4_header::Ipv4HeaderData;
use super::ipv6_header::Ipv6HeaderData;
use byteorder::{BigEndian, ByteOrder};
use std::mem;

pub const UDP_HEADER_LENGTH: u8 = 8;

/// Sum the 16-bit big-endian words (if the length is odd, the last byte is considered high-order).
fn sum_bytes(data: &[u8]) -> u32 {
    let (words, last) = data.as_chunks::<2>();
    let sum: u32 = words
        .iter()
        .map(|&word| u32::from(u16::from_be_bytes(word)))
        .sum();
    sum + last.first().map_or(0, |&byte| u32::from(byte) << 8)
}

pub struct UdpHeader<'a> {
    raw: &'a [u8],
    data: &'a UdpHeaderData,
}

pub struct UdpHeaderMut<'a> {
    raw: &'a mut [u8],
    data: &'a mut UdpHeaderData,
}

#[derive(Clone)]
pub struct UdpHeaderData {
    source_port: u16,
    destination_port: u16,
}

#[allow(dead_code)]
impl UdpHeaderData {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() < UDP_HEADER_LENGTH as usize {
            return None;
        }
        Some(Self {
            source_port: BigEndian::read_u16(&raw[0..2]),
            destination_port: BigEndian::read_u16(&raw[2..4]),
        })
    }

    #[inline]
    pub fn bind<'c, 'a: 'c, 'b: 'c>(&'a self, raw: &'b [u8]) -> UdpHeader<'c> {
        UdpHeader::new(raw, self)
    }

    #[inline]
    pub fn bind_mut<'c, 'a: 'c, 'b: 'c>(&'a mut self, raw: &'b mut [u8]) -> UdpHeaderMut<'c> {
        UdpHeaderMut::new(raw, self)
    }

    #[inline]
    pub fn source_port(&self) -> u16 {
        self.source_port
    }

    #[inline]
    pub fn destination_port(&self) -> u16 {
        self.destination_port
    }
}

// shared definition for UdpHeader and UdpHeaderMut
macro_rules! udp_header_common {
    ($name:ident, $raw_type:ty, $data_type:ty) => {
        // for readability, declare structs manually outside the macro
        #[allow(dead_code)]
        impl<'a> $name<'a> {
            pub fn new(raw: $raw_type, data: $data_type) -> Self {
                Self { raw, data }
            }

            #[inline]
            pub fn raw(&self) -> &[u8] {
                self.raw
            }

            #[inline]
            pub fn data(&self) -> &UdpHeaderData {
                self.data
            }

            #[inline]
            pub fn source_port(&self) -> u16 {
                self.data.source_port
            }

            #[inline]
            pub fn destination_port(&self) -> u16 {
                self.data.destination_port
            }
        }
    };
}

udp_header_common!(UdpHeader, &'a [u8], &'a UdpHeaderData);
udp_header_common!(UdpHeaderMut, &'a mut [u8], &'a mut UdpHeaderData);

// additional methods for the mutable version
#[allow(dead_code)]
impl<'a> UdpHeaderMut<'a> {
    #[inline]
    pub fn raw_mut(&mut self) -> &mut [u8] {
        self.raw
    }

    #[inline]
    pub fn data_mut(&mut self) -> &mut UdpHeaderData {
        self.data
    }

    #[inline]
    pub fn set_source_port(&mut self, source_port: u16) {
        self.data.source_port = source_port;
        BigEndian::write_u16(&mut self.raw[0..2], source_port);
    }

    #[inline]
    pub fn set_destination_port(&mut self, destination_port: u16) {
        self.data.destination_port = destination_port;
        BigEndian::write_u16(&mut self.raw[2..4], destination_port);
    }

    pub fn swap_source_and_destination(&mut self) {
        mem::swap(&mut self.data.source_port, &mut self.data.destination_port);
        for i in 0..2 {
            self.raw.swap(i, i + 2);
        }
    }

    #[inline]
    pub fn set_payload_length(&mut self, payload_length: u16) {
        let total_length = u16::from(UDP_HEADER_LENGTH) + payload_length;
        BigEndian::write_u16(&mut self.raw[4..6], total_length);
    }

    #[inline]
    fn set_checksum(&mut self, checksum: u16) {
        BigEndian::write_u16(&mut self.raw[6..8], checksum);
    }

    #[inline]
    pub fn update_checksum(&mut self, _ipv4_header_data: &Ipv4HeaderData, _payload: &[u8]) {
        // disable checksum validation
        self.set_checksum(0);
    }

    /// Contrary to IPv4, the checksum is mandatory over IPv6 (RFC 8200 section 8.1).
    pub fn update_checksum_v6(&mut self, ipv6_header_data: &Ipv6HeaderData, payload: &[u8]) {
        let transport_length = u32::from(UDP_HEADER_LENGTH) + payload.len() as u32;

        // pseudo-header (the length does not exceed 16 bits)
        let mut sum = 17u32; // protocol: UDP = 17
        sum += transport_length;
        sum += sum_bytes(&ipv6_header_data.source().octets());
        sum += sum_bytes(&ipv6_header_data.destination().octets());

        // reset checksum field, so that it can be added with other bytes
        self.set_checksum(0);
        sum += sum_bytes(self.raw);
        sum += sum_bytes(payload);
        while (sum & !0xFFFF) != 0 {
            sum = (sum & 0xFFFF) + (sum >> 16);
        }
        let checksum = !sum as u16;
        // 0 means "no checksum", which is forbidden, so it is represented by its other value in
        // ones' complement
        self.set_checksum(if checksum == 0 { 0xFFFF } else { checksum });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byteorder::{BigEndian, WriteBytesExt};

    fn create_header() -> Vec<u8> {
        let mut raw = Vec::with_capacity(8);
        raw.write_u16::<BigEndian>(1234).unwrap(); // source port
        raw.write_u16::<BigEndian>(5678).unwrap(); // destination port
        raw.write_u16::<BigEndian>(42).unwrap(); // length
        raw.write_u16::<BigEndian>(0).unwrap(); // checksum
        raw
    }

    #[test]
    fn parse_header() {
        let raw = &create_header()[..];
        let data = UdpHeaderData::parse(raw).unwrap();
        assert_eq!(1234, data.source_port());
        assert_eq!(5678, data.destination_port());
    }

    #[test]
    fn edit_header() {
        let raw = &mut create_header()[..];
        let mut header_data = UdpHeaderData::parse(raw).unwrap();
        let mut header = header_data.bind_mut(raw);

        header.set_source_port(1111);
        header.set_destination_port(2222);
        header.set_payload_length(34);
        assert_eq!(1111, header.source_port());
        assert_eq!(2222, header.destination_port());

        {
            let raw = header.raw();
            // assert that the buffer has been modified
            let raw_source_port = BigEndian::read_u16(&raw[0..2]);
            let raw_destination_port = BigEndian::read_u16(&raw[2..4]);
            let raw_total_length = BigEndian::read_u16(&raw[4..6]);
            assert_eq!(1111, raw_source_port);
            assert_eq!(2222, raw_destination_port);
            assert_eq!(34 + 8, raw_total_length);
        }

        header.swap_source_and_destination();

        assert_eq!(2222, header.source_port());
        assert_eq!(1111, header.destination_port());

        let raw = header.raw();
        let raw_source_port = BigEndian::read_u16(&raw[0..2]);
        let raw_destination_port = BigEndian::read_u16(&raw[2..4]);
        assert_eq!(2222, raw_source_port);
        assert_eq!(1111, raw_destination_port);
    }

    #[test]
    fn parse_truncated_header() {
        let raw = create_header();
        for length in 0..raw.len() {
            assert!(UdpHeaderData::parse(&raw[..length]).is_none());
        }
    }

    // Compute the checksum of a UDP packet from [fd00::2]:1234 to
    // [2001:db8:1234:5678:9abc:def0:1357:2468]:53
    fn compute_checksum_v6(payload: &[u8]) -> u16 {
        let mut raw_ipv6 = [0u8; 40];
        raw_ipv6[0] = 6 << 4;
        let mut ipv6_header_data = Ipv6HeaderData::parse(&raw_ipv6).unwrap();
        let mut ipv6_header = ipv6_header_data.bind_mut(&mut raw_ipv6);
        ipv6_header.set_source("fd00::2".parse().unwrap());
        ipv6_header.set_destination("2001:db8:1234:5678:9abc:def0:1357:2468".parse().unwrap());

        // the header contains an invalid checksum, which must be ignored
        let mut raw = [0x04, 0xd2, 0, 53, 0, 0, 0x12, 0x34];
        let mut header_data = UdpHeaderData::parse(&raw).unwrap();
        let mut header = header_data.bind_mut(&mut raw);
        header.set_payload_length(payload.len() as u16);
        header.update_checksum_v6(ipv6_header.data(), payload);
        BigEndian::read_u16(&raw[6..8])
    }

    #[test]
    fn checksum_v6() {
        // the expected values have been computed by another implementation
        assert_eq!(0x7194, compute_checksum_v6(&[0x11, 0x22, 0x33, 0x44]));
        assert_eq!(0x1c92, compute_checksum_v6(&[0x11, 0x22, 0x33, 0x44, 0x55]));
    }

    #[test]
    fn checksum_v6_is_never_zero() {
        // the checksum of this packet is 0, but this value is reserved
        assert_eq!(0xffff, compute_checksum_v6(&[0xb5, 0xfe]));
    }

    #[test]
    fn checksum_v6_maximum_payload() {
        // all the bits set, to check that the sum does not overflow
        let payload = vec![0xffu8; 65535 - 8];
        assert_ne!(0, compute_checksum_v6(&payload));
    }
}
