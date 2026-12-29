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

//! Tests of the relay server at the packet level.
//!
//! They play the role of the Android application: they connect to a real relay server, and exchange
//! raw IP packets with it over the TCP connection. The servers on the "network" side are standard
//! sockets listening on the loopback interface.
//!
//! The packets are intentionally built and checked without any code of the relay server.

use relaylib::journal;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
// same value as in the application
const MTU: usize = 0x4000;

const FIN: u8 = 1;
const SYN: u8 = 1 << 1;
const RST: u8 = 1 << 2;
const PSH: u8 = 1 << 3;
const ACK: u8 = 1 << 4;

const TCP: u8 = 6;
const UDP: u8 = 17;

const WINDOW: u16 = 0xffff;
// maximum segment size, NOP, window scale
const SYN_OPTIONS: [u8; 8] = [2, 4, 0x3f, 0xd8, 1, 3, 3, 6];
// the same, with SACK permitted
const SYN_OPTIONS_SACK: [u8; 12] = [2, 4, 0x3f, 0xd8, 1, 3, 3, 6, 1, 1, 4, 2];

/// Addresses used by the tests.
#[derive(Clone, Copy)]
struct Network {
    /// address of the device
    device: IpAddr,
    /// address mapped to the loopback interface of the computer
    host: IpAddr,
    /// loopback address of the computer
    localhost: IpAddr,
    /// length of the IP header
    header_length: usize,
}

const IPV4: Network = Network {
    device: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
    host: IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2)),
    localhost: IpAddr::V4(Ipv4Addr::LOCALHOST),
    header_length: 20,
};

const IPV6: Network = Network {
    device: IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2)),
    host: IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1)),
    localhost: IpAddr::V6(Ipv6Addr::LOCALHOST),
    header_length: 40,
};

// --- packets

fn address_bytes(address: IpAddr) -> Vec<u8> {
    match address {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    }
}

/// Internet checksum (RFC 1071). It is 0 if the data include a valid checksum.
fn checksum(parts: &[&[u8]]) -> u16 {
    let data = parts.concat();
    let mut sum: u64 = data
        .chunks(2)
        .map(|word| u64::from(word[0]) << 8 | u64::from(*word.get(1).unwrap_or(&0)))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// Checksum of a TCP or UDP header and payload, with the pseudo-header of the IP version.
fn transport_checksum(source: IpAddr, destination: IpAddr, protocol: u8, transport: &[u8]) -> u16 {
    let mut pseudo_header = address_bytes(source);
    pseudo_header.extend(address_bytes(destination));
    if source.is_ipv4() {
        pseudo_header.extend([0, protocol]);
        pseudo_header.extend((transport.len() as u16).to_be_bytes());
    } else {
        pseudo_header.extend((transport.len() as u32).to_be_bytes());
        pseudo_header.extend([0, 0, 0, protocol]);
    }
    checksum(&[&pseudo_header, transport])
}

fn ip_packet(source: IpAddr, destination: IpAddr, protocol: u8, transport: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    if source.is_ipv4() {
        raw.extend([4 << 4 | 5, 0]);
        raw.extend((20 + transport.len() as u16).to_be_bytes());
        raw.extend([0x12, 0x34, 0x40, 0, 64, protocol, 0, 0]);
    } else {
        raw.extend([6 << 4, 0, 0, 0]);
        raw.extend((transport.len() as u16).to_be_bytes());
        raw.extend([protocol, 64]);
    }
    raw.extend(address_bytes(source));
    raw.extend(address_bytes(destination));
    if source.is_ipv4() {
        let checksum = checksum(&[&raw]);
        raw[10..12].copy_from_slice(&checksum.to_be_bytes());
    }
    raw.extend(transport);
    raw
}

fn udp_packet(source: SocketAddr, destination: SocketAddr, payload: &[u8]) -> Vec<u8> {
    let mut transport = Vec::new();
    transport.extend(source.port().to_be_bytes());
    transport.extend(destination.port().to_be_bytes());
    transport.extend((8 + payload.len() as u16).to_be_bytes());
    transport.extend([0, 0]);
    transport.extend(payload);
    let checksum = transport_checksum(source.ip(), destination.ip(), UDP, &transport);
    transport[6..8].copy_from_slice(&checksum.to_be_bytes());
    ip_packet(source.ip(), destination.ip(), UDP, &transport)
}

/// A packet received from the relay server.
struct Packet {
    raw: Vec<u8>,
    source: IpAddr,
    destination: IpAddr,
    protocol: u8,
    transport_index: usize,
}

impl Packet {
    /// Parse a packet, and check everything which does not depend on the test.
    fn parse(raw: Vec<u8>) -> Self {
        let (protocol, transport_index, source, destination) = match raw[0] >> 4 {
            4 => {
                assert_eq!(0x45, raw[0]);
                assert_eq!(raw.len(), u16_at(&raw, 2) as usize);
                assert_eq!(0, checksum(&[&raw[..20]]), "Invalid IPv4 checksum");
                let source: [u8; 4] = raw[12..16].try_into().unwrap();
                let destination: [u8; 4] = raw[16..20].try_into().unwrap();
                (raw[9], 20, source.into(), destination.into())
            }
            6 => {
                assert_eq!(raw.len(), 40 + u16_at(&raw, 4) as usize);
                let source: [u8; 16] = raw[8..24].try_into().unwrap();
                let destination: [u8; 16] = raw[24..40].try_into().unwrap();
                (raw[6], 40, source.into(), destination.into())
            }
            version => panic!("Unexpected IP version: {}", version),
        };
        let packet = Self {
            raw,
            source,
            destination,
            protocol,
            transport_index,
        };
        let checksum = transport_checksum(source, destination, protocol, packet.transport());
        match (protocol, source) {
            (UDP, IpAddr::V4(_)) => {
                // the checksum of UDP over IPv4 is optional, and the relay server does not compute it
                assert_eq!(0, packet.u16_at(6));
            }
            (UDP, IpAddr::V6(_)) => {
                assert_ne!(0, packet.u16_at(6), "The checksum is mandatory over IPv6");
                assert_eq!(0, checksum, "Invalid UDP checksum");
            }
            (1, _) => assert_eq!(0, self::checksum(&[packet.transport()])),
            _ => assert_eq!(0, checksum, "Invalid checksum"),
        }
        packet
    }

    fn transport(&self) -> &[u8] {
        &self.raw[self.transport_index..]
    }

    fn u16_at(&self, index: usize) -> u16 {
        u16_at(self.transport(), index)
    }

    fn u32_at(&self, index: usize) -> u32 {
        u32::from(self.u16_at(index)) << 16 | u32::from(self.u16_at(index + 2))
    }

    fn source(&self) -> SocketAddr {
        SocketAddr::new(self.source, self.u16_at(0))
    }

    fn destination(&self) -> SocketAddr {
        SocketAddr::new(self.destination, self.u16_at(2))
    }

    fn sequence_number(&self) -> u32 {
        assert_eq!(TCP, self.protocol);
        self.u32_at(4)
    }

    fn acknowledgement_number(&self) -> u32 {
        assert_eq!(TCP, self.protocol);
        self.u32_at(8)
    }

    fn flags(&self) -> u8 {
        assert_eq!(TCP, self.protocol);
        self.transport()[13]
    }

    fn header_length(&self) -> usize {
        match self.protocol {
            TCP => usize::from(self.transport()[12] >> 4) * 4,
            UDP => 8,
            protocol => panic!("Unexpected protocol: {}", protocol),
        }
    }

    fn tcp_options(&self) -> &[u8] {
        assert_eq!(TCP, self.protocol);
        &self.transport()[20..self.header_length()]
    }

    fn payload(&self) -> &[u8] {
        &self.transport()[self.header_length()..]
    }
}

fn u16_at(data: &[u8], index: usize) -> u16 {
    u16::from_be_bytes([data[index], data[index + 1]])
}

fn create_data(length: usize) -> Vec<u8> {
    // the period is not a divisor of any segment size
    (0..length).map(|i| (i % 251) as u8).collect()
}

// --- client

/// The directory of the usage journal written by the relay server.
fn journal_directory() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("packets-journal-{}", process::id()))
}

