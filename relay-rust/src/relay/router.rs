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
use super::selector::Selector;
use super::tcp_connection::TcpConnection;
use super::transport_header::TransportHeaderData;
use super::udp_connection::UdpConnection;

const TAG: &str = "Router";

pub struct Router {
    client: Weak<RefCell<Client>>,
    connections: Vec<Rc<RefCell<dyn Connection>>>,
    connections_by_id: HashMap<ConnectionId, usize>,
}

impl Router {
    pub fn new() -> Self {
        Self {
            client: Weak::new(),
            connections: Vec::new(),
            connections_by_id: HashMap::new(),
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
        let id = match ConnectionId::from_packet(ip_packet) {
            Some(id) => id,
            None => {
                Self::log_unsupported_packet(ip_packet);
                return;
            }
        };
        if !Self::is_routable(ip_packet) {
            debug!(target: TAG, "Dropping packet to a link-local destination: {}", id);
            return;
        }
        if ip_packet.version() == 6 && id.protocol() == Protocol::Udp {
            debug!(target: TAG, "Dropping IPv6 UDP packet (not supported yet)");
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
                match Self::create_connection(selector, id, self.client.clone(), ip_packet) {
                    Ok(connection) => self.add(id, connection),
                    Err(err) => {
                        error!(target: TAG, "Cannot create route, dropping packet: {}", err);
                        if ip_packet.version() == 6 && id.protocol() == Protocol::Tcp {
                            // If this computer has no IPv6 connectivity, then the applications must
                            // know it immediately, so that they use IPv4 instead of waiting for a
                            // timeout. (There is no alternative to IPv4, so the packet is just
                            // dropped: the client will try again.)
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
            // (including fragments) are not supported.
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

    /// Called periodically, to handle the timeouts of the connections.
    pub fn tick(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        now: Instant,
    ) {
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
