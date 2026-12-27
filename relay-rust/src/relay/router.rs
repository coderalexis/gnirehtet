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
use std::rc::{Rc, Weak};
use std::time::Instant;

use super::binary;
use super::client::{Client, ClientChannel};
use super::connection::{Connection, ConnectionId};
use super::ip_packet::IpPacket;
use super::ipv4_header::Protocol;
use super::ipv4_packet::Ipv4Packet;
use super::selector::Selector;
use super::tcp_connection::TcpConnection;
use super::transport_header::TransportHeader;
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
        let ipv4_packet = match *ip_packet {
            IpPacket::V4(ref ipv4_packet) => ipv4_packet,
            IpPacket::V6(_) => {
                debug!(target: TAG, "Dropping IPv6 packet (not supported yet)");
                return;
            }
        };
        if ipv4_packet.is_valid() {
            if self.is_stray_tcp_packet(ipv4_packet) {
                debug!(
                    target: TAG,
                    "Rejecting a TCP packet which does not belong to any connection"
                );
                TcpConnection::reject(selector, client_channel, ipv4_packet);
                return;
            }
            match self.connection(selector, ipv4_packet) {
                Ok(index) => {
                    let closed = {
                        let connection_ref = &self.connections[index];
                        let mut connection = connection_ref.borrow_mut();
                        connection.send_to_network(selector, client_channel, ipv4_packet);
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
                Err(err) => error!(target: TAG, "Cannot create route, dropping packet: {}", err),
            }
        } else {
            warn!(target: TAG, "Dropping invalid packet");
            if log_enabled!(target: TAG, Level::Trace) {
                trace!(
                    target: TAG,
                    "{}",
                    binary::build_packet_string(ipv4_packet.raw())
                );
            }
        }
    }

    /// Indicate whether the packet is a TCP packet which neither belongs to a known connection nor
    /// opens one (typically a packet received after its connection has been closed).
    ///
    /// No connection to the network must be opened for such a packet.
    fn is_stray_tcp_packet(&self, ipv4_packet: &Ipv4Packet) -> bool {
        if let Some(TransportHeader::Tcp(tcp_header)) = ipv4_packet.transport_header() {
            if tcp_header.is_syn() {
                return false;
            }
            let (ipv4_header_data, transport_header_data) = ipv4_packet.headers_data();
            let transport_header_data = transport_header_data.expect("No transport");
            let id = ConnectionId::from_headers(ipv4_header_data, transport_header_data);
            self.find_index(&id).is_none()
        } else {
            false
        }
    }

    fn connection(
        &mut self,
        selector: &mut Selector,
        ipv4_packet: &Ipv4Packet,
    ) -> io::Result<usize> {
        let (ipv4_header_data, transport_header_data) = ipv4_packet.headers_data();
        let transport_header_data = transport_header_data.expect("No transport");
        let id = ConnectionId::from_headers(ipv4_header_data, transport_header_data);
        let index = match self.find_index(&id) {
            Some(index) => index,
            None => {
                let connection = Self::create_connection(
                    selector,
                    id.clone(),
                    self.client.clone(),
                    ipv4_packet,
                )?;
                let index = self.connections.len();
                self.connections.push(connection);
                self.connections_by_id.insert(id, index);
                index
            }
        };
        Ok(index)
    }

    fn create_connection(
        selector: &mut Selector,
        id: ConnectionId,
        client: Weak<RefCell<Client>>,
        ipv4_packet: &Ipv4Packet,
    ) -> io::Result<Rc<RefCell<dyn Connection>>> {
        let (ipv4_header, transport_header) = ipv4_packet.headers();
        let transport_header = transport_header.expect("No transport");
        match id.protocol() {
            Protocol::Tcp => Ok(TcpConnection::create(
                selector,
                id,
                client,
                ipv4_header,
                transport_header,
            )?),
            Protocol::Udp => Ok(UdpConnection::create(
                selector,
                id,
                client,
                ipv4_header,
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
            let moved_id = self.connections[removed_index].borrow().id().clone();
            self.connections_by_id.insert(moved_id, removed_index);
        }
    }
}