/// Start a relay server, shared by all the tests, and return its port.
fn relay_port() -> u16 {
    use std::sync::OnceLock;
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        // find an available port
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        journal::start(journal_directory(), journal::Command::Run, Some(true));
        thread::spawn(move || {
            relaylib::relay(port).expect("Cannot start the relay server");
        });
        port
    })
}

/// Connection to the relay server.
struct Client {
    stream: TcpStream,
}

impl Client {
    fn connect() -> Self {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, relay_port()));
        let deadline = Instant::now() + TIMEOUT;
        let mut stream = loop {
            match TcpStream::connect(address) {
                Ok(stream) => break stream,
                Err(err) => assert!(Instant::now() < deadline, "Cannot connect: {}", err),
            }
            thread::sleep(Duration::from_millis(10));
        };
        stream.set_nodelay(true).unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        // the relay server first sends the id of the client
        stream.read_exact(&mut [0u8; 4]).unwrap();
        Self { stream }
    }

    fn send(&mut self, packet: &[u8]) {
        self.stream.write_all(packet).unwrap();
    }

    fn receive(&mut self) -> Packet {
        self.try_receive().expect("No packet received")
    }

    fn try_receive(&mut self) -> io::Result<Packet> {
        // enough to read the length of a packet of any version
        let mut raw = vec![0u8; 6];
        self.stream.read_exact(&mut raw)?;
        let length = match raw[0] >> 4 {
            4 => usize::from(u16_at(&raw, 2)),
            6 => 40 + usize::from(u16_at(&raw, 4)),
            version => panic!("Unexpected IP version: {}", version),
        };
        raw.resize(length, 0);
        self.stream.read_exact(&mut raw[6..])?;
        Ok(Packet::parse(raw))
    }

    /// Check that no packet is received for some time.
    fn assert_silent(&mut self, duration: Duration) {
        self.stream.set_read_timeout(Some(duration)).unwrap();
        match self.stream.read(&mut [0u8; 1]) {
            Ok(r) => panic!("Unexpected data ({} bytes)", r),
            Err(err) => assert!(
                err.kind() == io::ErrorKind::WouldBlock || err.kind() == io::ErrorKind::TimedOut,
                "{}",
                err
            ),
        }
        self.stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    }
}

/// TCP connection initiated by the client.
struct TcpClient {
    client: Client,
    source: SocketAddr,
    destination: SocketAddr,
    // next sequence number to send
    sequence_number: u32,
    // next sequence number expected
    acknowledgement_number: u32,
    window: u16,
}

impl TcpClient {
    fn new(network: Network, port: u16) -> Self {
        Self {
            client: Client::connect(),
            source: SocketAddr::new(network.device, 40000),
            destination: SocketAddr::new(network.host, port),
            // the sequence number wraps around during the tests
            sequence_number: 0xffff_fff0,
            acknowledgement_number: 0,
            window: WINDOW,
        }
    }

    fn connect(network: Network, port: u16) -> Self {
        Self::connect_with_options(network, port, &SYN_OPTIONS)
    }

    fn connect_with_options(network: Network, port: u16, options: &[u8]) -> Self {
        let mut tcp_client = Self::new(network, port);
        tcp_client.send(SYN, options, &[]);
        let syn_ack = tcp_client.receive();
        assert_eq!(SYN | ACK, syn_ack.flags());
        tcp_client.acknowledgement_number = syn_ack.sequence_number().wrapping_add(1);
        tcp_client.send(ACK, &[], &[]);
        tcp_client
    }

    fn packet(&self, flags: u8, options: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut transport = Vec::new();
        transport.extend(self.source.port().to_be_bytes());
        transport.extend(self.destination.port().to_be_bytes());
        transport.extend(self.sequence_number.to_be_bytes());
        transport.extend(self.acknowledgement_number.to_be_bytes());
        transport.extend([((20 + options.len()) as u8 / 4) << 4, flags]);
        transport.extend(self.window.to_be_bytes());
        transport.extend([0; 4]); // checksum and urgent pointer
        transport.extend(options);
        transport.extend(payload);
        let (source, destination) = (self.source.ip(), self.destination.ip());
        let checksum = transport_checksum(source, destination, TCP, &transport);
        transport[16..18].copy_from_slice(&checksum.to_be_bytes());
        ip_packet(source, destination, TCP, &transport)
    }

    /// Send a packet, and increment the sequence number accordingly.
    fn send(&mut self, flags: u8, options: &[u8], payload: &[u8]) {
        let packet = self.packet(flags, options, payload);
        self.client.send(&packet);
        let length = payload.len() as u32 + u32::from(flags & (SYN | FIN) != 0);
        self.sequence_number = self.sequence_number.wrapping_add(length);
    }

    fn receive(&mut self) -> Packet {
        let packet = self.client.receive();
        assert_eq!(self.destination, packet.source());
        assert_eq!(self.source, packet.destination());
        packet
    }

    /// Receive the next expected segment (data or FIN), and acknowledge it.
    fn receive_in_order(&mut self) -> Packet {
        let packet = self.receive();
        assert_eq!(self.acknowledgement_number, packet.sequence_number());
        let length = packet.payload().len() as u32 + u32::from(packet.flags() & FIN != 0);
        self.acknowledgement_number = self.acknowledgement_number.wrapping_add(length);
        self.send(ACK, &[], &[]);
        packet
    }

