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

use super::checksum;
use super::ip_header::{IpHeader, IpHeaderData};
use super::ipv4_header::{self, Protocol, IPV4_MIN_HEADER_LENGTH};
use super::ipv4_packet::Ipv4Packet;
use super::ipv6_header::{self, IPV6_HEADER_LENGTH};
use super::ipv6_packet::Ipv6Packet;
use super::transport_header::{TransportHeader, TransportHeaderData};
use std::io;
use std::net::{IpAddr, Ipv4Addr};

/// Maximum length of an IPv4 packet, including its header.
pub const MAX_IPV4_PACKET_LENGTH: usize = 65535;
/// Maximum length of an IPv6 packet: contrary to IPv4, the length field (16 bits) does not include
/// the header.
pub const MAX_IPV6_PACKET_LENGTH: usize = IPV6_HEADER_LENGTH + 65535;
/// Maximum length of a packet of any version.
pub const MAX_PACKET_LENGTH: usize = MAX_IPV6_PACKET_LENGTH;

pub enum IpPacket<'a> {
    V4(Ipv4Packet<'a>),
    V6(Ipv6Packet<'a>),
}

impl<'a> IpPacket<'a> {
    /// Parse a raw packet of any version.
    ///
    /// Return `None` if it is malformed.
    pub fn parse(raw: &'a mut [u8]) -> Option<Self> {
        let version = raw.first().map(|b| b >> 4)?;
        match version {
            4 => Ipv4Packet::parse(raw).map(IpPacket::V4),
            6 => Ipv6Packet::parse(raw).map(IpPacket::V6),
            _ => None,
        }
    }

    pub fn new(
        raw: &'a mut [u8],
        ip_header_data: IpHeaderData,
        transport_header_data: TransportHeaderData,
    ) -> Self {
        match ip_header_data {
            IpHeaderData::V4(data) => {
                IpPacket::V4(Ipv4Packet::new(raw, data, transport_header_data))
            }
            IpHeaderData::V6(data) => {
                IpPacket::V6(Ipv6Packet::new(raw, data, transport_header_data))
            }
        }
    }

    pub fn headers(&self) -> (IpHeader<'_>, Option<TransportHeader<'_>>) {
        match *self {
            IpPacket::V4(ref p) => {
                let (ipv4_header, transport_header) = p.headers();
                (IpHeader::V4(ipv4_header), transport_header)
            }
            IpPacket::V6(ref p) => {
                let (ipv6_header, transport_header) = p.headers();
                (IpHeader::V6(ipv6_header), transport_header)
            }
        }
    }

    pub fn compute_checksums(&mut self) {
        match *self {
            IpPacket::V4(ref mut p) => p.compute_checksums(),
            IpPacket::V6(ref mut p) => p.compute_checksums(),
        }
    }

    /// Indicate whether the packet has been received unaltered: verify the checksums of the IPv4
    /// header, and of the TCP or UDP packet.
    ///
    /// The other protocols are not verified, in particular the fragments (the checksum concerns the
    /// whole packet).
    pub fn has_valid_checksums(&self) -> bool {
        let raw = self.raw();
        let header_length = match *self {
            IpPacket::V4(ref p) => usize::from(p.ipv4_header_data().header_length()),
            IpPacket::V6(_) => IPV6_HEADER_LENGTH,
        };
        if let IpPacket::V4(_) = *self {
            if checksum::fold(checksum::sum(&raw[..header_length])) != 0xFFFF {
                return false;
            }
        }
        let transport = &raw[header_length..];
        let protocol = match self.transport_header_data() {
            Some(TransportHeaderData::Tcp(_)) => 6,
            Some(TransportHeaderData::Udp(_)) => {
                if transport[6..8] == [0, 0] {
                    // no checksum, this is only allowed over IPv4 (RFC 8200, section 8.1)
                    return matches!(*self, IpPacket::V4(_));
                }
                17
            }
            None => return true,
        };
        let sum = checksum::pseudo_header_sum(
            self.source(),
            self.destination(),
            protocol,
            transport.len(),
        ) + checksum::sum(transport);
        checksum::fold(sum) == 0xFFFF
    }

    #[inline]
    pub fn raw(&self) -> &[u8] {
        match *self {
            IpPacket::V4(ref p) => p.raw(),
            IpPacket::V6(ref p) => p.raw(),
        }
    }

    #[inline]
    pub fn length(&self) -> usize {
        match *self {
            IpPacket::V4(ref p) => p.length(),
            IpPacket::V6(ref p) => p.length(),
        }
    }

    #[inline]
    pub fn payload(&self) -> Option<&[u8]> {
        match *self {
            IpPacket::V4(ref p) => p.payload(),
            IpPacket::V6(ref p) => p.payload(),
        }
    }

    #[inline]
    pub fn transport_header(&self) -> Option<TransportHeader<'_>> {
        match *self {
            IpPacket::V4(ref p) => p.transport_header(),
            IpPacket::V6(ref p) => p.transport_header(),
        }
    }

    #[inline]
    pub fn transport_header_data(&self) -> Option<&TransportHeaderData> {
        match *self {
            IpPacket::V4(ref p) => p.transport_header_data(),
            IpPacket::V6(ref p) => p.transport_header_data(),
        }
    }

    #[inline]
    pub fn protocol(&self) -> Protocol {
        match *self {
            IpPacket::V4(ref p) => p.ipv4_header_data().protocol(),
            IpPacket::V6(ref p) => p.ipv6_header_data().protocol(),
        }
    }

    #[inline]
    pub fn source(&self) -> IpAddr {
        match *self {
            IpPacket::V4(ref p) => Ipv4Addr::from(p.ipv4_header_data().source()).into(),
            IpPacket::V6(ref p) => p.ipv6_header_data().source().into(),
        }
    }

    #[inline]
    pub fn destination(&self) -> IpAddr {
        match *self {
            IpPacket::V4(ref p) => Ipv4Addr::from(p.ipv4_header_data().destination()).into(),
            IpPacket::V6(ref p) => p.ipv6_header_data().destination().into(),
        }
    }

    #[cfg(test)]
    pub fn version(&self) -> u8 {
        match *self {
            IpPacket::V4(_) => 4,
            IpPacket::V6(_) => 6,
        }
    }
}

