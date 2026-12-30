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
use mio::net::TcpStream;
use mio::{Interest, Token};
use std::cell::RefCell;
use std::io::{self, Write};
use std::mem;
use std::net::Shutdown;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::binary;
use super::close_listener::CloseListener;
use super::ip_packet::{IpPacket, MAX_PACKET_LENGTH};
use super::ip_packet_buffer::IpPacketBuffer;
use super::packet_source::PacketSource;
use super::router::Router;
use super::selector::Selector;
use super::stats::COUNTERS;
use super::stream_buffer::StreamBuffer;
use crate::journal::{self, ErrorCategory, Event as JournalEvent};

const TAG: &str = "Client";

// Capacity of the buffer storing the packets to send to the client
const NETWORK_TO_CLIENT_CAPACITY: usize = 16 * MAX_PACKET_LENGTH;

// Part of the network_to_client buffer which may not be used by data packets.
//
// When the buffer is full, a data packet may be deferred or dropped (according to the protocol),
// but a TCP control packet (typically an ACK without payload) may not: it would never be sent
// again, so the client would keep waiting for it. This reserve guarantees that the data packets
// may not prevent the control packets (which are small) from being sent.
const CONTROL_PACKETS_RESERVE: usize = MAX_PACKET_LENGTH;

// Part of the network_to_client buffer which may be used by stream (TCP) data.
//
// A stream packet which does not fit is deferred, so the streams fill this part as soon as the
// client is slower than the network, and every packet has to wait for the ones already stored.
// Therefore, it must be small: a larger value increases the latency of all the connections during
// a download, without increasing the throughput.
//
// The remaining part is available for the datagrams: they would be dropped if they did not fit.
const STREAM_DATA_CAPACITY: usize = MAX_PACKET_LENGTH;

pub struct Client {
    id: u32,
    connected_since: Instant,
    stream: TcpStream,
    interests: Interest,
    token: Token,
    client_to_network: IpPacketBuffer,
    network_to_client: StreamBuffer,
    router: Router,
    close_listener: Box<dyn CloseListener<Client>>,
    closed: bool,
    pending_packet_sources: Vec<Rc<RefCell<dyn PacketSource>>>,
    // number of remaining bytes of "id" to send to the client before relaying any data
    pending_id_bytes: usize,
}

/// Channel for connections to send back data immediately to the client
pub struct ClientChannel<'a> {
    network_to_client: &'a mut StreamBuffer,
    stream: &'a mut TcpStream,
    token: Token,
    interests: &'a mut Interest,
    pending_packet_sources: &'a mut Vec<Rc<RefCell<dyn PacketSource>>>,
}

impl<'a> ClientChannel<'a> {
    fn new(
        network_to_client: &'a mut StreamBuffer,
        stream: &'a mut TcpStream,
        token: Token,
        interests: &'a mut Interest,
        pending_packet_sources: &'a mut Vec<Rc<RefCell<dyn PacketSource>>>,
    ) -> Self {
        Self {
            network_to_client,
            stream,
            token,
            interests,
            pending_packet_sources,
        }
    }

    /// Register a source to be called back once some space is available in the client buffer.
    pub fn register_pending_packet_source(&mut self, source: Rc<RefCell<dyn PacketSource>>) {
        self.pending_packet_sources.push(source);
    }

    /// Send a control packet, which may use the whole buffer.
    pub fn send_to_client(
        &mut self,
        selector: &mut Selector,
        ip_packet: &IpPacket,
    ) -> io::Result<()> {
        self.send(selector, ip_packet, 0)
            .inspect_err(|_| COUNTERS.buffer_drops.increment())
    }

    /// Send a packet containing stream (TCP) data. It fails with `WouldBlock` once they fill their part
    /// of the buffer, see `STREAM_DATA_CAPACITY`.
    pub fn send_stream_data_to_client(
        &mut self,
        selector: &mut Selector,
        ip_packet: &IpPacket,
    ) -> io::Result<()> {
        self.send(
            selector,
            ip_packet,
            NETWORK_TO_CLIENT_CAPACITY - STREAM_DATA_CAPACITY,
        )
    }

    // Functionally equivalent to Client::send_datagram_to_client(), except that it does not
    // require to mutably borrow the whole client.
    pub fn send_datagram_to_client(
        &mut self,
        selector: &mut Selector,
        ip_packet: &IpPacket,
    ) -> io::Result<()> {
        self.send(selector, ip_packet, CONTROL_PACKETS_RESERVE)
            .inspect_err(|_| COUNTERS.buffer_drops.increment())
    }

