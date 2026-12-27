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

    #[inline]
    pub fn is_valid(&self) -> bool {
        match *self {
            IpPacket::V4(ref p) => p.is_valid(),
            IpPacket::V6(ref p) => p.is_valid(),
        }
    }

    #[inline]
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