    /// Receive a stream like a real TCP implementation, but pretend that some packets are lost.
    ///
    /// The packets received out of order are kept, and every received packet is acknowledged, which
    /// generates duplicate ACKs after a loss. If `sack` is set, they also report the last range of
    /// data received.
    ///
    /// `is_lost` is called for every packet, with the number of packets received before.
    fn receive_with_losses<F: Fn(usize) -> bool>(
        &mut self,
        length: usize,
        sack: bool,
        is_lost: F,
    ) -> LossyTransfer {
        let start = self.acknowledgement_number;
        // None if the byte is not received yet
        let mut data: Vec<Option<u8>> = vec![None; length];
        let mut acknowledged = 0;
        let mut sent = 0;
        let mut transfer = LossyTransfer::default();
        for count in 0.. {
            if acknowledged == length {
                break;
            }
            let packet = self.receive();
            assert_eq!(0, packet.flags() & (SYN | FIN | RST));
            let offset = packet.sequence_number().wrapping_sub(start) as usize;
            let end = offset + packet.payload().len();
            if offset < sent {
                transfer.retransmitted += 1;
                transfer
                    .first_retransmission
                    .get_or_insert_with(Instant::now);
            }
            sent = sent.max(end);
            if is_lost(count) {
                transfer.lost += 1;
                transfer.first_loss.get_or_insert_with(Instant::now);
                continue;
            }
            for (stored, &received) in data[offset..end].iter_mut().zip(packet.payload()) {
                // the retransmitted data must be the same
                assert_eq!(received, *stored.get_or_insert(received));
            }
            while acknowledged < length && data[acknowledged].is_some() {
                acknowledged += 1;
            }
            self.acknowledgement_number = start.wrapping_add(acknowledged as u32);
            let mut options = Vec::new();
            if sack && offset > acknowledged {
                let first = data[..offset].iter().rposition(Option::is_none).unwrap() + 1;
                let last = data[end..].iter().position(Option::is_none);
                let range = [first, last.map_or(length, |i| end + i)];
                options.extend([1, 1, 5, 10]);
                for position in range {
                    options.extend(start.wrapping_add(position as u32).to_be_bytes());
                }
            }
            self.send(ACK, &options, &[]);
        }
        transfer.data = data.into_iter().map(Option::unwrap).collect();
        transfer
    }
}

/// Result of a transfer with packet losses.
#[derive(Default)]
struct LossyTransfer {
    data: Vec<u8>,
    // number of packets not received
    lost: usize,
    // number of packets containing data which had already been sent
    retransmitted: usize,
    first_loss: Option<Instant>,
    first_retransmission: Option<Instant>,
}

/// Listen on the loopback interface, and execute a function with the first connection.
fn start_server<R, F>(network: Network, handler: F) -> (u16, mpsc::Receiver<R>)
where
    R: Send + 'static,
    F: FnOnce(TcpStream) -> R + Send + 'static,
{
    let listener = TcpListener::bind((network.localhost, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        // the receiver may be dropped if the test does not need the result
        let _ = sender.send(handler(stream));
    });
    (port, receiver)
}

/// Port on which nothing is listening.
fn closed_port(network: Network) -> u16 {
    let listener = TcpListener::bind((network.localhost, 0)).unwrap();
    listener.local_addr().unwrap().port()
}

fn read_all(mut stream: TcpStream) -> Vec<u8> {
    let mut data = Vec::new();
    stream.read_to_end(&mut data).unwrap();
    data
}

// --- tests (every function is executed for each IP version, see below)

fn tcp_syn_ack(network: Network) {
    let (port, _receiver) = start_server(network, read_all);
    let mss = ((MTU - network.header_length - 20) as u16).to_be_bytes();

    // the client supports window scaling
    let mut tcp_client = TcpClient::new(network, port);
    tcp_client.send(SYN, &SYN_OPTIONS, &[]);
    let packet = tcp_client.receive();
    assert_eq!(SYN | ACK, packet.flags());
    assert_eq!(tcp_client.sequence_number, packet.acknowledgement_number());
    assert_eq!(WINDOW, packet.u16_at(14));
    assert_eq!([2, 4, mss[0], mss[1], 1, 3, 3, 2], packet.tcp_options());
    assert!(packet.payload().is_empty());
    assert_eq!(network.header_length + 28, packet.raw.len());

    // the client also supports SACK
    let mut tcp_client = TcpClient::new(network, port);
    tcp_client.send(SYN, &SYN_OPTIONS_SACK, &[]);
    let packet = tcp_client.receive();
    let expected = [2, 4, mss[0], mss[1], 1, 3, 3, 2, 1, 1, 4, 2];
    assert_eq!(expected, packet.tcp_options());

    // the client does not support any of them
    let (port, _receiver) = start_server(network, read_all);
    let mut tcp_client = TcpClient::new(network, port);
    tcp_client.send(SYN, &[], &[]);
    let packet = tcp_client.receive();
    assert_eq!(SYN | ACK, packet.flags());
    assert_eq!(tcp_client.sequence_number, packet.acknowledgement_number());
    assert_eq!([2, 4, mss[0], mss[1]], packet.tcp_options());
    assert_eq!(network.header_length + 24, packet.raw.len());

    // the options must not be added to the following packets
    tcp_client.acknowledgement_number = packet.sequence_number().wrapping_add(1);
    tcp_client.send(ACK, &[], &[]);
    tcp_client.send(ACK | PSH, &[], b"hello");
    let packet = tcp_client.receive();
    assert_eq!(ACK, packet.flags());
    assert_eq!(network.header_length + 20, packet.raw.len());
}

fn tcp_refused(network: Network) {
    let mut tcp_client = TcpClient::new(network, closed_port(network));
    tcp_client.send(SYN, &SYN_OPTIONS, &[]);
    let packet = tcp_client.receive();
    // without the acknowledgement of the SYN, the client would ignore it
    assert_eq!(RST | ACK, packet.flags());
    assert_eq!(tcp_client.sequence_number, packet.acknowledgement_number());
    assert_eq!(network.header_length + 20, packet.raw.len());
}

/// The connection fails for another reason (it is not possible to connect to the port 0).
fn tcp_connection_error(network: Network) {
    tcp_connection_error_to(network, SocketAddr::new(network.host, 0));
}

/// It is not possible to connect to a broadcast address either.
///
/// There is no equivalent in IPv6: a TCP packet to a multicast address is dropped.
#[test]
fn ipv4_tcp_broadcast() {
    tcp_connection_error_to(IPV4, SocketAddr::from((Ipv4Addr::BROADCAST, 80)));
}

/// Depending on the platform and on the destination, the error is reported either immediately (as if
/// there was no route to the destination) or asynchronously. The immediate errors are tested on every
/// platform by the unit tests of the router.
fn tcp_connection_error_to(network: Network, destination: SocketAddr) {
    let mut tcp_client = TcpClient::new(network, 0);
    tcp_client.destination = destination;
    tcp_client.send(SYN, &SYN_OPTIONS, &[]);
    let packet = tcp_client.receive();
    assert_eq!(RST | ACK, packet.flags());
    assert_eq!(tcp_client.sequence_number, packet.acknowledgement_number());
    assert_eq!(network.header_length + 20, packet.raw.len());
}

