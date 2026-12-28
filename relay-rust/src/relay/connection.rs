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

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Instant;

use super::client::ClientChannel;
use super::ip_packet::IpPacket;
use super::ipv4_header::Protocol;
use super::selector::Selector;

// These addresses are mapped to the loopback interface of the computer: from the device, "localhost"
// is the device itself
const LOCALHOST_FORWARD_IPV4: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 2);
const LOCALHOST_FORWARD_IPV6: Ipv6Addr = Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1);

pub trait Connection {
    fn id(&self) -> &ConnectionId;
    fn send_to_network(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    );
    fn close(&mut self, selector: &mut Selector);

    /// Called periodically, to handle the timeouts.
    fn tick(
        &mut self,
        _selector: &mut Selector,
        _client_channel: &mut ClientChannel,
        _now: Instant,
    ) {
        // nothing to do by default
    }

    fn is_expired(&self) -> bool;
    fn is_closed(&self) -> bool;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionId {
    protocol: Protocol,
    source: SocketAddr,
    destination: SocketAddr,
}

impl ConnectionId {
    /// Return the id of the connection a packet belongs to, or `None` if its protocol is not
    /// supported.
    pub fn from_packet(ip_packet: &IpPacket) -> Option<Self> {
        let transport_header_data = ip_packet.transport_header_data()?;
        Some(Self {
            protocol: ip_packet.protocol(),
            source: SocketAddr::new(ip_packet.source(), transport_header_data.source_port()),
            destination: SocketAddr::new(
                ip_packet.destination(),
                transport_header_data.destination_port(),
            ),
        })
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// Return the address to connect to from this computer.
    pub fn rewritten_destination(&self) -> SocketAddr {
        SocketAddr::new(
            rewrite_destination(self.destination.ip()),
            self.destination.port(),
        )
    }
}

/// Return the address to use from this computer to reach a destination requested by the device.
pub fn rewrite_destination(destination: IpAddr) -> IpAddr {
    match destination {
        IpAddr::V4(LOCALHOST_FORWARD_IPV4) => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(LOCALHOST_FORWARD_IPV6) => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} -> {}", self.source, self.destination)
    }
}

// macros to log connection id along with the message

macro_rules! cx_format {
    ($id:tt, $str:tt, $($arg:tt)+) => {
        format!(concat!("{} ", $str), $id, $($arg)+)
    };
    ($id:tt, $str:tt) => {
        format!(concat!("{} ", $str), $id)
    };
}

macro_rules! cx_trace {
    (target: $target:expr_2021, $id:expr_2021, $($arg:tt)*) => {
        log::trace!(target: $target, "{}", cx_format!($id, $($arg)+))
    }
}

macro_rules! cx_debug {
    (target: $target:expr_2021, $id:expr_2021, $($arg:tt)*) => {
        log::debug!(target: $target, "{}", cx_format!($id, $($arg)+))
    }
}

macro_rules! cx_info {
    (target: $target:expr_2021, $id:expr_2021, $($arg:tt)*) => {
        log::info!(target: $target, "{}", cx_format!($id, $($arg)+))
    }
}

macro_rules! cx_warn {
    (target: $target:expr_2021, $id:expr_2021, $($arg:tt)*) => {
        log::warn!(target: $target, "{}", cx_format!($id, $($arg)+))
    }
}

macro_rules! cx_error {
    (target: $target:expr_2021, $id:expr_2021, $($arg:tt)*) => {
        log::error!(target: $target, "{}", cx_format!($id, $($arg)+))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn create_ipv4_packet(protocol: u8, destination: Ipv4Addr) -> Vec<u8> {
        let mut raw = vec![4u8 << 4 | 5, 0, 0, 40];
        raw.extend_from_slice(&[0, 0, 0, 0, 64, protocol, 0, 0]);
        raw.extend_from_slice(&[10, 0, 0, 2]);
        raw.extend_from_slice(&destination.octets());
        write_transport_header_to(&mut raw);
        raw
    }

    fn create_ipv6_packet(protocol: u8, destination: Ipv6Addr) -> Vec<u8> {
        let mut raw = vec![6u8 << 4, 0, 0, 0, 0, 20, protocol, 64];
        raw.extend_from_slice(&Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2).octets());
        raw.extend_from_slice(&destination.octets());
        write_transport_header_to(&mut raw);
        raw
    }

    // valid for both UDP and TCP (only the ports matter)
    fn write_transport_header_to(raw: &mut Vec<u8>) {
        raw.extend_from_slice(&1234u16.to_be_bytes());
        raw.extend_from_slice(&80u16.to_be_bytes());
        raw.extend_from_slice(&[0, 20, 0, 0, 0, 0, 0, 0, 5 << 4, 0, 0, 0, 0, 0, 0, 0]);
    }

    fn id_of(mut raw: Vec<u8>) -> Option<ConnectionId> {
        ConnectionId::from_packet(&IpPacket::parse(&mut raw).unwrap())
    }

    #[test]
    fn id_of_ipv4_packet() {
        let id = id_of(create_ipv4_packet(6, Ipv4Addr::new(1, 2, 3, 4))).unwrap();
        assert_eq!(Protocol::Tcp, id.protocol());
        assert_eq!("10.0.0.2:1234 -> 1.2.3.4:80", id.to_string());
        assert_eq!("1.2.3.4:80", id.rewritten_destination().to_string());
    }

    #[test]
    fn id_of_ipv6_packet() {
        let id = id_of(create_ipv6_packet(17, "2001:db8::1".parse().unwrap())).unwrap();
        assert_eq!(Protocol::Udp, id.protocol());
        assert_eq!("[fd00::2]:1234 -> [2001:db8::1]:80", id.to_string());
        assert_eq!("[2001:db8::1]:80", id.rewritten_destination().to_string());
    }

    #[test]
    fn no_id_for_unsupported_protocols() {
        // ICMP, ICMPv6 and IPv6 fragment
        assert!(id_of(create_ipv4_packet(1, Ipv4Addr::new(1, 2, 3, 4))).is_none());
        assert!(id_of(create_ipv6_packet(58, "2001:db8::1".parse().unwrap())).is_none());
        assert!(id_of(create_ipv6_packet(44, "2001:db8::1".parse().unwrap())).is_none());
    }

    #[test]
    fn localhost_is_rewritten() {
        let id = id_of(create_ipv4_packet(6, Ipv4Addr::new(10, 0, 2, 2))).unwrap();
        assert_eq!("127.0.0.1:80", id.rewritten_destination().to_string());

        let id = id_of(create_ipv6_packet(6, "fd00::1".parse().unwrap())).unwrap();
        assert_eq!("[::1]:80", id.rewritten_destination().to_string());

        // only this address is concerned
        let id = id_of(create_ipv6_packet(6, "fd00::3".parse().unwrap())).unwrap();
        assert_eq!("[fd00::3]:80", id.rewritten_destination().to_string());
    }

    #[test]
    fn ids_are_distinct() {
        let ids: HashSet<ConnectionId> = [
            create_ipv4_packet(6, Ipv4Addr::new(1, 2, 3, 4)),
            create_ipv4_packet(17, Ipv4Addr::new(1, 2, 3, 4)),
            create_ipv4_packet(17, Ipv4Addr::new(1, 2, 3, 5)),
            // same bits as 1.2.3.4
            create_ipv6_packet(6, "::102:304".parse().unwrap()),
            create_ipv6_packet(6, "::ffff:1.2.3.4".parse().unwrap()),
            // duplicate
            create_ipv4_packet(6, Ipv4Addr::new(1, 2, 3, 4)),
        ]
        .into_iter()
        .map(|raw| id_of(raw).unwrap())
        .collect();
        assert_eq!(5, ids.len());
    }
}
