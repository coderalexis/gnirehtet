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

use std::io;

use super::datagram::{DatagramReceiver, ReadAdapter};
use super::ip_header::{IpHeader, IpHeaderData};
use super::ip_packet::{IpPacket, MAX_PACKET_LENGTH};
use super::transport_header::{TransportHeader, TransportHeaderData, TransportHeaderMut};

/// Convert from level 5 to level 3 by appending correct IP and transport headers.
///
/// The IP version of the packets is the one of the reference header.
pub struct Packetizer {
    buffer: Box<[u8; MAX_PACKET_LENGTH]>,
    transport_index: usize,
    payload_index: usize,
    ip_header_data: IpHeaderData,
    transport_header_data: TransportHeaderData,
}

impl Packetizer {
    pub fn new(
        reference_ip_header: &IpHeader,
        reference_transport_header: &TransportHeader,
    ) -> Self {
        let mut buffer = Box::new([0; MAX_PACKET_LENGTH]);

        let transport_index = reference_ip_header.raw().len();
        let payload_index = transport_index + reference_transport_header.header_length() as usize;

        let mut ip_header_data = reference_ip_header.data_clone();
        let mut transport_header_data = reference_transport_header.data_clone();

        {
            let ip_header_raw = &mut buffer[..transport_index];
            ip_header_raw.copy_from_slice(reference_ip_header.raw());
            ip_header_data.swap_source_and_destination(ip_header_raw);
        }

        {
            let transport_header_raw = &mut buffer[transport_index..payload_index];
            transport_header_raw.copy_from_slice(reference_transport_header.raw());
            let mut transport_header = transport_header_data.bind_mut(transport_header_raw);
            transport_header.swap_source_and_destination();
        }

        Self {
            buffer,
            transport_index,
            payload_index,
            ip_header_data,
            transport_header_data,
        }
    }

    /// Length of the IP and transport headers.
    pub fn headers_length(&self) -> usize {
        self.payload_index
    }

    /// Part of the buffer in which the payload must be written.
    fn payload_buffer(&mut self) -> &mut [u8] {
        &mut self.buffer[self.payload_index..self.ip_header_data.max_packet_length()]
    }