fn tcp_stray_packet(network: Network) {
    // a packet which does not belong to any connection
    let mut tcp_client = TcpClient::new(network, 12345);
    tcp_client.acknowledgement_number = 0x1234_5678;
    tcp_client.send(ACK, &[], b"abc");
    let packet = tcp_client.receive();
    assert_eq!(RST, packet.flags());
    assert_eq!(0x1234_5678, packet.sequence_number());
    assert_eq!(network.header_length + 20, packet.raw.len());

    // never reply to a RST
    tcp_client.send(RST, &[], &[]);
    tcp_client.client.assert_silent(Duration::from_millis(300));
}

fn tcp_transfer(network: Network) {
    const LENGTH: usize = 200_001;
    let (port, receiver) = start_server(network, |mut stream| {
        stream.write_all(&create_data(LENGTH)).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        read_all(stream)
    });
    let mut tcp_client = TcpClient::connect(network, port);

    // network to client
    let mut data = Vec::new();
    let mut largest = 0;
    loop {
        let packet = tcp_client.receive_in_order();
        assert!(packet.raw.len() <= MTU);
        largest = largest.max(packet.raw.len());
        data.extend(packet.payload());
        if packet.flags() & FIN != 0 {
            break;
        }
    }
    assert!(create_data(LENGTH) == data, "The received data are altered");
    assert_eq!(MTU, largest, "The segments must be as large as possible");

    // client to network, by segments having all the possible alignments
    let data = create_data(50_000);
    let mut sent = 0;
    for size in (1..).step_by(7) {
        let end = data.len().min(sent + size);
        tcp_client.send(ACK | PSH, &[], &data[sent..end]);
        sent = end;
        // wait for the acknowledgement: the relay server never merges the ACK with data here
        while tcp_client.receive().acknowledgement_number() != tcp_client.sequence_number {}
        if sent == data.len() {
            break;
        }
    }
    tcp_client.send(FIN | ACK, &[], &[]);
    let packet = tcp_client.receive();
    assert_eq!(ACK, packet.flags());
    assert_eq!(tcp_client.sequence_number, packet.acknowledgement_number());
    assert!(
        data == receiver.recv_timeout(TIMEOUT).unwrap(),
        "The sent data are altered"
    );
}

/// The SYN/ACK is lost: it is sent again when the client sends its SYN again.
fn tcp_lost_syn_ack(network: Network) {
    let (port, _receiver) = start_server(network, |mut stream| {
        stream.write_all(b"hello").unwrap();
        read_all(stream)
    });
    let mut tcp_client = TcpClient::new(network, port);
    let syn = tcp_client.packet(SYN, &SYN_OPTIONS_SACK, &[]);
    tcp_client.send(SYN, &SYN_OPTIONS_SACK, &[]);
    let expected = tcp_client.receive();
    assert_eq!(SYN | ACK, expected.flags());
    tcp_client.client.send(&syn);
    let packet = tcp_client.receive();
    assert_eq!(SYN | ACK, packet.flags());
    assert_eq!(expected.transport(), packet.transport());

    tcp_client.acknowledgement_number = packet.sequence_number().wrapping_add(1);
    tcp_client.send(ACK, &[], &[]);
    assert_eq!(b"hello", tcp_client.receive_in_order().payload());
}

/// The first ACK is lost (or never sent), so the first packet received after the SYN contains data.
fn tcp_data_in_first_ack(network: Network) {
    let (port, receiver) = start_server(network, read_all);
    let mut tcp_client = TcpClient::new(network, port);
    tcp_client.send(SYN, &SYN_OPTIONS, &[]);
    let packet = tcp_client.receive();
    tcp_client.acknowledgement_number = packet.sequence_number().wrapping_add(1);
    tcp_client.send(ACK | PSH, &[], b"hello");
    let packet = tcp_client.receive();
    assert_eq!(ACK, packet.flags());
    assert_eq!(tcp_client.sequence_number, packet.acknowledgement_number());
    tcp_client.send(FIN | ACK, &[], &[]);
    let data = receiver.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(b"hello"[..], data[..]);
}

/// The client closes its side of the connection: it must still receive the response of the server.
fn tcp_half_close(network: Network) {
    const LENGTH: usize = 2_000_000;
    let (port, receiver) = start_server(network, |mut stream| {
        let request = {
            let mut data = Vec::new();
            stream.read_to_end(&mut data).unwrap();
            data
        };
        // the response is not immediate
        thread::sleep(Duration::from_millis(300));
        stream.write_all(&create_data(LENGTH)).unwrap();
        request
    });
    let mut tcp_client = TcpClient::connect(network, port);
    tcp_client.send(ACK | PSH, &[], b"request");
    tcp_client.send(FIN | ACK, &[], &[]);
    // the request and the FIN are acknowledged, by one or several packets
    let sequence_number = tcp_client.sequence_number;
    loop {
        let packet = tcp_client.receive();
        assert_eq!(ACK, packet.flags());
        assert!(packet.payload().is_empty());
        if packet.acknowledgement_number() == sequence_number {
            break;
        }
    }
    let request = receiver.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(b"request"[..], request[..]);

    let mut data = Vec::new();
    loop {
        let packet = tcp_client.receive_in_order();
        data.extend(packet.payload());
        if packet.flags() & FIN != 0 {
            break;
        }
    }
    assert!(create_data(LENGTH) == data);
    // the connection is closed
    tcp_client.send(ACK, &[], &[]);
    assert_eq!(RST, tcp_client.receive().flags());
}

/// Some data sent by the client are lost: the relay server tells it immediately.
fn tcp_missing_client_data(network: Network) {
    let (port, receiver) = start_server(network, read_all);
    let mut tcp_client = TcpClient::connect(network, port);
    let sequence_number = tcp_client.sequence_number;
    let lost = tcp_client.packet(ACK | PSH, &[], b"hello");
    tcp_client.sequence_number = sequence_number.wrapping_add(5);
    for _ in 0..3 {
        let packet = tcp_client.packet(ACK | PSH, &[], b"world");
        tcp_client.client.send(&packet);
        let packet = tcp_client.receive();
        assert_eq!(ACK, packet.flags());
        assert_eq!(sequence_number, packet.acknowledgement_number());
    }
    // nothing to tell if there are no data
    tcp_client.send(ACK, &[], &[]);
    tcp_client.client.assert_silent(Duration::from_millis(300));

    tcp_client.client.send(&lost);
    tcp_client.receive();
    tcp_client.send(ACK | PSH, &[], b"world");
    tcp_client.receive();
    tcp_client.send(FIN | ACK, &[], &[]);
    let data = receiver.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(b"helloworld"[..], data[..]);
}

