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

use log::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::rc::{Rc, Weak};
use std::time::Instant;

use super::binary;
use super::client::{Client, ClientChannel};
use super::connection::{Connection, ConnectionId};
use super::ip_packet::IpPacket;
use super::ipv4_header::Protocol;
use super::ping::{EchoRequest, Pinger};
use super::reassembler::{Fragment, Reassembler};
use super::selector::Selector;
use super::stats::COUNTERS;
use super::tcp_connection::TcpConnection;
use super::transport_header::TransportHeaderData;
use super::udp_connection::UdpConnection;

const TAG: &str = "Router";

type ConnectionFactory = fn(
    &mut Selector,
    ConnectionId,
    Weak<RefCell<Client>>,
    &IpPacket,
) -> io::Result<Rc<RefCell<dyn Connection>>>;

pub struct Router {
    client: Weak<RefCell<Client>>,
    // only replaced by the tests
    connection_factory: ConnectionFactory,
    connections: Vec<Rc<RefCell<dyn Connection>>>,
    connections_by_id: HashMap<ConnectionId, usize>,
    reassembler: Reassembler,
    pinger: Pinger,
}

impl Router {
    pub fn new() -> Self {
        Self {
            client: Weak::new(),
            connection_factory: Self::create_connection,
            connections: Vec::new(),
            connections_by_id: HashMap::new(),
            reassembler: Reassembler::default(),
            pinger: Pinger::new(),
        }
    }

    // expose client initialization after construction to break cyclic initialization dependencies
    pub fn set_client(&mut self, client: Weak<RefCell<Client>>) {
        self.client = client;
    }

    pub fn send_to_network(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        if !ip_packet.has_valid_checksums() {
            // the client will send it again if necessary, as if it were lost
            warn!(target: TAG, "Dropping a packet having an invalid checksum");
            COUNTERS.bad_checksum.increment();
            return;
        }
        let id = match ConnectionId::from_packet(ip_packet) {
            Some(id) => id,
            None => {
                self.handle_other_packet(selector, client_channel, ip_packet);
                return;
            }
        };
        if !Self::is_routable(ip_packet) {
            debug!(target: TAG, "Dropping packet to a link-local destination: {}", id);
            COUNTERS.ignored.increment();
            return;
        }
        let index = match self.find_index(&id) {
            Some(index) => index,
            None => {
                if !Self::may_open_connection(ip_packet) {
                    debug!(
                        target: TAG,
                        "Rejecting a TCP packet which does not belong to any connection"
                    );
                    TcpConnection::reject(selector, client_channel, ip_packet);
                    return;
                }
                match (self.connection_factory)(selector, id, self.client.clone(), ip_packet) {
                    Ok(connection) => self.add(id, connection),
                    Err(err) => {
                        error!(target: TAG, "Cannot create route, dropping packet: {}", err);
                        if id.protocol() == Protocol::Tcp {
                            COUNTERS.tcp_failed.increment();
                            // Typically, there is no route to the destination. The applications must
                            // know it immediately, instead of waiting for a timeout. In particular,
                            // they may then use the other IP version.
                            TcpConnection::reject(selector, client_channel, ip_packet);
                        }
                        return;
                    }
                }
            }
        };

        let closed = {
            let mut connection = self.connections[index].borrow_mut();
            connection.send_to_network(selector, client_channel, ip_packet);
            if connection.is_closed() {
                debug!(
                    target: TAG,
                    "Removing connection from router: {}",
                    connection.id()
                );
                true
            } else {
                false
            }
        };
        if closed {
            // the connection is closed, remove it
            self.connections.swap_remove(index);
            self.reindex_after_swap_remove(index);
        }
    }

    /// Handle a packet which is neither TCP nor UDP, or which is only a fragment.
    // Not inlined, this makes the TCP transfers slower.
    #[cold]
    #[inline(never)]
    fn handle_other_packet(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        if let Some(fragment) = Fragment::parse(ip_packet.raw()) {
            if let Some(mut raw) = self.reassembler.add(fragment, Instant::now()) {
                COUNTERS.reassembled.increment();
                match IpPacket::parse(&mut raw) {
                    // it is not a fragment anymore, so this is not recursive
                    Some(ip_packet) => self.send_to_network(selector, client_channel, &ip_packet),
                    None => {
                        warn!(target: TAG, "Dropping malformed fragmented packet");
                        COUNTERS.ignored.increment();
                    }
                }
            }
            return;
        }
        match EchoRequest::parse(ip_packet) {
            Some(request) if Self::is_routable(ip_packet) => {
                self.pinger.send(request, selector.waker());
            }
            _ => {
                COUNTERS.ignored.increment();
                Self::log_unsupported_packet(ip_packet);
            }
        }
    }

