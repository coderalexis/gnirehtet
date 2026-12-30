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
use mio::event::Event;
use mio::net::{TcpListener, TcpStream};
use mio::Interest;
use std::cell::RefCell;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::ptr;
use std::rc::{Rc, Weak};
use std::time::Instant;

use super::client::Client;
use super::selector::Selector;
use super::stats::COUNTERS;
use crate::journal::{self, Event as JournalEvent};

const TAG: &str = "TunnelServer";
/// The number of errors before giving up until the next tick.
const MAX_ACCEPT_ERRORS: u32 = 10;

pub struct TunnelServer {
    self_weak: Weak<RefCell<TunnelServer>>,
    clients: Vec<Rc<RefCell<Client>>>,
    tcp_listener: TcpListener,
    next_client_id: u32,
    // some clients may still be pending, but no event will be reported for them
    must_retry_accept: bool,
}

impl TunnelServer {
    pub fn create(port: u16, selector: &mut Selector) -> io::Result<Rc<RefCell<Self>>> {
        let tcp_listener = Self::start_socket(port)?;
        let rc = Rc::new(RefCell::new(Self {
            self_weak: Weak::new(),
            clients: Vec::new(),
            tcp_listener,
            next_client_id: 0,
            must_retry_accept: false,
        }));

        // keep a shared reference to this
        rc.borrow_mut().self_weak = Rc::downgrade(&rc);

        let rc2 = rc.clone();
        // must anotate selector type: https://stackoverflow.com/a/44004103/1987178
        let handler = move |selector: &mut Selector, event: &Event| {
            rc2.borrow_mut().on_ready(selector, event)
        };
        selector.register(
            &mut rc.borrow_mut().tcp_listener,
            handler,
            Some(Interest::READABLE),
        )?;
        Ok(rc)
    }

    fn start_socket(port: u16) -> io::Result<TcpListener> {
        let localhost = Ipv4Addr::new(127, 0, 0, 1).into();
        let addr = SocketAddr::new(localhost, port);
        let server = TcpListener::bind(addr)?;
        Ok(server)
    }

    fn on_ready(&mut self, selector: &mut Selector, _: &Event) {
        self.accept_clients(selector, Self::accept_stream);
    }

    /// Accept all the pending clients, because the events are edge-triggered.
    ///
    /// An error may concern only one of them, so the next ones must still be accepted. If the errors
    /// persist (for example, if there are too many open files), then `tick()` tries again later.
    fn accept_clients<F>(&mut self, selector: &mut Selector, accept_stream: F)
    where
        F: Fn(&TcpListener) -> io::Result<TcpStream>,
    {
        let retrying = self.must_retry_accept;
        let mut errors = 0;
        while errors < MAX_ACCEPT_ERRORS {
            let result = accept_stream(&self.tcp_listener);
            match result.and_then(|stream| self.add_client(selector, stream)) {
                Ok(_) => debug!(target: TAG, "New client accepted"),
                Err(ref err) if err.kind() == io::ErrorKind::WouldBlock => {
                    // no more pending clients
                    self.must_retry_accept = false;
                    return;
                }
                Err(err) => {
                    if errors == 0 && !retrying {
                        error!(target: TAG, "Cannot accept client: {}", err);
                    } else {
                        // do not fill the logs if it persists
                        debug!(target: TAG, "Cannot accept client: {}", err);
                    }
                    errors += 1;
                }
            }
        }
        self.must_retry_accept = true;
    }

    fn accept_stream(tcp_listener: &TcpListener) -> io::Result<TcpStream> {
        let (stream, _) = tcp_listener.accept()?;
        // do not delay the small packets sent to the client
        if let Err(err) = stream.set_nodelay(true) {
            // it only impacts the latency
            warn!(target: TAG, "Cannot disable Nagle's algorithm: {}", err);
        }
        Ok(stream)
    }

    fn add_client(&mut self, selector: &mut Selector, stream: TcpStream) -> io::Result<()> {
        let client_id = self.next_client_id;
        self.next_client_id += 1;
        let weak = self.self_weak.clone();
        let on_client_closed = Box::new(move |client: &Client| match weak.upgrade() {
            Some(rc) => {
                let mut tunnel_server = rc.borrow_mut();
                tunnel_server.remove_client(client);
            }
            _ => {
                warn!(
                    target: TAG,
                    "on_client_closed called but no tunnel_server available"
                );
            }
        });
        let client = Client::create(client_id, selector, stream, on_client_closed)?;
        self.clients.push(client);
        info!(target: TAG, "Client #{} connected", client_id);
        COUNTERS.clients_connected.increment();
        journal::record(JournalEvent::ClientConnected { client: client_id });
        Ok(())
    }

    fn remove_client(&mut self, client: &Client) {
        info!(target: TAG, "Client #{} disconnected", client.id());
        COUNTERS.clients_disconnected.increment();
        journal::record(JournalEvent::ClientDisconnected {
            client: client.id(),
            duration: client.connected_since().elapsed(),
        });
        let index = self
            .clients
            .iter()
            .position(|item| {
                // compare pointers to find the client to remove
                ptr::eq(client, item.as_ptr())
            })
            .expect("Trying to remove an unknown client");
        self.clients.swap_remove(index);
    }