/// The packet opening the window of the client is lost: the relay server asks for it.
fn tcp_closed_window(network: Network) {
    let (port, _receiver) = start_server(network, |mut stream| {
        stream.write_all(b"hello").unwrap();
        thread::sleep(Duration::from_millis(200));
        stream.write_all(b"world").unwrap();
        read_all(stream)
    });
    let mut tcp_client = TcpClient::connect(network, port);
    tcp_client.window = 0;
    assert_eq!(b"hello", tcp_client.receive_in_order().payload());
    for _ in 0..2 {
        let probe = tcp_client.receive();
        assert_eq!(ACK, probe.flags());
        assert!(probe.payload().is_empty());
        // it must be outside the window, otherwise the client would not reply
        let expected = tcp_client.acknowledgement_number.wrapping_sub(1);
        assert_eq!(expected, probe.sequence_number());
        // the window is still closed
        tcp_client.send(ACK, &[], &[]);
    }
    tcp_client.window = WINDOW;
    tcp_client.send(ACK, &[], &[]);
    assert_eq!(b"world", tcp_client.receive_in_order().payload());
    // no more probe
    tcp_client.window = 0;
    tcp_client.send(ACK, &[], &[]);
    tcp_client.client.assert_silent(Duration::from_millis(1500));
}

/// Altered packets must be ignored, as if they were lost.
fn altered_packets(network: Network) {
    let (port, receiver) = start_server(network, read_all);
    let mut tcp_client = TcpClient::connect(network, port);
    let packet = tcp_client.packet(ACK | PSH, &[], b"hello");
    for index in [network.header_length + 4, packet.len() - 1] {
        let mut altered = packet.clone();
        altered[index] ^= 1;
        tcp_client.client.send(&altered);
    }
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    let mut altered = udp_packet(source, destination, b"hello");
    *altered.last_mut().unwrap() ^= 1;
    tcp_client.client.send(&altered);
    tcp_client.client.assert_silent(Duration::from_millis(300));

    let packet = udp_packet(source, destination, b"world");
    tcp_client.client.send(&packet);
    let mut buffer = [0u8; 100];
    let length = socket.recv_from(&mut buffer).unwrap().0;
    assert_eq!(b"world", &buffer[..length]);
    tcp_client.send(ACK | PSH, &[], b"hello");
    tcp_client.receive();
    tcp_client.send(FIN | ACK, &[], &[]);
    let data = receiver.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(b"hello"[..], data[..]);
}

/// The packets must not be larger than what the client supports.
fn tcp_client_mss(network: Network) {
    const LENGTH: usize = 100_000;
    // the last ones are used if the option is absent
    let default = if network.device.is_ipv4() { 536 } else { 1220 };
    let options: [(&[u8], usize); 3] = [
        (&[2, 4, 0x03, 0xe8], 1000),
        (&[2, 4, 0, 0], 48),
        (&[], default),
    ];
    for (options, expected) in options {
        let (port, _receiver) = start_server(network, |mut stream| {
            stream.write_all(&create_data(LENGTH)).unwrap();
            read_all(stream)
        });
        let mut tcp_client = TcpClient::connect_with_options(network, port, options);
        let mut data = Vec::new();
        let mut largest = 0;
        while data.len() < LENGTH {
            let packet = tcp_client.receive_in_order();
            largest = largest.max(packet.payload().len());
            data.extend(packet.payload());
        }
        assert!(create_data(LENGTH) == data);
        assert_eq!(expected, largest);
    }
}

/// A RST which does not have the expected sequence number must be confirmed (RFC 5961).
fn tcp_unexpected_rst(network: Network) {
    let (port, _receiver) = start_server(network, read_all);
    let mut tcp_client = TcpClient::connect(network, port);
    let sequence_number = tcp_client.sequence_number;
    tcp_client.sequence_number = sequence_number.wrapping_add(100);
    tcp_client.send(RST, &[], &[]);
    let packet = tcp_client.receive();
    assert_eq!(ACK, packet.flags());
    assert_eq!(sequence_number, packet.acknowledgement_number());
    // outside the window
    for offset in [-1, 1_000_000] {
        tcp_client.sequence_number = sequence_number.wrapping_add_signed(offset);
        tcp_client.send(RST, &[], &[]);
    }
    tcp_client.client.assert_silent(Duration::from_millis(300));
    // the connection still works
    tcp_client.sequence_number = sequence_number;
    tcp_client.send(ACK | PSH, &[], b"hello");
    assert_eq!(ACK, tcp_client.receive().flags());
    // the expected one closes it
    tcp_client.send(RST, &[], &[]);
    tcp_client.send(ACK | PSH, &[], b"world");
    assert_eq!(RST, tcp_client.receive().flags() & RST);
}

/// Create an ICMP or ICMPv6 echo request.
fn echo_request(network: Network, destination: IpAddr, sequence: u8, data: &[u8]) -> Vec<u8> {
    let (protocol, message_type) = if destination.is_ipv4() {
        (1, 8)
    } else {
        (58, 128)
    };
    let mut message = vec![message_type, 0, 0, 0, 0x12, 0x34, 0, sequence];
    message.extend(data);
    let sum = icmp_checksum(network.device, destination, &message);
    message[2..4].copy_from_slice(&sum.to_be_bytes());
    ip_packet(network.device, destination, protocol, &message)
}

fn icmp_checksum(source: IpAddr, destination: IpAddr, message: &[u8]) -> u16 {
    if source.is_ipv4() {
        checksum(&[message])
    } else {
        transport_checksum(source, destination, 58, message)
    }
}

fn ping(network: Network) {
    let mut client = Client::connect();
    for (sequence, length) in [(1, 56), (2, 0), (3, 10_001)] {
        let data = create_data(length);
        client.send(&echo_request(network, network.host, sequence, &data));
        let packet = client.receive();
        assert_eq!(
            (network.host, network.device),
            (packet.source, packet.destination)
        );
        let message = packet.transport();
        let reply_type = if network.device.is_ipv4() { 0 } else { 129 };
        assert_eq!([reply_type, 0], message[..2]);
        assert_eq!([0x12, 0x34, 0, sequence], message[4..8]);
        assert!(data == message[8..]);
        assert_eq!(0, icmp_checksum(network.host, network.device, message));
    }

    // no reply from an address which does not exist, but this does not block the other ones
    let unreachable = if network.device.is_ipv4() {
        "192.0.2.1"
    } else {
        "2001:db8::1"
    };
    client.send(&echo_request(
        network,
        unreachable.parse().unwrap(),
        1,
        b"hello",
    ));
    client.send(&echo_request(network, network.host, 2, b"world"));
    assert_eq!(b"world", &client.receive().transport()[8..]);
    client.assert_silent(Duration::from_millis(300));

    // several ones at the same time
    for sequence in 0..20 {
        client.send(&echo_request(network, network.host, sequence, b"hello"));
    }
    let mut received: Vec<_> = (0..20).map(|_| client.receive().transport()[7]).collect();
    received.sort_unstable();
    assert_eq!((0..20).collect::<Vec<_>>(), received);
}