/// Read the total length of the packet of any version stored at the beginning of `raw`.
///
/// Return `None` if there are not enough bytes. It fails if they are not the start of an IP packet.
pub fn peek_length(raw: &[u8]) -> io::Result<Option<usize>> {
    let version = match raw.first() {
        Some(byte) => byte >> 4,
        None => return Ok(None),
    };
    let (length, min_length) = match version {
        4 => (ipv4_header::peek_length(raw), IPV4_MIN_HEADER_LENGTH),
        6 => (ipv6_header::peek_length(raw), IPV6_HEADER_LENGTH),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unsupported IP version: {}", version),
            ));
        }
    };
    match length {
        Some(length) if length < min_length => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Invalid IPv{} packet length: {}", version, length),
        )),
        length => Ok(length),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::tcp_header;

    // Packets sent by the kernel of an Android 15 device to a VPN interface with an MTU of 16384
    // bytes, from fd00::2 to fd00::1

    // SYN with options (MSS, SACK, timestamps, window scale)
    const TCP_SYN: &str = "\
        6004deed00280640fd000000000000000000000000000002fd000000000000000000000000000001\
        b66204d21549061900000000a002ffffa734000002043fc40402080a9d0ef9120000000001030306";
    // datagram containing "hello6\n"
    const UDP: &str = "\
        60073294000f1140fd000000000000000000000000000002fd000000000000000000000000000001\
        b3fb14e9000feede68656c6c6f360a";
    // datagram containing "odd"
    const UDP_ODD_LENGTH: &str = "\
        60071abf000b1140fd000000000000000000000000000002fd000000000000000000000000000001\
        c77a0035000b6abf6f6464";

    fn decode(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Every altered byte must be detected.
    #[test]
    fn verify_checksums() {
        // a TCP packet from 10.0.0.2 to 10.0.2.2, containing "hello"
        let mut ipv4_packet = decode(
            "4500002d00004000400600000a0000020a000202\
             9c40005000000001000000025018ffff0000000068656c6c6f",
        );
        IpPacket::parse(&mut ipv4_packet)
            .unwrap()
            .compute_checksums();
        for mut raw in [
            decode(TCP_SYN),
            decode(UDP),
            decode(UDP_ODD_LENGTH),
            ipv4_packet,
        ] {
            assert!(IpPacket::parse(&mut raw).unwrap().has_valid_checksums());
            for i in 0..raw.len() {
                // ignored by the checksums of IPv6: traffic class, flow label and hop limit
                if raw[0] >> 4 == 6 && (i < 4 || i == 7) {
                    continue;
                }
                raw[i] ^= 0x10;
                if let Some(packet) = IpPacket::parse(&mut raw) {
                    let is_supported = packet.transport_header_data().is_some();
                    assert!(!is_supported || !packet.has_valid_checksums(), "byte {i}");
                }
                raw[i] ^= 0x10;
            }
        }
    }

    #[test]
    fn udp_without_checksum() {
        // it is optional over IPv4 only
        let mut raw = decode(UDP);
        raw[46..48].fill(0);
        assert!(!IpPacket::parse(&mut raw).unwrap().has_valid_checksums());

        let mut raw = decode("4500001e00004000401100000a0000020a0002029c400050000a00006869");
        let mut packet = IpPacket::parse(&mut raw).unwrap();
        // the relay server does not compute the checksum of UDP over IPv4
        packet.compute_checksums();
        assert_eq!([0, 0], packet.raw()[26..28]);
        assert!(packet.has_valid_checksums());
    }

    #[test]
    fn checksums_of_real_ipv6_packets() {
        // offset of the checksum in the transport header
        for (hex, checksum_offset) in [(TCP_SYN, 16), (UDP, 6), (UDP_ODD_LENGTH, 6)] {
            let expected = decode(hex);
            let mut raw = expected.clone();
            raw[40 + checksum_offset] ^= 0x5a;
            raw[40 + checksum_offset + 1] ^= 0xa5;
            let mut packet = IpPacket::parse(&mut raw).unwrap();
            packet.compute_checksums();
            assert_eq!(expected, packet.raw());
        }
    }

    #[test]
    fn parse_real_ipv6_packets() {
        let mut raw = decode(TCP_SYN);
        let packet = IpPacket::parse(&mut raw).unwrap();
        assert_eq!(6, packet.version());
        assert_eq!(80, packet.length());
        assert_eq!("fd00::2", packet.source().to_string());
        assert_eq!("fd00::1", packet.destination().to_string());
        assert_eq!(Protocol::Tcp, packet.protocol());
        assert!(packet.payload().unwrap().is_empty());
        match packet.transport_header() {
            Some(TransportHeader::Tcp(tcp_header)) => {
                assert!(tcp_header.is_syn());
                assert_eq!(1234, tcp_header.destination_port());
                assert_eq!(40, tcp_header.header_length());
                assert_eq!(Some(6), tcp_header::parse_window_shift(tcp_header.raw()));
            }
            _ => panic!("Not a TCP packet"),
        }

        let mut raw = decode(UDP);
        let packet = IpPacket::parse(&mut raw).unwrap();
        assert_eq!(Protocol::Udp, packet.protocol());
        assert_eq!(b"hello6\n", packet.payload().unwrap());
    }

    #[test]
    fn length_of_any_version() {
        assert_eq!(None, peek_length(&[]).unwrap());
        assert_eq!(None, peek_length(&[0x45, 0, 0]).unwrap());
        assert_eq!(None, peek_length(&[0x60, 0, 0, 0, 0]).unwrap());
        assert_eq!(Some(20), peek_length(&[0x45, 0, 0, 20]).unwrap());
        assert_eq!(Some(40), peek_length(&[0x60, 0, 0, 0, 0, 0]).unwrap());
        assert!(peek_length(&[0x45, 0, 0, 19]).is_err());
        assert!(peek_length(&[0x50]).is_err());
    }
}
