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

use super::binary;
use super::byte_buffer::ByteBuffer;
use super::ip_packet::{peek_length, IpPacket, MAX_PACKET_LENGTH};
use super::stats::COUNTERS;

use log::*;
use std::io;

const TAG: &str = "IpPacketBuffer";

/// Split the stream received from the client into IP packets.
///
/// The stream contains IPv4 and IPv6 packets without any delimiter: the length of every packet is
/// read from its header. As a consequence:
///  - if the version or the length is invalid, then there is no way to know where the next packet
///    starts. Searching for something which looks like a header is not an option: it could be a
///    part of the payload of a packet, so arbitrary data would be sent to arbitrary destinations.
///    Therefore, this is an error, and the stream must not be used anymore;
///  - if the length is valid but the header is malformed, then only this packet is dropped.
pub struct IpPacketBuffer {
    // it can store one packet of any length, so there is always some space available if the first
    // packet is not complete
    buf: ByteBuffer,
}

impl IpPacketBuffer {
    pub fn new() -> Self {
        Self {
            buf: ByteBuffer::new(MAX_PACKET_LENGTH),
        }
    }

    pub fn read_from<R: io::Read>(&mut self, source: &mut R) -> io::Result<bool> {
        self.buf.read_from(source)
    }

    /// Return the length of the packet in front of the buffer, or `None` if it is not complete.
    fn available_packet_length(&self) -> io::Result<Option<usize>> {
        let data = self.buf.peek();
        trace!(target: TAG, "Parse packet: {}", binary::build_packet_string(data));
        let length = peek_length(data)?;
        Ok(length.filter(|&length| length <= data.len()))
    }