    /// Indicate whether a packet which does not belong to a known connection may open one.
    ///
    /// No connection to the network must be opened for a TCP packet without the SYN flag (typically
    /// received after its connection has been closed).
    fn may_open_connection(ip_packet: &IpPacket) -> bool {
        match ip_packet.transport_header_data() {
            Some(TransportHeaderData::Tcp(tcp_header_data)) => tcp_header_data.is_syn(),
            _ => true,
        }
    }

    /// Indicate whether the destination has a meaning outside the link of the device.
    ///
    /// The system sends IPv6 packets to multicast and link-local addresses on the VPN interface.
    fn is_routable(ip_packet: &IpPacket) -> bool {
        match ip_packet.destination() {
            IpAddr::V4(_) => true,
            IpAddr::V6(destination) => {
                !destination.is_multicast()
                    && !destination.is_unicast_link_local()
                    && !destination.is_unspecified()
            }
        }
    }

    fn log_unsupported_packet(ip_packet: &IpPacket) {
        match *ip_packet {
            IpPacket::V4(_) => warn!(target: TAG, "Dropping invalid packet"),
            // This is expected: the system regularly sends ICMPv6 packets. The extension headers
            // are not supported (except the fragments).
            IpPacket::V6(ref ipv6_packet) => debug!(
                target: TAG,
                "Dropping unsupported IPv6 packet (next header: {})",
                ipv6_packet.ipv6_header_data().next_header()
            ),
        }
        if log_enabled!(target: TAG, Level::Trace) {
            trace!(
                target: TAG,
                "{}",
                binary::build_packet_string(ip_packet.raw())
            );
        }
    }

    fn add(&mut self, id: ConnectionId, connection: Rc<RefCell<dyn Connection>>) -> usize {
        let index = self.connections.len();
        self.connections.push(connection);
        self.connections_by_id.insert(id, index);
        index
    }

    fn create_connection(
        selector: &mut Selector,
        id: ConnectionId,
        client: Weak<RefCell<Client>>,
        ip_packet: &IpPacket,
    ) -> io::Result<Rc<RefCell<dyn Connection>>> {
        let (ip_header, transport_header) = ip_packet.headers();
        let transport_header = transport_header.expect("No transport");
        match id.protocol() {
            Protocol::Tcp => Ok(TcpConnection::create(
                selector,
                id,
                client,
                ip_header,
                transport_header,
            )?),
            Protocol::Udp => Ok(UdpConnection::create(
                selector,
                id,
                client,
                ip_header,
                transport_header,
            )?),
            p => Err(io::Error::other(format!("Unsupported protocol: {:?}", p))),
        }
    }

    fn find_index(&self, id: &ConnectionId) -> Option<usize> {
        self.connections_by_id.get(id).copied()
    }

    pub fn remove(&mut self, connection: &dyn Connection) {
        let index = self
            .connections
            .iter()
            .position(|item| {
                // compare (thin) pointers to find the connection to remove
                binary::ptr_data_eq(connection, item.as_ptr())
            })
            .expect("Removing an unknown connection");
        debug!(
            target: TAG,
            "Self-removing connection from router: {}",
            connection.id()
        );
        self.connections.swap_remove(index);
        self.reindex_after_swap_remove(index);
    }

    pub fn clear(&mut self, selector: &mut Selector) {
        for connection in &mut self.connections {
            connection.borrow_mut().close(selector);
        }
        self.connections.clear();
        self.connections_by_id.clear();
    }

    pub fn clean_expired_connections(&mut self, selector: &mut Selector) {
        // remove the last items first, otherwise i might not be less than len() on swap_remove(i)
        for i in (0..self.connections.len()).rev() {
            let expired = {
                let mut connection = self.connections[i].borrow_mut();
                if connection.is_expired() {
                    debug!(
                        target: TAG,
                        "Removing expired connection from router: {}",
                        connection.id()
                    );
                    connection.close(selector);
                    true
                } else {
                    false
                }
            };
            if expired {
                self.connections.swap_remove(i);
                self.reindex_after_swap_remove(i);
            }
        }
    }

    pub fn send_ping_replies(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
    ) {
        while let Some(mut raw) = self.pinger.next_reply() {
            let ip_packet = IpPacket::parse(&mut raw).expect("Invalid reply");
            if let Err(err) = client_channel.send_datagram_to_client(selector, &ip_packet) {
                debug!(target: TAG, "Cannot send a ping reply, dropping it: {}", err);
            }
        }
    }