    // Send a packet only if it would leave at least "reserve" bytes available in the buffer
    fn send(
        &mut self,
        selector: &mut Selector,
        ip_packet: &IpPacket,
        reserve: usize,
    ) -> io::Result<()> {
        if ip_packet.length() + reserve <= self.network_to_client.remaining() {
            self.network_to_client.read_from(ip_packet.raw());
            COUNTERS.down_packets.increment();
            COUNTERS.down_bytes.add(ip_packet.length() as u64);
            self.update_interests(selector);
            Ok(())
        } else {
            if reserve == 0 {
                warn!(target: TAG, "Client buffer full");
            } else {
                // this is expected when the client is slower than the network
                debug!(target: TAG, "Client buffer full for data packets");
            }
            Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Client buffer full",
            ))
        }
    }

    fn expected_interests(&self) -> Interest {
        if self.network_to_client.is_empty() {
            Interest::READABLE
        } else {
            Interest::READABLE | Interest::WRITABLE
        }
    }

    fn update_interests(&mut self, selector: &mut Selector) {
        if *self.interests != self.expected_interests() {
            // interests must be changed
            self.rearm(selector);
        }
    }

    // Register the expected interests, even if they did not change, so that an event is reported
    // if the stream is still ready (see Selector)
    fn rearm(&mut self, selector: &mut Selector) {
        *self.interests = self.expected_interests();
        selector
            .reregister(self.stream, self.token, Some(*self.interests))
            .expect("Cannot register on poll");
    }
}

impl Client {
    pub fn create(
        id: u32,
        selector: &mut Selector,
        stream: TcpStream,
        close_listener: Box<dyn CloseListener<Client>>,
    ) -> io::Result<Rc<RefCell<Self>>> {
        // on start, we are interested only in writing (we must first send the client id)
        let interests = Interest::WRITABLE;
        let rc = Rc::new(RefCell::new(Self {
            id,
            connected_since: Instant::now(),
            stream,
            interests,
            token: Token(0), // default value, will be set afterwards
            client_to_network: IpPacketBuffer::new(),
            network_to_client: StreamBuffer::new(NETWORK_TO_CLIENT_CAPACITY),
            router: Router::new(),
            closed: false,
            close_listener,
            pending_packet_sources: Vec::new(),
            pending_id_bytes: 4,
        }));

        {
            let mut self_ref = rc.borrow_mut();
            let self_ref = &mut *self_ref;
            // set client as router owner
            self_ref.router.set_client(Rc::downgrade(&rc));

            let rc2 = rc.clone();
            // must anotate selector type: https://stackoverflow.com/a/44004103/1987178
            let handler = move |selector: &mut Selector, event: &Event| {
                rc2.borrow_mut().on_ready(selector, event)
            };
            let token = selector.register(&mut self_ref.stream, handler, Some(interests))?;
            self_ref.token = token;
        }
        Ok(rc)
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn connected_since(&self) -> Instant {
        self.connected_since
    }

    pub fn router(&mut self) -> &mut Router {
        &mut self.router
    }

    pub fn channel(&mut self) -> ClientChannel<'_> {
        ClientChannel::new(
            &mut self.network_to_client,
            &mut self.stream,
            self.token,
            &mut self.interests,
            &mut self.pending_packet_sources,
        )
    }

    fn close(&mut self, selector: &mut Selector) {
        self.closed = true;
        if let Err(err) = selector.deregister(&mut self.stream, self.token) {
            // do not panic, this can happen in mio (see the TCP and UDP connections)
            warn!(target: TAG, "Fail to deregister client: {:?}", err);
        }
        // shutdown only (there is no close), the socket will be closed on drop
        if self.stream.shutdown(Shutdown::Both).is_err() {
            warn!(target: TAG, "Cannot shutdown client socket");
        }
        self.router.clear(selector);
        self.close_listener.on_closed(self);
    }

    fn record_connection_error(&self) {
        // `gnirehtet status` connects to the relay server only to check that it is listening
        if self.connected_since.elapsed() >= Duration::from_secs(1) {
            journal::record(JournalEvent::Error(ErrorCategory::ClientConnection));
        }
    }