    /// Return the packet in front of the buffer, or `None` if it is not complete.
    ///
    /// It fails if the stream is invalid. In that case, it must not be used anymore.
    pub fn as_ip_packet(&mut self) -> io::Result<Option<IpPacket<'_>>> {
        while let Some(length) = self.available_packet_length()? {
            if IpPacket::parse(&mut self.buf.peek_mut()[..length]).is_some() {
                // the borrow checker does not accept to return the packet which has been checked
                return Ok(IpPacket::parse(&mut self.buf.peek_mut()[..length]));
            }
            warn!(
                target: TAG,
                "Dropping malformed packet: {}",
                binary::build_packet_string(&self.buf.peek()[..length])
            );
            COUNTERS.ignored.increment();
            self.buf.consume(length);
        }
        Ok(None)
    }

    /// Remove the packet returned by `as_ip_packet()`.
    pub fn next(&mut self) {
        let length = self
            .available_packet_length()
            .ok()
            .flatten()
            .expect("next() called while there was no packet");
        self.buf.consume(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::ip_packet::{MAX_IPV4_PACKET_LENGTH, MAX_IPV6_PACKET_LENGTH};
    use std::io;

    /// Create a valid UDP packet having the requested total length.
    fn create_ipv4_packet(length: usize) -> Vec<u8> {
        let mut raw = vec![4u8 << 4 | 5, 0];
        raw.extend_from_slice(&(length as u16).to_be_bytes()); // total length
        raw.extend_from_slice(&[0, 0, 0, 0]); // id_flags_fragment_offset
        raw.extend_from_slice(&[64, 17, 0, 0]); // TTL, protocol (UDP), checksum
        raw.extend_from_slice(&[10, 0, 0, 2]); // source address
        raw.extend_from_slice(&[1, 2, 3, 4]); // destination address
        write_udp_datagram_to(&mut raw, length - 20);
        raw
    }

    /// Create a valid UDP packet having the requested total length.
    fn create_ipv6_packet(length: usize) -> Vec<u8> {
        let mut raw = vec![6u8 << 4, 0, 0, 0];
        raw.extend_from_slice(&((length - 40) as u16).to_be_bytes()); // payload length
        raw.extend_from_slice(&[17, 64]); // next header (UDP), hop limit
        raw.extend_from_slice(&[0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        raw.extend_from_slice(&[0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        write_udp_datagram_to(&mut raw, length - 40);
        raw
    }

    fn write_udp_datagram_to(raw: &mut Vec<u8>, length: usize) {
        raw.extend_from_slice(&1234u16.to_be_bytes()); // source port
        raw.extend_from_slice(&5678u16.to_be_bytes()); // destination port
        raw.extend_from_slice(&(length as u16).to_be_bytes());
        raw.extend_from_slice(&0u16.to_be_bytes()); // checksum
        raw.extend((8..length).map(|i| i as u8)); // payload
    }

    /// Provide at most `chunk_size` bytes on every read
    struct ChunkReader<'a> {
        data: &'a [u8],
        chunk_size: usize,
    }

    impl io::Read for ChunkReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(self.chunk_size);
            self.data.read(&mut buf[..len])
        }
    }

    /// Read the whole stream, and return the packets it contains.
    fn read_packets(stream: &[u8], chunk_size: usize) -> io::Result<Vec<Vec<u8>>> {
        let mut source = ChunkReader {
            data: stream,
            chunk_size,
        };
        let mut packet_buffer = IpPacketBuffer::new();
        let mut packets = Vec::new();
        while packet_buffer.read_from(&mut source)? {
            while let Some(packet) = packet_buffer.as_ip_packet()? {
                assert_eq!(packet.length(), packet.raw().len());
                packets.push(packet.raw().to_vec());
                packet_buffer.next();
            }
        }
        // everything must have been read
        assert!(source.data.is_empty());
        Ok(packets)
    }

    #[test]
    fn parse_packets() {
        for (version, raw) in [(4, create_ipv4_packet(32)), (6, create_ipv6_packet(52))] {
            let mut packet_buffer = IpPacketBuffer::new();
            assert!(packet_buffer.read_from(&mut &raw[..]).unwrap());

            let packet = packet_buffer.as_ip_packet().unwrap().unwrap();
            assert_eq!(version, packet.version());
            assert_eq!(raw.len(), packet.length());
            assert_eq!([8, 9, 10, 11], packet.payload().unwrap());
            packet_buffer.next();
            assert!(packet_buffer.as_ip_packet().unwrap().is_none());
        }
    }

    #[test]
    fn parse_fragmented_packets() {
        for raw in [create_ipv4_packet(32), create_ipv6_packet(52)] {
            for split in 1..raw.len() {
                let mut packet_buffer = IpPacketBuffer::new();
                packet_buffer.read_from(&mut &raw[..split]).unwrap();
                assert!(packet_buffer.as_ip_packet().unwrap().is_none());

                packet_buffer.read_from(&mut &raw[split..]).unwrap();
                let packet = packet_buffer.as_ip_packet().unwrap().unwrap();
                assert_eq!(raw, packet.raw());
            }
        }
    }

    #[test]
    fn parse_interleaved_packets() {
        let packets = vec![
            create_ipv4_packet(32),
            create_ipv6_packet(52),
            create_ipv6_packet(1401),
            create_ipv4_packet(29),
            create_ipv4_packet(1500),
            create_ipv6_packet(48),
        ];
        let stream = packets.concat();
        // from byte by byte to a single read
        for chunk_size in (1..100).chain([1000, stream.len()]) {
            assert_eq!(packets, read_packets(&stream, chunk_size).unwrap());
        }
    }

    #[test]
    fn parse_minimum_length() {
        // a header alone is a complete packet, even if it contains nothing to relay
        let mut ipv6 = create_ipv6_packet(48);
        ipv6.truncate(40);
        ipv6[4..6].copy_from_slice(&[0, 0]);
        let mut ipv4 = create_ipv4_packet(28);
        ipv4.truncate(20);
        ipv4[2..4].copy_from_slice(&[0, 20]);

        for raw in [ipv4, ipv6] {
            let mut packet_buffer = IpPacketBuffer::new();
            packet_buffer.read_from(&mut &raw[..raw.len() - 1]).unwrap();
            assert!(packet_buffer.as_ip_packet().unwrap().is_none());

            packet_buffer.read_from(&mut &raw[raw.len() - 1..]).unwrap();
            let packet = packet_buffer.as_ip_packet().unwrap().unwrap();
            assert_eq!(raw.len(), packet.length());
            assert!(packet.transport_header_data().is_none());
        }
    }

    #[test]
    fn parse_maximum_length() {
        assert_eq!(65535, MAX_IPV4_PACKET_LENGTH);
        assert_eq!(65575, MAX_IPV6_PACKET_LENGTH);
        let packets = vec![
            create_ipv4_packet(MAX_IPV4_PACKET_LENGTH),
            create_ipv6_packet(MAX_IPV6_PACKET_LENGTH),
            create_ipv6_packet(MAX_IPV6_PACKET_LENGTH),
            create_ipv4_packet(MAX_IPV4_PACKET_LENGTH),
            create_ipv6_packet(48),
        ];
        let stream = packets.concat();
        for chunk_size in [1000, MAX_PACKET_LENGTH - 1, MAX_PACKET_LENGTH, stream.len()] {
            assert_eq!(packets, read_packets(&stream, chunk_size).unwrap());
        }
    }

    #[test]
    fn largest_packet_fills_the_buffer() {
        // 1 byte more than the largest packet
        let mut stream = create_ipv6_packet(MAX_IPV6_PACKET_LENGTH);
        stream.push(4 << 4 | 5);
        assert_eq!(65576, stream.len());

        let mut source = &stream[..];
        let mut packet_buffer = IpPacketBuffer::new();
        packet_buffer.read_from(&mut source).unwrap();
        assert_eq!(1, source.len());
        assert_eq!(
            65575,
            packet_buffer.as_ip_packet().unwrap().unwrap().length()
        );
        packet_buffer.next();
        assert!(packet_buffer.as_ip_packet().unwrap().is_none());
        assert!(packet_buffer.read_from(&mut source).unwrap());
        assert!(packet_buffer.as_ip_packet().unwrap().is_none());
    }

    #[test]
    fn invalid_version_is_an_error() {
        for version in (0..16).filter(|&version| version != 4 && version != 6) {
            let packet = create_ipv4_packet(32);
            let mut stream = packet.clone();
            stream.push(version << 4);
            // these packets must never be read
            stream.extend_from_slice(&packet);

            let mut packet_buffer = IpPacketBuffer::new();
            packet_buffer.read_from(&mut &stream[..]).unwrap();
            // the packets preceding the invalid data are valid
            assert!(packet_buffer.as_ip_packet().unwrap().is_some());
            packet_buffer.next();
            for _ in 0..3 {
                let err = packet_buffer.as_ip_packet().err().unwrap();
                assert_eq!(io::ErrorKind::InvalidData, err.kind());
            }
        }
    }

    #[test]
    fn invalid_length_is_an_error() {
        // the length of an IPv4 packet includes its header (contrary to IPv6, for which any value is
        // valid)
        for length in 0..20 {
            let mut stream = create_ipv4_packet(32);
            stream[3] = length;
            stream.extend_from_slice(&create_ipv4_packet(32));
            let err = read_packets(&stream, stream.len()).unwrap_err();
            assert_eq!(io::ErrorKind::InvalidData, err.kind());
        }
    }

    #[test]
    fn malformed_packet_is_dropped() {
        let first = create_ipv4_packet(32);
        let second = create_ipv6_packet(52);
        // the length of the header is lower than 20, or greater than the length of the packet
        for header_length in [0, 4, 9, 15] {
            let mut malformed = create_ipv4_packet(32);
            malformed[0] = 4 << 4 | header_length;
            let stream = [&first[..], &malformed, &malformed, &second].concat();
            for chunk_size in [1, 32, stream.len()] {
                assert_eq!(
                    vec![first.clone(), second.clone()],
                    read_packets(&stream, chunk_size).unwrap()
                );
            }
        }
    }

    #[test]
    fn arbitrary_bytes_do_not_panic() {
        let mut state = 0x89ab_cdefu32;
        for length in 0..256 {
            let mut raw = vec![0u8; length];
            for byte in &mut raw {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *byte = (state >> 24) as u8;
            }
            // both versions are possible
            for version in [4, 6] {
                if let Some(first) = raw.first_mut() {
                    *first = version << 4 | *first & 0xf;
                }
                let _ = read_packets(&raw, 17);
            }
        }
    }
}