/// Split an IP packet into fragments containing at most `length` bytes.
fn fragments(network: Network, packet: &[u8], length: usize) -> Vec<Vec<u8>> {
    let (header, data) = packet.split_at(network.header_length);
    let mut fragments = Vec::new();
    for (i, part) in data.chunks(length).enumerate() {
        let offset = (i * length) as u16;
        let more = usize::from(offset) + part.len() < data.len();
        fragments.push(if network.device.is_ipv4() {
            let mut raw = ip_packet(network.device, network.host, header[9], part);
            let flags = if more { 0x2000 } else { 0 };
            raw[6..8].copy_from_slice(&((offset / 8) | flags).to_be_bytes());
            raw[10..12].fill(0);
            let sum = checksum(&[&raw[..20]]);
            raw[10..12].copy_from_slice(&sum.to_be_bytes());
            raw
        } else {
            let mut transport = vec![header[6], 0];
            transport.extend((offset | u16::from(more)).to_be_bytes());
            transport.extend([0, 0, 0, 1]);
            transport.extend(part);
            ip_packet(network.device, network.host, 44, &transport)
        });
    }
    fragments
}

/// The fragments sent by the client are reassembled.
fn fragmented_packets(network: Network) {
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    let mut client = Client::connect();
    let mut buffer = vec![0u8; 65536];
    for (length, fragment_length) in [(9, 8), (20_000, 16_336), (65_507, 1480)] {
        let data = create_data(length);
        let packet = udp_packet(source, destination, &data);
        let mut fragments = fragments(network, &packet, fragment_length);
        assert!(fragments.len() > 1);
        // the last one first
        fragments.rotate_right(1);
        for fragment in &fragments {
            client.send(fragment);
        }
        let received = socket.recv_from(&mut buffer).unwrap().0;
        assert!(data == buffer[..received]);
    }

    // TCP
    let (port, receiver) = start_server(network, read_all);
    let mut tcp_client = TcpClient::connect(network, port);
    let data = create_data(3000);
    let packet = tcp_client.packet(ACK | PSH, &[], &data);
    for fragment in fragments(network, &packet, 1000) {
        tcp_client.client.send(&fragment);
    }
    tcp_client.sequence_number = tcp_client.sequence_number.wrapping_add(3000);
    let sequence_number = tcp_client.sequence_number;
    assert_eq!(
        sequence_number,
        tcp_client.receive().acknowledgement_number()
    );
    tcp_client.send(FIN | ACK, &[], &[]);
    assert!(data == receiver.recv_timeout(TIMEOUT).unwrap());
}

/// The fragments which are invalid or do not form a whole packet are not relayed.
#[test]
fn ipv4_invalid_fragments() {
    let socket = UdpSocket::bind((IPV4.localhost, 0)).unwrap();
    let source = SocketAddr::new(IPV4.device, 40000);
    let destination = SocketAddr::new(IPV4.host, socket.local_addr().unwrap().port());
    let mut client = Client::connect();
    // the first fragment (more fragments), one in the middle, the last one
    for flags_and_offset in [0x2000u16, 0x2001, 0x0002] {
        let mut packet = udp_packet(source, destination, b"hello");
        packet[6..8].copy_from_slice(&flags_and_offset.to_be_bytes());
        packet[10..12].fill(0);
        let sum = checksum(&[&packet[..20]]);
        packet[10..12].copy_from_slice(&sum.to_be_bytes());
        client.send(&packet);
    }
    client.assert_silent(Duration::from_millis(300));
    socket.set_nonblocking(true).unwrap();
    assert!(socket.recv_from(&mut [0u8; 100]).is_err());

    // "don't fragment" does not make the packet a fragment
    socket.set_nonblocking(false).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut packet = udp_packet(source, destination, b"hello");
    packet[6..8].copy_from_slice(&0x4000u16.to_be_bytes());
    client.send(&packet);
    let mut buffer = [0u8; 100];
    assert_eq!(5, socket.recv_from(&mut buffer).unwrap().0);
}

/// A packet is lost, but not the following ones: the duplicate ACKs trigger its retransmission.
fn tcp_retransmission_after_duplicate_acks(network: Network) {
    const LENGTH: usize = 500_000;
    let (port, _receiver) = start_server(network, |mut stream| {
        stream.write_all(&create_data(LENGTH)).unwrap();
        read_all(stream)
    });
    let mut tcp_client = TcpClient::connect(network, port);
    let transfer = tcp_client.receive_with_losses(LENGTH, false, |count| count == 2);
    assert!(create_data(LENGTH) == transfer.data);
    assert_eq!(1, transfer.lost);
    assert!(transfer.retransmitted > 0);
    // far before the timeout
    let delay = transfer.first_retransmission.unwrap() - transfer.first_loss.unwrap();
    assert!(delay < Duration::from_millis(400), "{:?}", delay);
}

/// Only the lost packets are sent again, not the ones following them.
fn tcp_retransmission_of_lost_packets_only(network: Network) {
    const LENGTH: usize = 2_000_000;
    // the last packets are received, so that every loss is detected without timeout
    let is_lost = |count| count % 20 == 3 && count < 100;
    for options in [&SYN_OPTIONS[..], &SYN_OPTIONS_SACK] {
        let (port, _receiver) = start_server(network, |mut stream| {
            stream.write_all(&create_data(LENGTH)).unwrap();
            read_all(stream)
        });
        let mut tcp_client = TcpClient::connect_with_options(network, port, options);
        // limit the number of packets in transit
        tcp_client.window = 0x1000;
        tcp_client.send(ACK, &[], &[]);
        let sack = options.len() > SYN_OPTIONS.len();
        let transfer = tcp_client.receive_with_losses(LENGTH, sack, is_lost);
        assert!(create_data(LENGTH) == transfer.data);
        assert_eq!(5, transfer.lost);
        assert_eq!(5, transfer.retransmitted, "SACK: {sack}");
    }
}

/// Many packets are lost, including some retransmitted ones.
fn tcp_retransmission_of_many_packets(network: Network) {
    const LENGTH: usize = 2_000_000;
    let (port, _receiver) = start_server(network, |mut stream| {
        stream.write_all(&create_data(LENGTH)).unwrap();
        read_all(stream)
    });
    let mut tcp_client = TcpClient::connect(network, port);
    let transfer = tcp_client.receive_with_losses(LENGTH, false, |count| count % 11 == 10);
    assert!(create_data(LENGTH) == transfer.data);
    assert!(transfer.lost > 10);
    assert!(transfer.retransmitted >= transfer.lost);
}