    /// Called periodically, to handle the timeouts of the connections.
    pub fn tick(&mut self, selector: &mut Selector, now: Instant) {
        if self.must_retry_accept {
            self.accept_clients(selector, Self::accept_stream);
        }
        for client in &self.clients {
            client.borrow_mut().tick(selector, now);
        }
    }

    /// Called when the selector is woken up by another thread.
    pub fn send_ping_replies(&mut self, selector: &mut Selector) {
        for client in &self.clients {
            client.borrow_mut().send_ping_replies(selector);
        }
    }

    pub fn clean_up(&mut self, selector: &mut Selector) {
        for client in &self.clients {
            client.borrow_mut().clean_expired_connections(selector);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::ip_packet::IpPacket;
    use mio::Events;
    use std::cell::Cell;
    use std::io::{ErrorKind, Read, Write};
    use std::thread;
    use std::time::Duration;

    const FIN: u8 = 1;
    const SYN: u8 = 1 << 1;
    const RST: u8 = 1 << 2;
    const ACK: u8 = 1 << 4;

    const TIMEOUT: Duration = Duration::from_secs(10);
    // the abandoned connections are closed after 2 hours and 4 minutes
    const BEFORE_ABANDONED: Duration = Duration::from_secs((2 * 60 + 3) * 60);
    const AFTER_ABANDONED: Duration = Duration::from_secs((2 * 60 + 5) * 60);

    /// A TCP connection from a client to a server, relayed by an event loop which is controlled by
    /// the test (so that the test controls the time).
    struct Fixture {
        selector: Selector,
        tunnel_server: Rc<RefCell<TunnelServer>>,
        client: std::net::TcpStream,
        server: std::net::TcpListener,
        sequence_number: u32,
        acknowledgement_number: u32,
    }

    impl Fixture {
        fn new() -> Self {
            let mut selector = Selector::create().unwrap();
            let tunnel_server = TunnelServer::create(0, &mut selector).unwrap();
            let address = tunnel_server.borrow().tcp_listener.local_addr().unwrap();
            let client = std::net::TcpStream::connect(address).unwrap();
            client.set_nonblocking(true).unwrap();
            let mut fixture = Self {
                selector,
                tunnel_server,
                client,
                server: std::net::TcpListener::bind("127.0.0.1:0").unwrap(),
                sequence_number: 1000,
                acknowledgement_number: 0,
            };
            // the relay server first sends the id of the client
            fixture.receive(4);
            fixture
        }

        fn run_once(&mut self) {
            let mut events = Events::with_capacity(16);
            self.selector
                .poll(&mut events, Some(Duration::from_millis(10)))
                .unwrap();
            self.selector.run_handlers(&events);
        }

        fn receive(&mut self, length: usize) -> Vec<u8> {
            let deadline = Instant::now() + TIMEOUT;
            let mut data = vec![0; length];
            let mut received = 0;
            while received < length {
                assert!(Instant::now() < deadline, "Nothing received");
                self.run_once();
                match self.client.read(&mut data[received..]) {
                    Ok(r) => received += r,
                    Err(err) => assert_eq!(ErrorKind::WouldBlock, err.kind()),
                }
            }
            data
        }

        /// Receive a packet without payload, and return its flags.
        fn receive_flags(&mut self) -> u8 {
            let mut packet = self.receive(40);
            let length = usize::from(u16::from_be_bytes([packet[2], packet[3]]));
            let options = self.receive(length - 40);
            packet.extend(options);
            let flags = packet[33];
            let sequence_number = u32::from_be_bytes(packet[24..28].try_into().unwrap());
            let count = u32::from(flags & (SYN | FIN) != 0);
            self.acknowledgement_number = sequence_number.wrapping_add(count);
            flags
        }

        fn send(&mut self, flags: u8, sequence_number: u32) {
            let port = self.server.local_addr().unwrap().port();
            let mut packet = vec![4u8 << 4 | 5, 0, 0, 40, 0, 0, 0, 0, 64, 6, 0, 0];
            packet.extend([10, 0, 0, 2, 10, 0, 2, 2]);
            packet.extend(1234u16.to_be_bytes());
            packet.extend(port.to_be_bytes());
            packet.extend(sequence_number.to_be_bytes());
            packet.extend(self.acknowledgement_number.to_be_bytes());
            packet.extend([5 << 4, flags, 0xff, 0xff, 0, 0, 0, 0]);
            IpPacket::parse(&mut packet).unwrap().compute_checksums();
            self.client.write_all(&packet).unwrap();
        }

        fn send_ack(&mut self) {
            self.send(ACK, self.sequence_number);
            self.run_some_time();
        }

        /// Handle everything which is already sent.
        fn run_some_time(&mut self) {
            for _ in 0..10 {
                self.run_once();
            }
        }

        /// Send a SYN, and receive the SYN/ACK.
        fn open(&mut self) {
            self.send(SYN, self.sequence_number);
            self.sequence_number += 1;
            assert_eq!(SYN | ACK, self.receive_flags());
        }

        /// Open a connection, which is then closed by the server only.
        fn open_half_closed(&mut self) {
            self.open();
            self.send_ack();
            drop(self.server.accept().unwrap());
            assert_eq!(FIN | ACK, self.receive_flags());
            self.send_ack();
        }

        fn tick(&mut self, now: Instant) {
            let tunnel_server = self.tunnel_server.clone();
            tunnel_server.borrow_mut().tick(&mut self.selector, now);
        }

        fn assert_silent(&mut self) {
            self.run_some_time();
            let err = self.client.read(&mut [0]).expect_err("Unexpected packet");
            assert_eq!(ErrorKind::WouldBlock, err.kind());
        }

        /// Check that the connection is closed once it has been abandoned for too long.
        fn assert_abandoned(&mut self) {
            self.tick(Instant::now() + BEFORE_ABANDONED);
            self.assert_silent();
            self.tick(Instant::now() + AFTER_ABANDONED);
            assert_eq!(RST, self.receive_flags());
            // the connection does not exist anymore, so its packets are rejected
            self.send_ack();
            assert_eq!(RST, self.receive_flags());
        }
    }

    #[test]
    fn abandoned_half_closed_connection() {
        let mut fixture = Fixture::new();
        fixture.open_half_closed();
        fixture.assert_abandoned();
    }

    #[test]
    fn abandoned_half_open_connection() {
        let mut fixture = Fixture::new();
        fixture.open();
        fixture.assert_abandoned();
    }

    #[test]
    fn half_closed_connection_with_keep_alive() {
        let mut fixture = Fixture::new();
        fixture.open_half_closed();
        let before = Instant::now();
        // a keep-alive packet has the sequence number of the last byte already acknowledged
        fixture.send(ACK, fixture.sequence_number - 1);
        assert_eq!(ACK, fixture.receive_flags());
        // too late for the previous packet, but not for the keep-alive
        fixture.tick(before + (AFTER_ABANDONED + BEFORE_ABANDONED) / 2);
        fixture.assert_silent();
        fixture.assert_abandoned();
    }

    #[test]
    fn idle_established_connection() {
        let mut fixture = Fixture::new();
        fixture.open();
        fixture.send_ack();
        let (mut server, _) = fixture.server.accept().unwrap();
        fixture.tick(Instant::now() + 100 * AFTER_ABANDONED);
        fixture.assert_silent();
        // it still works
        server.write_all(&[42]).unwrap();
        assert_eq!(42, fixture.receive(41)[40]);
    }

    /// Call accept_clients() with 2 pending clients and the given number of errors.
    fn accept_with_errors(errors: u32) -> (Selector, Rc<RefCell<TunnelServer>>, u32) {
        let mut selector = Selector::create().unwrap();
        let tunnel_server = TunnelServer::create(0, &mut selector).unwrap();
        let address = tunnel_server.borrow().tcp_listener.local_addr().unwrap();
        for _ in 0..2 {
            // it is pending as soon as it is connected, even if it is closed
            drop(std::net::TcpStream::connect(address).unwrap());
        }
        let calls = Cell::new(0);
        tunnel_server
            .borrow_mut()
            .accept_clients(&mut selector, |listener| {
                calls.set(calls.get() + 1);
                if calls.get() <= errors {
                    return Err(ErrorKind::ConnectionAborted.into());
                }
                TunnelServer::accept_stream(listener)
            });
        (selector, tunnel_server, calls.get())
    }

    #[test]
    fn accept_the_next_clients_after_an_error() {
        let (_, tunnel_server, _) = accept_with_errors(1);
        assert_eq!(2, tunnel_server.borrow().clients.len());
        assert!(!tunnel_server.borrow().must_retry_accept);
    }

    #[test]
    fn accept_later_if_the_errors_persist() {
        let (mut selector, tunnel_server, calls) = accept_with_errors(u32::MAX);
        let mut tunnel_server = tunnel_server.borrow_mut();
        assert_eq!(MAX_ACCEPT_ERRORS, calls);
        assert!(tunnel_server.clients.is_empty());
        // without any new event
        tunnel_server.tick(&mut selector, Instant::now());
        assert_eq!(2, tunnel_server.clients.len());
        assert!(!tunnel_server.must_retry_accept);
    }

    #[test]
    fn data_are_not_delayed_to_the_client() {
        let tcp_listener = TunnelServer::start_socket(0).unwrap();
        let address = tcp_listener.local_addr().unwrap();
        let _client = std::net::TcpStream::connect(address).unwrap();
        // the listener is non-blocking
        let deadline = Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match TunnelServer::accept_stream(&tcp_listener) {
                Ok(stream) => break stream,
                Err(err) => assert!(Instant::now() < deadline, "Cannot accept: {}", err),
            }
            thread::sleep(Duration::from_millis(10));
        };
        assert!(stream.nodelay().unwrap());
    }
}