    fn on_ready(&mut self, selector: &mut Selector, event: &Event) {
        #[allow(clippy::match_wild_err_arm)]
        match self.process(selector, event) {
            Ok(_) => (),
            Err(ref err) if err.kind() == io::ErrorKind::WouldBlock => {
                debug!(target: TAG, "Spurious event, ignoring")
            }
            Err(_) => panic!("Unexpected unhandled error"),
        }
        if !self.closed {
            // events are edge-triggered: rearm to be notified again if the stream is still ready
            self.channel().rearm(selector);
        }
    }

    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process(&mut self, selector: &mut Selector, event: &Event) -> io::Result<()> {
        if !self.closed {
            if event.is_writable() {
                self.process_send(selector)?;
            }
            if !self.closed && event.is_readable() {
                self.process_receive(selector)?;
            }
        }
        Ok(())
    }

    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process_send(&mut self, selector: &mut Selector) -> io::Result<()> {
        if self.must_send_id() {
            match self.send_id() {
                Ok(_) => {
                    if self.pending_id_bytes == 0 {
                        debug!(target: TAG, "Client id #{} sent to client", self.id);
                    }
                }
                Err(err) => {
                    if err.kind() == io::ErrorKind::WouldBlock {
                        // rethrow
                        return Err(err);
                    }
                    error!(target: TAG, "Cannot write client id #{}", self.id);
                    self.record_connection_error();
                    self.close(selector);
                }
            }
        } else {
            match self.write() {
                Ok(_) => self.process_pending(selector),
                Err(err) => {
                    if err.kind() == io::ErrorKind::WouldBlock {
                        // rethrow
                        return Err(err);
                    }
                    error!(target: TAG, "Cannot write: [{:?}] {}", err.kind(), err);
                    self.record_connection_error();
                    self.close(selector);
                }
            }
        }
        Ok(())
    }

    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process_receive(&mut self, selector: &mut Selector) -> io::Result<()> {
        match self.read() {
            Ok(true) => self.push_to_network(selector),
            Ok(false) => {
                debug!(target: TAG, "EOF reached");
                self.close(selector);
            }
            Err(err) => {
                if err.kind() == io::ErrorKind::WouldBlock {
                    // rethrow
                    return Err(err);
                }
                error!(target: TAG, "Cannot read: [{:?}] {}", err.kind(), err);
                self.record_connection_error();
                self.close(selector);
            }
        }
        Ok(())
    }

    /// Send a datagram (UDP) packet to the client.
    ///
    /// It fails with `WouldBlock` earlier than `ClientChannel::send_to_client()`, so that some
    /// space is always available for control packets.
    pub fn send_datagram_to_client(
        &mut self,
        selector: &mut Selector,
        ip_packet: &IpPacket,
    ) -> io::Result<()> {
        self.channel().send_datagram_to_client(selector, ip_packet)
    }

    fn send_id(&mut self) -> io::Result<()> {
        assert!(self.must_send_id());
        let raw_id = binary::to_byte_array(self.id);
        let w = self.stream.write(&raw_id[4 - self.pending_id_bytes..])?;
        self.pending_id_bytes -= w;
        Ok(())
    }

    fn read(&mut self) -> io::Result<bool> {
        self.client_to_network.read_from(&mut self.stream)
    }

    fn write(&mut self) -> io::Result<()> {
        self.network_to_client.write_to(&mut self.stream)?;
        Ok(())
    }

    fn push_to_network(&mut self, selector: &mut Selector) {
        loop {
            match self.push_one_packet_to_network(selector) {
                Ok(true) => self.client_to_network.next(),
                Ok(false) => break,
                Err(err) => {
                    // The start of the next packet is unknown. The client will connect again, and
                    // start from a packet boundary.
                    error!(
                        target: TAG,
                        "Invalid data received from client #{}, disconnecting it: {}", self.id, err
                    );
                    journal::record(JournalEvent::Error(ErrorCategory::ClientData));
                    self.close(selector);
                    break;
                }
            }
        }
    }