/// The client does not acknowledge anything: the data, then the FIN, are sent again.
fn tcp_retransmission_after_timeout(network: Network) {
    let (port, _receiver) = start_server(network, |mut stream| {
        stream.write_all(b"hello").unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        read_all(stream)
    });
    let mut tcp_client = TcpClient::connect(network, port);

    let assert_data_then_fin = |tcp_client: &mut TcpClient| {
        let packet = tcp_client.receive();
        assert_eq!(tcp_client.acknowledgement_number, packet.sequence_number());
        assert_eq!(b"hello", packet.payload());
        let packet = tcp_client.receive();
        assert_eq!(FIN | ACK, packet.flags());
        let offset = packet
            .sequence_number()
            .wrapping_sub(tcp_client.acknowledgement_number);
        assert_eq!(5, offset);
    };
    assert_data_then_fin(&mut tcp_client);
    let start = Instant::now();
    assert_data_then_fin(&mut tcp_client);
    assert!(start.elapsed() >= Duration::from_millis(400));

    // once the data are acknowledged, only the FIN is sent again
    tcp_client.acknowledgement_number = tcp_client.acknowledgement_number.wrapping_add(5);
    tcp_client.send(ACK, &[], &[]);
    let packet = tcp_client.receive_in_order();
    assert_eq!(FIN | ACK, packet.flags());
    assert!(packet.payload().is_empty());
    tcp_client.client.assert_silent(Duration::from_millis(1500));
}

fn udp_echo(network: Network) {
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    let mut client = Client::connect();
    let mut buffer = [0u8; 0x10000];
    // even and odd lengths, smaller and larger than the MTU
    for length in [1, 2, 3, 100, 1471, 1472, 9001, 20000] {
        let data = create_data(length);
        client.send(&udp_packet(source, destination, &data));
        let (received, peer) = socket.recv_from(&mut buffer).unwrap();
        assert!(data == buffer[..received]);

        let mut reply = data.clone();
        reply.reverse();
        socket.send_to(&reply, peer).unwrap();
        let packet = client.receive();
        assert_eq!(UDP, packet.protocol);
        assert_eq!(destination, packet.source());
        assert_eq!(source, packet.destination());
        assert_eq!(8 + length, packet.u16_at(4) as usize);
        assert!(reply == packet.payload());
    }
}

/// Largest datagrams that UDP allows, in both directions.
fn udp_maximum_length(network: Network) {
    let max_length = match network.device {
        // the maximum length of the packet is 65535 bytes
        IpAddr::V4(_) => 65535 - 20 - 8,
        // it does not include the IP header
        IpAddr::V6(_) => 65535 - 8,
    };
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    let mut client = Client::connect();
    let mut buffer = [0u8; 0x10000];
    let data = create_data(max_length);
    for _ in 0..3 {
        client.send(&udp_packet(source, destination, &data));
        let (received, peer) = socket.recv_from(&mut buffer).unwrap();
        assert!(data == buffer[..received]);
        socket.send_to(&data, peer).unwrap();
        let packet = client.receive();
        assert_eq!(network.header_length + 8 + max_length, packet.raw.len());
        assert!(data == packet.payload());
    }
}

/// The packets are received by the relay server in as many reads as possible.
fn partial_reads(network: Network) {
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    let mut client = Client::connect();
    let mut buffer = [0u8; 0x10000];
    for payload in [&b"first"[..], b"", b"third packet"] {
        for byte in udp_packet(source, destination, payload) {
            client.send(&[byte]);
            thread::sleep(Duration::from_millis(1));
        }
        let (received, _) = socket.recv_from(&mut buffer).unwrap();
        assert_eq!(payload, &buffer[..received]);
    }
}

/// Check that packets are still relayed.
fn assert_relayed(client: &mut Client, network: Network) {
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    client.send(&udp_packet(source, destination, b"ping"));
    let mut buffer = [0u8; 100];
    let (received, peer) = socket.recv_from(&mut buffer).unwrap();
    assert_eq!(b"ping", &buffer[..received]);
    socket.send_to(b"pong", peer).unwrap();
    assert_eq!(b"pong", client.receive().payload());
}

/// The boundaries of the packets are lost: the client must connect again.
fn invalid_stream(network: Network) {
    let mut other_client = Client::connect();
    for invalid in [&[0x12, 0x34, 0x56, 0x78][..], &[0x45, 0, 0, 19]] {
        let mut client = Client::connect();
        assert_relayed(&mut client, network);
        client.send(invalid);
        let err = client.try_receive().err().expect("Unexpected packet");
        assert!(
            err.kind() != io::ErrorKind::WouldBlock && err.kind() != io::ErrorKind::TimedOut,
            "The connection must be closed"
        );

        assert_relayed(&mut Client::connect(), network);
    }
    // nothing changes for the other clients
    assert_relayed(&mut other_client, network);
}

/// The headers are malformed, but not the length of the packet: only these packets are dropped.
fn malformed_packets(network: Network) {
    let mut client = Client::connect();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, 12345);
    let valid = udp_packet(source, destination, &[0u8; 40]);

    let mut malformed = Vec::new();
    // too short to contain the transport header
    for (protocol, header_length) in [(UDP, 8), (TCP, 20)] {
        for length in 0..header_length {
            let transport = vec![0u8; length];
            malformed.push(ip_packet(
                source.ip(),
                destination.ip(),
                protocol,
                &transport,
            ));
        }
    }
    // the length of the TCP header is lower than the minimum, or exceeds the packet
    for data_offset in [0, 4, 6, 15] {
        let mut transport = vec![0u8; 20];
        transport[12] = data_offset << 4;
        transport[13] = SYN;
        malformed.push(ip_packet(source.ip(), destination.ip(), TCP, &transport));
    }
    if network.device.is_ipv4() {
        // the length of the IPv4 header is lower than the minimum, or exceeds the packet
        for header_length in [0, 4] {
            let mut packet = valid.clone();
            packet[0] = 4 << 4 | header_length;
            malformed.push(packet);
        }
        let mut packet = ip_packet(source.ip(), destination.ip(), UDP, &[0; 8]);
        packet[0] = 4 << 4 | 15;
        malformed.push(packet);
    }
    for packet in malformed {
        client.send(&packet);
    }
    assert_relayed(&mut client, network);
}

/// Everything which is neither TCP nor UDP, or which must not leave the link of the device, must be
/// dropped without any side effect.
fn unsupported_packets(network: Network) {
    let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
    let source = SocketAddr::new(network.device, 40000);
    let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
    let datagram = &udp_packet(source, destination, b"hello")[40..];

    let mut client = Client::connect();
    // ICMPv6: echo request
    let echo_request = [128, 0, 0, 0, 0, 1, 0, 1];
    client.send(&ip_packet(source.ip(), destination.ip(), 58, &echo_request));
    // a datagram preceded by an extension header (hop-by-hop, routing, destination options)
    for next_header in [0, 43, 60] {
        let transport = [&[UDP, 0, 1, 4, 0, 0, 0, 0], datagram].concat();
        client.send(&ip_packet(
            source.ip(),
            destination.ip(),
            next_header,
            &transport,
        ));
    }
    // the first fragment, then the second one
    for offset in [1, 8 << 3] {
        let transport = [&[UDP, 0, 0, offset, 0, 0, 0, 1], datagram].concat();
        client.send(&ip_packet(source.ip(), destination.ip(), 44, &transport));
    }
    // no next header
    client.send(&ip_packet(source.ip(), destination.ip(), 59, &[]));
    // multicast, link-local and unspecified destinations
    for ip in ["ff02::fb", "fe80::1", "::"] {
        let destination = SocketAddr::new(ip.parse().unwrap(), destination.port());
        client.send(&udp_packet(source, destination, b"hello"));
        let mut tcp_client = TcpClient::new(network, 1234);
        tcp_client.destination = destination;
        client.send(&tcp_client.packet(SYN, &SYN_OPTIONS, &[]));
    }
    client.assert_silent(Duration::from_millis(500));
    socket.set_nonblocking(true).unwrap();
    assert!(socket.recv_from(&mut [0u8; 100]).is_err());

    // the following packets are not affected
    assert_relayed(&mut client, network);
}