    /// Called periodically, to handle the timeouts of the connections.
    pub fn tick(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        now: Instant,
    ) {
        self.reassembler.clean_expired(now);
        // remove the last items first, otherwise i might not be less than len() on swap_remove(i)
        for i in (0..self.connections.len()).rev() {
            let closed = {
                let mut connection = self.connections[i].borrow_mut();
                connection.tick(selector, client_channel, now);
                connection.is_closed()
            };
            if closed {
                self.connections.swap_remove(i);
                self.reindex_after_swap_remove(i);
            }
        }
    }

    fn reindex_after_swap_remove(&mut self, removed_index: usize) {
        self.connections_by_id
            .retain(|_, index| *index != removed_index);
        if removed_index < self.connections.len() {
            let moved_id = *self.connections[removed_index].borrow().id();
            self.connections_by_id.insert(moved_id, removed_index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::tcp_header::{FLAG_ACK, FLAG_RST, FLAG_SYN};
    use mio::net::TcpStream;
    use mio::Events;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(10);
    const SEQUENCE_NUMBER: u32 = 0x1234_5678;

    fn create_packet(ipv6: bool, protocol: Protocol, transport: &[u8]) -> Vec<u8> {
        let protocol = match protocol {
            Protocol::Tcp => 6,
            Protocol::Udp => 17,
            Protocol::Other => panic!("Unexpected protocol"),
        };
        let mut packet = if ipv6 {
            let mut header = vec![0x60, 0, 0, 0, 0, transport.len() as u8, protocol, 64];
            for last in [2, 3] {
                header.extend([0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, last]);
            }
            header
        } else {
            let length = 20 + transport.len() as u8;
            let header = [0x45, 0, 0, length, 0, 0, 0, 0, 64, protocol, 0, 0];
            [&header[..], &[10, 0, 0, 2], &[10, 0, 0, 3]].concat()
        };
        packet.extend(transport);
        IpPacket::parse(&mut packet).unwrap().compute_checksums();
        packet
    }

    /// The error is reported while the connection is being created, typically because there is no
    /// route to the destination. It depends on the platform, so it is simulated here (the asynchronous
    /// errors are tested by `tests/packets.rs`).
    fn connection_which_cannot_be_created(ipv6: bool) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut selector = Selector::create().unwrap();
        let client = Client::create(0, &mut selector, stream, Box::new(|_: &Client| ())).unwrap();
        client.borrow_mut().router().connection_factory =
            |_, _, _, _| Err(io::ErrorKind::NetworkUnreachable.into());

        // there is no response to a datagram
        let udp = [0x9c, 0x40, 0, 80, 0, 8, 0, 0];
        peer.write_all(&create_packet(ipv6, Protocol::Udp, &udp))
            .unwrap();
        let mut tcp = vec![0x9c, 0x40, 0, 80];
        tcp.extend(SEQUENCE_NUMBER.to_be_bytes());
        tcp.extend([0, 0, 0, 0, 0x50, FLAG_SYN as u8, 0xff, 0xff, 0, 0, 0, 0]);
        peer.write_all(&create_packet(ipv6, Protocol::Tcp, &tcp))
            .unwrap();

        let header_length = if ipv6 { 40 } else { 20 };
        // the relay server first sends the id of the client
        let mut received = vec![0u8; 4 + header_length + 20];
        let mut length = 0;
        let mut events = Events::with_capacity(16);
        let deadline = Instant::now() + TIMEOUT;
        peer.set_nonblocking(true).unwrap();
        while length < received.len() {
            assert!(Instant::now() < deadline, "Only {} bytes received", length);
            match selector.poll(&mut events, Some(Duration::from_millis(10))) {
                Ok(()) => selector.run_handlers(&events),
                Err(err) => assert_eq!(io::ErrorKind::Interrupted, err.kind()),
            }
            match peer.read(&mut received[length..]) {
                Ok(r) => length += r,
                Err(err) => assert_eq!(io::ErrorKind::WouldBlock, err.kind()),
            }
        }

        let packet = &received[4..];
        assert_eq!(if ipv6 { 0x60 } else { 0x45 }, packet[0]);
        let tcp = &packet[header_length..];
        // the source and the destination are swapped
        assert_eq!([0, 80, 0x9c, 0x40], tcp[..4]);
        assert_eq!((SEQUENCE_NUMBER + 1).to_be_bytes(), tcp[8..12]);
        assert_eq!((FLAG_RST | FLAG_ACK) as u8, tcp[13]);
        assert!(client.borrow_mut().router().connections.is_empty());
    }

    #[test]
    fn ipv4_connection_which_cannot_be_created() {
        connection_which_cannot_be_created(false);
    }

    #[test]
    fn ipv6_connection_which_cannot_be_created() {
        connection_which_cannot_be_created(true);
    }
}