    pub fn packetize_empty_payload(&mut self) -> IpPacket<'_> {
        self.build(0)
    }

    /// Build a packet without payload, with options appended to its TCP header.
    ///
    /// The packet is written to `raw`, so that the headers stored by the packetizer are not altered.
    pub fn packetize_tcp_options<'a>(&self, options: &[u8], raw: &'a mut Vec<u8>) -> IpPacket<'a> {
        raw.clear();
        raw.extend_from_slice(&self.buffer[..self.payload_index]);
        raw.extend_from_slice(options);

        let (ip_header_raw, transport_header_raw) = raw.split_at_mut(self.transport_index);

        let mut ip_header_data = self.ip_header_data.clone();
        ip_header_data.set_transport_length(ip_header_raw, transport_header_raw.len());

        let mut transport_header_data = self.transport_header_data.clone();
        let header_length = transport_header_raw.len();
        match transport_header_data.bind_mut(transport_header_raw) {
            TransportHeaderMut::Tcp(ref mut tcp_header) => {
                // the header length is stored as a number of 32-bit words, on 4 bits
                assert!(header_length.is_multiple_of(4) && header_length <= 60);
                tcp_header.set_data_offset((header_length / 4) as u8);
            }
            TransportHeaderMut::Udp(_) => panic!("Not a TCP header"),
        }

        let mut ip_packet = IpPacket::new(raw, ip_header_data, transport_header_data);
        // the checksum depends on the options
        ip_packet.compute_checksums();
        ip_packet
    }

    pub fn packetize<R: DatagramReceiver>(&mut self, source: &mut R) -> io::Result<IpPacket<'_>> {
        let r = source.recv(self.payload_buffer())?;
        Ok(self.build(r))
    }

    /// Packetize from stream (`Read`) source.
    ///
    /// `Ok(Some(_))` when packet is available
    /// `Ok(None)` on EOF (read 0 byte)
    /// `Err(_)` on error
    pub fn packetize_read<R: io::Read>(
        &mut self,
        source: &mut R,
        max_chunk_size: Option<usize>,
    ) -> io::Result<Option<IpPacket<'_>>> {
        let mut adapter = ReadAdapter::new(source, max_chunk_size);
        let r = adapter.recv(self.payload_buffer())?;
        let option = if r > 0 { Some(self.build(r)) } else { None };
        Ok(option)
    }

    pub fn transport_header_mut(&mut self) -> TransportHeaderMut<'_> {
        let raw = &mut self.buffer[self.transport_index..self.payload_index];
        self.transport_header_data.bind_mut(raw)
    }

    fn build(&mut self, payload_length: usize) -> IpPacket<'_> {
        let packet_length = self.payload_index + payload_length;

        self.ip_header_data.set_transport_length(
            &mut self.buffer[..self.transport_index],
            packet_length - self.transport_index,
        );
        // the length of the payload is stored on 16 bits, including the header
        self.transport_header_mut()
            .set_payload_length(payload_length as u16);

        let mut ip_packet = IpPacket::new(
            &mut self.buffer[..packet_length],
            self.ip_header_data.clone(),
            self.transport_header_data.clone(),
        );
        ip_packet.compute_checksums();
        ip_packet
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::datagram::tests::MockDatagramSocket;
    use crate::relay::datagram::MAX_DATAGRAM_LENGTH;
    use crate::relay::ip_packet::{MAX_IPV4_PACKET_LENGTH, MAX_IPV6_PACKET_LENGTH};
    use crate::relay::tcp_header;
    use byteorder::{BigEndian, ByteOrder, WriteBytesExt};
    use std::io;

    fn create_packet() -> Vec<u8> {
        let mut raw = Vec::new();
        raw.write_u8(4u8 << 4 | 5).unwrap();
        raw.write_u8(0).unwrap(); // ToS
        raw.write_u16::<BigEndian>(32).unwrap(); // total length 20 + 8 + 4
        raw.write_u32::<BigEndian>(0).unwrap(); // id_flags_fragment_offset
        raw.write_u8(0).unwrap(); // TTL
        raw.write_u8(17).unwrap(); // protocol (UDP)
        raw.write_u16::<BigEndian>(0).unwrap(); // checksum
        raw.write_u32::<BigEndian>(0x12345678).unwrap(); // source address
        raw.write_u32::<BigEndian>(0x42424242).unwrap(); // destination address

        raw.write_u16::<BigEndian>(1234).unwrap(); // source port
        raw.write_u16::<BigEndian>(5678).unwrap(); // destination port
        raw.write_u16::<BigEndian>(12).unwrap(); // length
        raw.write_u16::<BigEndian>(0).unwrap(); // checksum

        raw.write_u32::<BigEndian>(0x11223344).unwrap(); // payload
        raw
    }

    #[test]
    fn merge_headers_and_payload() {
        let raw = &mut create_packet()[..];
        let reference_packet = IpPacket::parse(raw).unwrap();

        let data = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let mut mock = MockDatagramSocket::from_data(&data);

        let (ip_header, transport_header) = reference_packet.headers();
        let mut packetizer = Packetizer::new(&ip_header, &transport_header.unwrap());

        let packet = packetizer.packetize(&mut mock).unwrap();
        assert_eq!(36, packet.length());
        assert_eq!(data, &packet.raw()[28..36]);
    }

    #[test]
    fn packetize_chunks() {
        let raw = &mut create_packet()[..];
        let reference_packet = IpPacket::parse(raw).unwrap();

        let data = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let mut cursor = io::Cursor::new(&data);

        let (ip_header, transport_header) = reference_packet.headers();
        let mut packetizer = Packetizer::new(&ip_header, &transport_header.unwrap());

        {
            let packet = packetizer
                .packetize_read(&mut cursor, Some(2))
                .unwrap()
                .unwrap();
            assert_eq!(30, packet.length());
            assert_eq!([0x11, 0x22], packet.payload().unwrap());
        }

        {
            let packet = packetizer
                .packetize_read(&mut cursor, Some(3))
                .unwrap()
                .unwrap();
            assert_eq!(31, packet.length());
            assert_eq!([0x33, 0x44, 0x55], packet.payload().unwrap());
        }

        {
            let packet = packetizer
                .packetize_read(&mut cursor, Some(1024))
                .unwrap()
                .unwrap();
            assert_eq!(31, packet.length());
            assert_eq!([0x66, 0x77, 0x88], packet.payload().unwrap());
        }
    }

    fn create_ipv6_packet(protocol: u8, transport: &[u8]) -> Vec<u8> {
        let mut raw = vec![6u8 << 4, 0, 0, 0];
        raw.extend_from_slice(&(transport.len() as u16).to_be_bytes());
        raw.extend_from_slice(&[protocol, 64]);
        raw.extend_from_slice(&[0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        raw.extend_from_slice(&[0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        raw.extend_from_slice(transport);
        raw
    }

    // UDP datagram, [fd00::2]:1234 -> [2001:db8::1]:5678, with 4 bytes of payload
    fn create_ipv6_udp_packet() -> Vec<u8> {
        create_ipv6_packet(
            17,
            &[
                0x04, 0xd2, 0x16, 0x2e, 0, 12, 0, 0, // header
                0x11, 0x22, 0x33, 0x44, // payload
            ],
        )
    }

    #[test]
    fn merge_ipv6_headers_and_payload() {
        let raw = &mut create_ipv6_udp_packet()[..];
        let reference_packet = IpPacket::parse(raw).unwrap();
        let (ip_header, transport_header) = reference_packet.headers();
        let mut packetizer = Packetizer::new(&ip_header, &transport_header.unwrap());
        assert_eq!(48, packetizer.headers_length());

        let data = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77];
        let mut mock = MockDatagramSocket::from_data(&data);
        let packet = packetizer.packetize(&mut mock).unwrap();
        assert_eq!(6, packet.version());
        assert_eq!(55, packet.length());
        assert_eq!(data, packet.payload().unwrap());
        // the source and the destination are swapped
        assert_eq!("2001:db8::1", packet.source().to_string());
        assert_eq!("fd00::2", packet.destination().to_string());
        let transport_header_data = packet.transport_header_data().unwrap();
        assert_eq!(5678, transport_header_data.source_port());
        assert_eq!(1234, transport_header_data.destination_port());
        // payload length, next header, hop limit
        assert_eq!([0, 15, 17, 64], packet.raw()[4..8]);
        // length and checksum (computed by another implementation)
        assert_eq!([0, 15, 0xa9, 0x46], packet.raw()[44..48]);

        // the packets are independent
        let packet = packetizer
            .packetize_read(&mut io::Cursor::new([1, 2, 3]), Some(2))
            .unwrap()
            .unwrap();
        assert_eq!(50, packet.length());
        assert_eq!([1, 2], packet.payload().unwrap());
        assert_eq!([0, 10], packet.raw()[4..6]);
    }

    #[test]
    fn maximum_datagram_length() {
        // the datagram received is larger than what a packet may contain (this is not possible with a
        // real socket)
        let mut mock = MockDatagramSocket::from_data(&[42; MAX_DATAGRAM_LENGTH]);
        for (raw, max_packet_length) in [
            (&mut create_packet(), MAX_IPV4_PACKET_LENGTH),
            (&mut create_ipv6_udp_packet(), MAX_IPV6_PACKET_LENGTH),
        ] {
            let reference_packet = IpPacket::parse(raw).unwrap();
            let (ip_header, transport_header) = reference_packet.headers();
            let mut packetizer = Packetizer::new(&ip_header, &transport_header.unwrap());
            let headers_length = packetizer.headers_length();

            let mut raw_packet = packetizer.packetize(&mut mock).unwrap().raw().to_vec();
            assert_eq!(max_packet_length, raw_packet.len());
            // the lengths stored in the headers must be consistent
            let packet = IpPacket::parse(&mut raw_packet).unwrap();
            assert_eq!(max_packet_length, packet.length());
            assert_eq!(
                max_packet_length - headers_length,
                packet.payload().unwrap().len()
            );
        }
    }

    #[test]
    fn append_tcp_options() {
        // SYN packets without options, 1234 -> 5678
        let tcp = [
            0x04, 0xd2, 0x16, 0x2e, 0, 0, 0, 1, 0, 0, 0, 2, 0x50, 2, 0xff, 0xff, 0, 0, 0, 0,
        ];
        let mut ipv4 = create_packet();
        ipv4.truncate(20);
        ipv4[3] = 40;
        ipv4[9] = 6;
        ipv4.extend_from_slice(&tcp);
        let mut ipv6 = create_ipv6_packet(6, &tcp);

        let mut options = tcp_header::mss_option(16324).to_vec();
        options.extend_from_slice(&tcp_header::window_scale_option(2));
        // the checksums have been computed by another implementation
        for (raw, version, ip_header_length, checksum) in
            [(&mut ipv4, 4, 20, 0x41da), (&mut ipv6, 6, 40, 0x044e)]
        {
            let reference_packet = IpPacket::parse(raw).unwrap();
            let (ip_header, transport_header) = reference_packet.headers();
            let mut packetizer = Packetizer::new(&ip_header, &transport_header.unwrap());

            let mut buffer = Vec::new();
            let packet = packetizer.packetize_tcp_options(&options, &mut buffer);
            assert_eq!(version, packet.version());
            assert_eq!(ip_header_length + 28, packet.length());
            assert!(packet.payload().unwrap().is_empty());
            let tcp_header = &packet.raw()[ip_header_length..];
            assert_eq!(0x70, tcp_header[12], "data offset");
            assert_eq!(checksum, BigEndian::read_u16(&tcp_header[16..18]));
            assert_eq!([2, 4, 0x3f, 0xc4, 1, 3, 3, 2], tcp_header[20..]);

            // the result is a valid packet
            let packet = IpPacket::parse(&mut buffer).unwrap();
            assert_eq!(ip_header_length + 28, packet.length());
            assert_eq!(28, packet.transport_header_data().unwrap().header_length());

            // the following packets have no options
            let packet = packetizer.packetize_empty_payload();
            assert_eq!(ip_header_length + 20, packet.length());
            assert_eq!(0x50, packet.raw()[ip_header_length + 12], "data offset");
        }
    }
}