/// The packets of both IP versions share the same connection to the relay server.
#[test]
fn both_versions() {
    let create_socket = |network: Network| {
        let socket = UdpSocket::bind((network.localhost, 0)).unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        socket
    };
    let networks = [IPV4, IPV6];
    let sockets = networks.map(create_socket);
    let mut client = Client::connect();
    let mut buffer = [0u8; 2000];
    for i in 0..50 {
        // several packets of both versions in a single write
        let payload = create_data(20 * i);
        let mut stream = Vec::new();
        for (network, socket) in networks.iter().zip(&sockets) {
            let source = SocketAddr::new(network.device, 40000);
            let destination = SocketAddr::new(network.host, socket.local_addr().unwrap().port());
            stream.extend(udp_packet(source, destination, &payload));
        }
        client.send(&stream);
        for (network, socket) in networks.iter().zip(&sockets) {
            let (received, peer) = socket.recv_from(&mut buffer).unwrap();
            assert_eq!(payload, &buffer[..received]);
            socket.send_to(&payload, peer).unwrap();
            let packet = client.receive();
            assert_eq!(network.host, packet.source);
            assert_eq!(payload, packet.payload());
        }
    }
}

/// The usage journal counts what happens, but it must not reveal anything else.
///
/// The other tests are executed at the same time with the same relay server, so they may increase the
/// counters, and the journal also contains their events.
#[test]
fn journal_content() {
    for network in [IPV4, IPV6] {
        tcp_refused(network);
        tcp_retransmission_after_duplicate_acks(network);
        tcp_retransmission_after_timeout(network);
        udp_echo(network);
        altered_packets(network);
        malformed_packets(network);
        fragmented_packets(network);
        ping(network);
        invalid_stream(network);
    }
    journal::stop(journal::StopReason::Interrupted);

    let directory = journal_directory();
    let content: String = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    fs::remove_dir_all(directory).unwrap();

    // the only strings which are not a constant name are listed here
    let version = format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"));
    let system = format!(
        "\"os\":\"{}\",\"arch\":\"{}\"",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let mut counters = HashMap::new();
    let mut events = Vec::new();
    for line in content.lines() {
        let line = line.replace(&version, "\"version\":0");
        let line = line.replace(&system, "\"os\":0");
        let (time, fields) = line
            .strip_prefix("{\"t\":\"")
            .and_then(|line| line.strip_suffix('}')?.split_once("\",\"e\":\""))
            .unwrap_or_else(|| panic!("Invalid line: {}", line));
        let format: String = time
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!("0000-00-00T00:00:00Z", format);
        let (event, fields) = fields.split_once('"').unwrap();
        events.push(event.to_string());
        for field in fields.split(',').skip(1) {
            // neither the keys nor the values may contain a digit or a separator, unless the value is
            // a number: in particular, there is no address, port, name nor serial
            let (key, value) = field.split_once(':').unwrap();
            let is_name = |text: &str| {
                text.strip_prefix('"')
                    .and_then(|text| text.strip_suffix('"'))
                    .is_some_and(|text| text.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
            };
            assert!(is_name(key) || key == "\"ipv6\"", "{}", line);
            match value.parse::<u64>() {
                Ok(value) if event == "minute" => {
                    *counters
                        .entry(key.trim_matches('"').to_string())
                        .or_insert(0) += value;
                }
                Ok(_) => (),
                Err(_) => assert!(is_name(value) || value == "true", "{}", line),
            }
        }
    }

    assert_eq!("start", events[0]);
    assert_eq!("stop", events.last().unwrap());
    for event in ["client_connected", "client_disconnected", "minute", "error"] {
        assert!(events.iter().any(|name| name == event), "{}", event);
    }
    // at least what is done above
    for (name, minimum) in [
        ("down_bytes", 1_000_000),
        ("down_packets", 100),
        ("up_bytes", 100_000),
        ("up_packets", 100),
        ("tcp_opened", 6),
        ("tcp_failed", 2),
        ("data_packets", 60),
        ("resent_fast", 2),
        ("resent_timeout", 2),
        ("bad_checksum", 6),
        ("ignored", 2),
        ("reassembled", 2),
        ("pings", 2),
    ] {
        assert!(counters[name] >= minimum, "{}: {}", name, counters[name]);
    }
}

macro_rules! tests {
    ($module:ident, $network:expr, $($name:ident),+ $(,)?) => {
        mod $module {
            $(
                #[test]
                fn $name() {
                    super::$name($network);
                }
            )+
        }
    };
}

tests!(
    ipv4,
    super::IPV4,
    tcp_syn_ack,
    tcp_refused,
    tcp_connection_error,
    tcp_stray_packet,
    tcp_transfer,
    tcp_lost_syn_ack,
    tcp_data_in_first_ack,
    tcp_half_close,
    tcp_missing_client_data,
    tcp_closed_window,
    tcp_client_mss,
    tcp_unexpected_rst,
    altered_packets,
    fragmented_packets,
    ping,
    tcp_retransmission_after_duplicate_acks,
    tcp_retransmission_of_lost_packets_only,
    tcp_retransmission_of_many_packets,
    tcp_retransmission_after_timeout,
    udp_echo,
    udp_maximum_length,
    partial_reads,
    invalid_stream,
    malformed_packets,
);

tests!(
    ipv6,
    super::IPV6,
    tcp_syn_ack,
    tcp_refused,
    tcp_connection_error,
    tcp_stray_packet,
    tcp_transfer,
    tcp_lost_syn_ack,
    tcp_data_in_first_ack,
    tcp_half_close,
    tcp_missing_client_data,
    tcp_closed_window,
    tcp_client_mss,
    tcp_unexpected_rst,
    altered_packets,
    fragmented_packets,
    ping,
    tcp_retransmission_after_duplicate_acks,
    tcp_retransmission_of_lost_packets_only,
    tcp_retransmission_of_many_packets,
    tcp_retransmission_after_timeout,
    udp_echo,
    udp_maximum_length,
    partial_reads,
    invalid_stream,
    malformed_packets,
    unsupported_packets,
);
