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

use byteorder::{BigEndian, ByteOrder};
use std::mem;

pub struct Ipv4Header<'a> {
    raw: &'a [u8],
    data: &'a Ipv4HeaderData,
}

pub struct Ipv4HeaderMut<'a> {
    raw: &'a mut [u8],
    data: &'a mut Ipv4HeaderData,
}

#[derive(Clone)]
pub struct Ipv4HeaderData {
    _version: u8,
    header_length: u8,
    total_length: u16,
    protocol: Protocol,
    source: u32,
    destination: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Protocol {
    Tcp,
    Udp,
    Other,
}

pub const IPV4_MIN_HEADER_LENGTH: usize = 20;

#[allow(dead_code)]
impl Ipv4HeaderData {
    /// Parse the header of a packet.
    ///
    /// Return `None` if it is malformed (the total length may exceed the available bytes, though).
    pub fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() < IPV4_MIN_HEADER_LENGTH || raw[0] >> 4 != 4 {
            return None;
        }
        let header_length = (raw[0] & 0xf) << 2;
        let total_length = BigEndian::read_u16(&raw[2..4]);
        if usize::from(header_length) < IPV4_MIN_HEADER_LENGTH
            || usize::from(header_length) > raw.len()
            || u16::from(header_length) > total_length
        {
            return None;
        }
        // the "more fragments" flag, and the fragment offset
        let is_fragment = BigEndian::read_u16(&raw[6..8]) & 0x3FFF != 0;
        Some(Self {
            _version: 4,
            header_length,
            total_length,
            protocol: match raw[9] {
                // the fragments are not supported: only the first one has a transport header
                _ if is_fragment => Protocol::Other,
                6 => Protocol::Tcp,
                17 => Protocol::Udp,
                _ => Protocol::Other,
            },
            source: BigEndian::read_u32(&raw[12..16]),
            destination: BigEndian::read_u32(&raw[16..20]),
        })
    }

    pub fn bind<'c, 'a: 'c, 'b: 'c>(&'a self, raw: &'b [u8]) -> Ipv4Header<'c> {
        Ipv4Header::new(raw, self)
    }

    pub fn bind_mut<'c, 'a: 'c, 'b: 'c>(&'a mut self, raw: &'b mut [u8]) -> Ipv4HeaderMut<'c> {
        Ipv4HeaderMut::new(raw, self)
    }

    pub fn header_length(&self) -> u8 {
        self.header_length
    }

    pub fn total_length(&self) -> u16 {
        self.total_length
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    pub fn source(&self) -> u32 {
        self.source
    }

    pub fn destination(&self) -> u32 {
        self.destination
    }
}

/// Read the total length of an IPv4 packet, or `None` if there are not enough bytes.
pub fn peek_length(raw: &[u8]) -> Option<usize> {
    // packet length is 16 bits starting at offset 2
    raw.get(2..4)
        .map(|length| BigEndian::read_u16(length) as usize)
}

// shared definition for Ipv4Header and Ipv4HeaderMut
macro_rules! ipv4_header_common {
    ($name:ident, $raw_type:ty, $data_type:ty) => {
        // for readability, declare structs manually outside the macro
        #[allow(dead_code)]
        impl<'a> $name<'a> {
            pub fn new(raw: $raw_type, data: $data_type) -> Self {
                Self { raw, data }
            }

            pub fn raw(&self) -> &[u8] {
                self.raw
            }

            pub fn data(&self) -> &Ipv4HeaderData {
                self.data
            }

            pub fn header_length(&self) -> u8 {
                self.data.header_length
            }

            pub fn total_length(&self) -> u16 {
                self.data.total_length
            }

            pub fn protocol(&self) -> Protocol {
                self.data.protocol
            }

            pub fn source(&self) -> u32 {
                self.data.source
            }

            pub fn destination(&self) -> u32 {
                self.data.destination
            }
        }
    };
}

ipv4_header_common!(Ipv4Header, &'a [u8], &'a Ipv4HeaderData);
ipv4_header_common!(Ipv4HeaderMut, &'a mut [u8], &'a mut Ipv4HeaderData);

// additional methods for the mutable version
#[allow(dead_code)]
impl<'a> Ipv4HeaderMut<'a> {
    pub fn raw_mut(&mut self) -> &mut [u8] {
        self.raw
    }

    pub fn data_mut(&mut self) -> &mut Ipv4HeaderData {
        self.data
    }

    pub fn set_total_length(&mut self, total_length: u16) {
        self.data.total_length = total_length;
        BigEndian::write_u16(&mut self.raw[2..4], total_length);
    }

    pub fn set_source(&mut self, source: u32) {
        self.data.source = source;
        BigEndian::write_u32(&mut self.raw[12..16], source);
    }

    pub fn set_destination(&mut self, destination: u32) {
        self.data.destination = destination;
        BigEndian::write_u32(&mut self.raw[16..20], destination);
    }

    pub fn swap_source_and_destination(&mut self) {
        mem::swap(&mut self.data.source, &mut self.data.destination);
        for i in 12..16 {
            self.raw.swap(i, i + 4);
        }
    }

    fn checksum(&self) -> u16 {
        BigEndian::read_u16(&self.raw[10..12])
    }