    fn push_one_packet_to_network(&mut self, selector: &mut Selector) -> io::Result<bool> {
        match self.client_to_network.as_ip_packet()? {
            Some(ref packet) => {
                COUNTERS.up_packets.increment();
                COUNTERS.up_bytes.add(packet.length() as u64);
                let mut client_channel = ClientChannel::new(
                    &mut self.network_to_client,
                    &mut self.stream,
                    self.token,
                    &mut self.interests,
                    &mut self.pending_packet_sources,
                );
                self.router
                    .send_to_network(selector, &mut client_channel, packet);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn process_pending(&mut self, selector: &mut Selector) {
        // the sources which cannot send all their packets register themselves again
        let pending_packet_sources = mem::take(&mut self.pending_packet_sources);
        for pending in pending_packet_sources {
            let mut client_channel = self.channel();
            pending
                .borrow_mut()
                .send_pending(selector, &mut client_channel);
        }
    }

    /// Called periodically, to handle the timeouts of the connections.
    pub fn tick(&mut self, selector: &mut Selector, now: Instant) {
        let mut client_channel = ClientChannel::new(
            &mut self.network_to_client,
            &mut self.stream,
            self.token,
            &mut self.interests,
            &mut self.pending_packet_sources,
        );
        self.router.tick(selector, &mut client_channel, now);
    }

    /// Send the replies to the echo requests which have been received by other threads.
    pub fn send_ping_replies(&mut self, selector: &mut Selector) {
        let mut client_channel = ClientChannel::new(
            &mut self.network_to_client,
            &mut self.stream,
            self.token,
            &mut self.interests,
            &mut self.pending_packet_sources,
        );
        self.router.send_ping_replies(selector, &mut client_channel);
    }

    pub fn clean_expired_connections(&mut self, selector: &mut Selector) {
        self.router.clean_expired_connections(selector);
    }

    fn must_send_id(&self) -> bool {
        self.pending_id_bytes > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    // Send packets until the buffer is considered as full, and return the number of bytes sent.
    fn fill<F>(raw: &mut [u8], mut send: F) -> usize
    where
        F: FnMut(&IpPacket) -> io::Result<()>,
    {
        let ip_packet = IpPacket::parse(raw).unwrap();
        let mut sent = 0;
        while send(&ip_packet).is_ok() {
            sent += ip_packet.length();
        }
        sent
    }

    #[test]
    fn stream_data_leave_space_in_the_buffer() {
        // the packets are only stored, because the events are not handled
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut selector = Selector::create().unwrap();
        let client = Client::create(0, &mut selector, stream, Box::new(|_: &Client| ())).unwrap();
        let mut client = client.borrow_mut();
        let mut channel = client.channel();

        // a UDP packet of 1000 bytes
        let mut raw = vec![0u8; 1000];
        raw[..12].copy_from_slice(&[4 << 4 | 5, 0, 3, 232, 0, 0, 0, 0, 64, 17, 0, 0]);
        raw[24..26].copy_from_slice(&980u16.to_be_bytes());

        let stream_data = fill(&mut raw, |packet| {
            channel.send_stream_data_to_client(&mut selector, packet)
        });
        // several packets of the maximum size of the VPN interface (16384 bytes) must fit
        assert!((64_000..=65_575).contains(&stream_data), "{}", stream_data);

        // most of the buffer is available for the datagrams...
        let datagrams = fill(&mut raw, |packet| {
            channel.send_datagram_to_client(&mut selector, packet)
        });
        assert!(datagrams > 900_000, "{}", datagrams);

        // ... which cannot prevent the control packets from being sent
        let control = fill(&mut raw, |packet| {
            channel.send_to_client(&mut selector, packet)
        });
        assert!(control > 64_000, "{}", control);
    }

    #[test]
    fn close_even_if_the_stream_cannot_be_deregistered() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let connect = || TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut selector = Selector::create().unwrap();
        let closed = Rc::new(std::cell::Cell::new(false));
        let closed2 = closed.clone();
        let on_closed = Box::new(move |_: &Client| closed2.set(true));
        let client = Client::create(0, &mut selector, connect(), on_closed).unwrap();
        let mut client = client.borrow_mut();
        // the poll does not know this one
        client.stream = connect();
        client.close(&mut selector);
        assert!(client.closed);
        assert!(closed.get());
    }

    #[test]
    fn spurious_writable_event_does_not_close_the_client() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        stream.set_nonblocking(true).unwrap();
        // nothing is read from the other side
        let _peer = listener.accept().unwrap();
        let mut selector = Selector::create().unwrap();
        let client = Client::create(
            0,
            &mut selector,
            TcpStream::from_std(stream),
            Box::new(|_: &Client| ()),
        )
        .unwrap();
        let mut client = client.borrow_mut();
        client.pending_id_bytes = 0;
        client.network_to_client.read_from(&[0; 1000]);
        let block = [0; 65536];
        while client.stream.write(&block).is_ok() {}

        let err = client.process_send(&mut selector).unwrap_err();
        assert_eq!(io::ErrorKind::WouldBlock, err.kind());
        assert!(!client.closed);
        assert!(!client.network_to_client.is_empty());
    }
}