    fn set_checksum(&mut self, checksum: u16) {
        BigEndian::write_u16(&mut self.raw[10..12], checksum);
    }

    pub fn update_checksum(&mut self) {
        let j = self.data.header_length as usize / 2;
        // skip checksum field at 10..12
        let mut sum = (0..5)
            .chain(6..j)
            .map(|i| {
                let range = 2 * i..2 * (i + 1);
                u32::from(BigEndian::read_u16(&self.raw[range]))
            })
            .sum::<u32>();
        while (sum & !0xffff) != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        self.set_checksum(!sum as u16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byteorder::{BigEndian, WriteBytesExt};

    fn create_header() -> Vec<u8> {
        let mut raw: Vec<u8> = Vec::with_capacity(20);
        raw.write_u8(4u8 << 4 | 5).unwrap(); // version_and_ihl
        raw.write_u8(0).unwrap(); //ToS
        raw.write_u16::<BigEndian>(28).unwrap(); // total length
        raw.write_u32::<BigEndian>(0).unwrap(); // id_flags_fragment_offset
        raw.write_u8(0).unwrap(); // TTL
        raw.write_u8(17).unwrap(); // protocol (UDP)
        raw.write_u16::<BigEndian>(0).unwrap(); // checksum
        raw.write_u32::<BigEndian>(0x12345678).unwrap(); // source address
        raw.write_u32::<BigEndian>(0x42424242).unwrap(); // destination address
        raw
    }

    #[test]
    fn parse_header() {
        let raw = &create_header()[..];
        let data = Ipv4HeaderData::parse(raw).unwrap();
        assert_eq!(4, data._version);
        assert_eq!(20, data.header_length);
        assert_eq!(28, data.total_length);
        assert_eq!(Protocol::Udp, data.protocol);
        assert_eq!(0x12345678, data.source);
        assert_eq!(0x42424242, data.destination);
    }

    #[test]
    fn parse_malformed_header() {
        let valid = create_header();
        assert!(Ipv4HeaderData::parse(&valid).is_some());
        for length in 0..valid.len() {
            assert!(Ipv4HeaderData::parse(&valid[..length]).is_none());
        }

        let mut raw = valid.clone();
        raw[0] = 6 << 4 | 5;
        assert!(Ipv4HeaderData::parse(&raw).is_none(), "version");

        let mut raw = valid.clone();
        raw[0] = 4 << 4 | 4;
        assert!(Ipv4HeaderData::parse(&raw).is_none(), "short header");

        let mut raw = valid.clone();
        raw[0] = 4 << 4 | 6;
        assert!(Ipv4HeaderData::parse(&raw).is_none(), "truncated header");

        let mut raw = valid;
        raw[3] = 19;
        assert!(Ipv4HeaderData::parse(&raw).is_none(), "total length");
    }

    #[test]
    fn edit_header() {
        let raw = &mut create_header()[..];
        let mut header_data = Ipv4HeaderData::parse(raw).unwrap();
        let mut header = header_data.bind_mut(raw);

        header.set_source(0x87654321);
        header.set_destination(0x24242424);
        header.set_total_length(42);
        assert_eq!(0x87654321, header.source());
        assert_eq!(0x24242424, header.destination());
        assert_eq!(42, header.total_length());

        // assert that the buffer has been modified
        let raw_source = BigEndian::read_u32(&header.raw[12..16]);
        let raw_destination = BigEndian::read_u32(&header.raw[16..20]);
        let raw_total_length = BigEndian::read_u16(&header.raw[2..4]);
        assert_eq!(0x87654321, raw_source);
        assert_eq!(0x24242424, raw_destination);
        assert_eq!(42, raw_total_length);

        header.swap_source_and_destination();

        assert_eq!(0x24242424, header.source());
        assert_eq!(0x87654321, header.destination());

        let raw_source = BigEndian::read_u32(&header.raw[12..16]);
        let raw_destination = BigEndian::read_u32(&header.raw[16..20]);
        assert_eq!(0x24242424, raw_source);
        assert_eq!(0x87654321, raw_destination);
    }

    #[test]
    fn compute_checksum() {
        let raw = &mut create_header()[..];
        let mut header_data = Ipv4HeaderData::parse(raw).unwrap();
        let mut header = header_data.bind_mut(raw);

        // set a fake checksum value to assert that it is correctly computed
        header.set_checksum(0x79);

        header.update_checksum();

        let mut sum: u32 = ((0x4500 + 0x001C) + 0x0011) + 0x1234 + 0x5678 + 0x4242 + 0x4242;
        while (sum & !0xffff) != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        let sum = !sum as u16;
        assert_eq!(sum, header.checksum());
    }

    #[test]
    fn peek_length_unavailable() {
        assert!(peek_length(&[]).is_none());
        assert!(peek_length(&[0x45, 0, 1]).is_none());
    }

    #[test]
    fn peek_length_available() {
        assert_eq!(Some(0x123), peek_length(&[0x45, 0, 0x01, 0x23]));
        assert_eq!(Some(65535), peek_length(&[0x45, 0, 0xff, 0xff, 0]));
    }
}
