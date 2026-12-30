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
use rand::random;
use std::cell::RefCell;
use std::cmp;
use std::io;
use std::net::{Shutdown, SocketAddr};
use std::num::Wrapping;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::binary;
use super::client::{Client, ClientChannel};
use super::connection::{Connection, ConnectionId};
use super::forced_loss::ForcedLoss;
use super::ip_header::IpHeader;
use super::ip_packet::{IpPacket, MAX_PACKET_LENGTH};
use super::packet_source::PacketSource;
use super::packetizer::Packetizer;
use super::retransmission::{Range, Retransmission};
use super::selector::Selector;
use super::send_buffer::SendBuffer;
use super::stats::COUNTERS;
use super::stream_buffer::StreamBuffer;
use super::tcp_header::{self, TcpHeader, TcpHeaderMut};
use super::transport_header::{TransportHeader, TransportHeaderMut};

const TAG: &str = "TcpConnection";

// same value as GnirehtetService.MTU in the client
const MTU: usize = 0x4000;

// Capacity of the buffer storing the data received from the client until they are written to the
// network socket
const CLIENT_TO_NETWORK_CAPACITY: usize = 4 * MAX_PACKET_LENGTH;

// Window advertised to the client. It is relative to the acknowledgement number, and the data are
// acknowledged only once written to the network socket, so it bounds the amount of data to store
// in the client_to_network buffer.
const WINDOW: u16 = 0xFFFF;
// Window scale (RFC 7323) applied to WINDOW if the client supports it, so that more than 64 KiB
// may be in transit from the client
const WINDOW_SHIFT: u8 = 2;
// the advertised window (scaled or not) must never exceed the buffer capacity
const _: () = assert!((WINDOW as usize) << WINDOW_SHIFT <= CLIENT_TO_NETWORK_CAPACITY);

// Maximum amount of data in transit to the client, even if its window is larger.
//
// The client may drop incoming packets when too many are received in a burst, even within its
// window (the queues of its network stack are bounded by the memory used by the packets, which is
// bigger than their payload). The lost data are retransmitted, but the relay has no congestion
// control: it is far more efficient not to trigger losses. This is also the maximum amount of memory used to store the unacknowledged data of a
// connection.
const MAX_CLIENT_WINDOW: u32 = 1024 * 1024;

// Maximum number of bytes read from the network socket at once
const READ_CHUNK_SIZE: usize = 64 * 1024;

// Delay without any acknowledgement after which the unacknowledged data are retransmitted. It is
// doubled on every consecutive timeout.
const INITIAL_RTO: Duration = Duration::from_millis(500);
const MAX_RTO: Duration = Duration::from_secs(8);

/// Delay without any packet from the client after which a half-open or half-closed connection is
/// considered as abandoned.
///
/// It is the minimal value recommended for the established connections by RFC 5382 (section 5): it
/// is a bit longer than the default interval between two keep-alive packets (2 hours).
const ABANDONED_TIMEOUT: Duration = Duration::from_secs((2 * 60 + 4) * 60);

/// Maximum segment size of a client which does not specify it (RFC 9293, section 3.7.1).
const DEFAULT_MSS_IPV4: u16 = 536;
const DEFAULT_MSS_IPV6: u16 = 1220;
/// Lower values are ignored (like Linux does), they would only be inefficient.
const MIN_MSS: u16 = 48;

/// Maximum amount of data in transit to the client.
///
/// It may be overridden by the environment variable `GNIREHTET_MAX_CLIENT_WINDOW` (in bytes), to
/// test the retransmission (the client drops packets if the value is too high).
fn max_client_window() -> u32 {
    static VALUE: OnceLock<u32> = OnceLock::new();
    *VALUE.get_or_init(|| {
        std::env::var("GNIREHTET_MAX_CLIENT_WINDOW")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|&value| value > 0)
            .unwrap_or(MAX_CLIENT_WINDOW)
    })
}

/// Number of data packets after which one is deliberately not sent to the client, to test the
/// retransmission (0 to never drop any packet).
///
/// It is set by the environment variable `GNIREHTET_TEST_DROP_EVERY` (testing only).
fn test_drop_interval() -> u32 {
    static VALUE: OnceLock<u32> = OnceLock::new();
    *VALUE.get_or_init(|| {
        std::env::var("GNIREHTET_TEST_DROP_EVERY")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    })
}

pub struct TcpConnection {
    self_weak: Weak<RefCell<TcpConnection>>,
    id: ConnectionId,
    client: Weak<RefCell<Client>>,
    stream: TcpStream,
    // None if the connection is not interested in any event
    interests: Option<Interest>,
    token: Token,
    client_to_network: StreamBuffer,
    network_to_client: Packetizer,
    // Data received from the network which are not acknowledged by the client yet: they may have
    // to be retransmitted. The first byte has sequence number tcb.their_acknowledgement_number, and
    // the next byte to send has sequence number tcb.sequence_number.
    send_buffer: SendBuffer,
    // what must be sent again
    retransmission: Retransmission,
    // the network socket reached EOF (or must not be read anymore)
    network_eof: bool,
    // registered to the client as a pending packet source
    pending: bool,
    // last time a packet was received from the client
    last_packet: Instant,
    // last time the client acknowledged new data (or the first data in transit were sent)
    last_progress: Instant,
    // current retransmission timeout
    rto: Duration,
    // number of data packets sent to the client, and how many of them contained data already sent
    data_packets: u32,
    retransmitted_packets: u32,
    // only used for testing
    forced_loss: ForcedLoss,
    closed: bool,
    tcb: Tcb,
}

// Transport Control Block
struct Tcb {
    state: TcpState,
    syn_sequence_number: u32,
    sequence_number: Wrapping<u32>,
    acknowledgement_number: Wrapping<u32>,
    their_acknowledgement_number: u32,
    fin_sequence_number: Option<u32>,
    fin_received: bool,
    client_window: u32,
    // window field of the last packet received from the client (neither scaled nor limited)
    client_raw_window: u16,
    // shift count to apply to the window of the client (RFC 7323), None if the window scale option
    // is not negotiated
    client_window_shift: Option<u8>,
    // the client reports the data received out of order (RFC 2018)
    client_sack: bool,
    // maximum length of the data of a packet accepted by the client
    client_mss: u16,
}

// See RFC793: <https://tools.ietf.org/html/rfc793#page-23>
#[derive(Debug, PartialEq, Eq)]
enum TcpState {
    Init,
    SynSent,
    SynReceived,
    Established,
    CloseWait,
    LastAck,
    Closing,
    FinWait1,
    FinWait2,
}

impl TcpState {
    fn is_connected(&self) -> bool {
        self != &TcpState::Init && self != &TcpState::SynSent && self != &TcpState::SynReceived
    }

    fn is_closed(&self) -> bool {
        self == &TcpState::FinWait1
            || self == &TcpState::FinWait2
            || self == &TcpState::Closing
            || self == &TcpState::LastAck
    }

    // Whether the relay may wait forever:
    //  - the client did not acknowledge the SYN/ACK, or
    //  - the server closed the connection, but the client did not, or
    //  - the client closed the connection, but the server did not (the client may have forgotten the
    //    connection, and it will not tell it unless it receives something).
    //
    // In the other states, either both sides may still send data, or something is retransmitted to
    // the client until it replies.
    fn may_be_abandoned(&self) -> bool {
        self == &TcpState::SynReceived
            || self == &TcpState::FinWait2
            || self == &TcpState::CloseWait
    }
}

impl Tcb {
    fn new() -> Self {
        Self {
            state: TcpState::Init,
            syn_sequence_number: 0,
            sequence_number: Wrapping(0),
            acknowledgement_number: Wrapping(0),
            their_acknowledgement_number: 0,
            fin_sequence_number: None,
            fin_received: false,
            client_window: 0,
            client_raw_window: 0,
            client_window_shift: None,
            client_sack: false,
            client_mss: 0,
        }
    }

    // Set the client window from the value of a SYN packet, which is never scaled
    fn set_syn_client_window(&mut self, window: u16) {
        self.client_raw_window = window;
        self.client_window = u32::from(window);
    }

    // Set the client window from the value of a non-SYN packet
    fn set_client_window(&mut self, window: u16) {
        self.client_raw_window = window;
        let window = u32::from(window) << self.client_window_shift.unwrap_or(0);
        self.client_window = cmp::min(window, max_client_window());
    }

    /// Indicate whether an acknowledgement number is the one of our FIN.
    fn is_fin_acknowledged_by(&self, acknowledgement_number: u32) -> bool {
        self.fin_sequence_number.is_some_and(|fin_sequence_number| {
            acknowledgement_number == fin_sequence_number.wrapping_add(1)
        })
    }

    fn remaining_client_window(&self) -> u32 {
        let wrapped_remaining = Wrapping(self.their_acknowledgement_number)
            + Wrapping(self.client_window)
            - self.sequence_number;
        let remaining = wrapped_remaining.0;
        if remaining <= self.client_window {
            remaining
        } else {
            0
        }
    }

    fn numbers(&self) -> String {
        format!(
            "(seq={}, ack={})",
            self.sequence_number, self.acknowledgement_number
        )
    }
}

impl TcpConnection {
    #[allow(clippy::needless_pass_by_value)] // semantically, headers are consumed
    pub fn create(
        selector: &mut Selector,
        id: ConnectionId,
        client: Weak<RefCell<Client>>,
        ip_header: IpHeader,
        transport_header: TransportHeader,
    ) -> io::Result<Rc<RefCell<Self>>> {
        cx_info!(target: TAG, id, "Open");
        let stream = Self::create_stream(&id)?;

        let tcp_header = Self::tcp_header_of_transport(transport_header);
        let packetizer = Self::create_packetizer(&ip_header, &tcp_header);

        // interests will be set on the first packet received
        // set the initial value now so that they won't need to be updated
        let interests = Some(Interest::WRITABLE);
        let rc = Rc::new(RefCell::new(Self {
            self_weak: Weak::new(),
            id,
            client,
            stream,
            interests,
            token: Token(0), // default value, will be set afterwards
            client_to_network: StreamBuffer::new(CLIENT_TO_NETWORK_CAPACITY),
            network_to_client: packetizer,
            send_buffer: SendBuffer::new(max_client_window() as usize),
            retransmission: Retransmission::default(),
            network_eof: false,
            pending: false,
            last_packet: Instant::now(),
            last_progress: Instant::now(),
            rto: INITIAL_RTO,
            data_packets: 0,
            retransmitted_packets: 0,
            forced_loss: ForcedLoss::new(test_drop_interval()),
            closed: false,
            tcb: Tcb::new(),
        }));

        {
            let mut self_ref = rc.borrow_mut();
            let self_ref = &mut *self_ref;

            // keep a shared reference to this
            self_ref.self_weak = Rc::downgrade(&rc);

            let rc2 = rc.clone();
            // must annotate selector type: https://stackoverflow.com/a/44004103/1987178
            let handler = move |selector: &mut Selector, event: &Event| {
                rc2.borrow_mut().on_ready(selector, event)
            };
            let token = selector.register(&mut self_ref.stream, handler, interests)?;
            self_ref.token = token;
        }
        Ok(rc)
    }

    /// Create the packetizer building the packets to send to the client, in response to the
    /// packets having the headers passed as parameters.
    fn create_packetizer(ip_header: &IpHeader, tcp_header: &TcpHeader) -> Packetizer {
        // shrink the TCP options to pass a minimal refrence header to the packetizer
        let mut shrinked_tcp_header_raw = [0u8; 20];
        shrinked_tcp_header_raw.copy_from_slice(&tcp_header.raw()[..20]);
        let mut shrinked_tcp_header_data = tcp_header.data().clone();
        {
            let mut shrinked_tcp_header =
                shrinked_tcp_header_data.bind_mut(&mut shrinked_tcp_header_raw);
            shrinked_tcp_header.shrink_options();
            assert_eq!(20, shrinked_tcp_header.header_length());
            shrinked_tcp_header.set_window(WINDOW);
        }

        let shrinked_transport_header = shrinked_tcp_header_data
            .bind(&shrinked_tcp_header_raw)
            .into();

        Packetizer::new(ip_header, &shrinked_transport_header)
    }

    /// Reject a packet which does not belong to any connection, without connecting to the network.
    ///
    /// Either the packet does not open a connection (typically, it has been received after its
    /// connection has been closed), or its connection cannot be opened.
    pub fn reject(
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        let (ip_header, transport_header) = ip_packet.headers();
        let tcp_header = Self::tcp_header_of_transport(transport_header.expect("No transport"));
        if tcp_header.is_rst() {
            // never reply to a RST
            return;
        }
        let mut packetizer = Self::create_packetizer(&ip_header, &tcp_header);
        {
            let mut response_header =
                Self::tcp_header_of_transport_mut(packetizer.transport_header_mut());
            if tcp_header.is_syn() {
                // the RST must acknowledge the SYN, otherwise the client ignores it (RFC 793)
                let acknowledgement_number = Wrapping(tcp_header.sequence_number()) + Wrapping(1);
                response_header.set_sequence_number(0);
                response_header.set_acknowledgement_number(acknowledgement_number.0);
                response_header.set_flags(tcp_header::FLAG_RST | tcp_header::FLAG_ACK);
            } else {
                // make a RST in the window client
                response_header.set_sequence_number(tcp_header.acknowledgement_number());
                response_header.set_acknowledgement_number(0);
                response_header.set_flags(tcp_header::FLAG_RST);
            }
        }
        let response = packetizer.packetize_empty_payload();
        // losing this packet is harmless
        let _ = client_channel.send_to_client(selector, &response);
    }

    fn create_stream(id: &ConnectionId) -> io::Result<TcpStream> {
        TcpStream::connect(id.rewritten_destination())
    }

    /// Check whether the stream is connected, and configure it.
    ///
    /// Return an error of kind `WouldBlock` if it is not connected yet, or any other error if the
    /// connection failed.
    fn finish_connect(stream: &TcpStream) -> io::Result<()> {
        // a writable event does not guarantee that the connection succeeded
        if let Some(err) = stream.take_error()? {
            return Err(err);
        }
        match stream.peer_addr() {
            Ok(_) => (),
            Err(ref err) if err.kind() == io::ErrorKind::NotConnected => {
                // not connected yet
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Connection in progress",
                ));
            }
            Err(err) => return Err(err),
        }
        // The TCP stack of the client has already decided when to send its data (according to the
        // options of the socket of the application), so never delay them.
        //
        // On Windows, this fails if the stream is not connected yet.
        if let Err(err) = stream.set_nodelay(true) {
            // it only impacts the latency
            warn!(target: TAG, "Cannot disable Nagle's algorithm: {}", err);
        }
        Ok(())
    }

    fn remove_from_router(&self) {
        // route is embedded in router which is embedded in client: the client necessarily exists
        let client_rc = self.client.upgrade().expect("Expected client not found");
        let mut client = client_rc.borrow_mut();
        client.router().remove(self);
    }

    fn on_ready(&mut self, selector: &mut Selector, event: &Event) {
        #[allow(clippy::match_wild_err_arm)]
        match self.process(selector, event) {
            Ok(_) => (),
            Err(ref err) if err.kind() == io::ErrorKind::WouldBlock => {
                cx_debug!(target: TAG, self.id, "Spurious event, ignoring")
            }
            Err(_) => panic!("Unexpected unhandled error"),
        }
        if !self.closed {
            // events are edge-triggered: rearm to be notified again if the stream is still ready
            self.rearm(selector);
        }
    }
    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process(&mut self, selector: &mut Selector, event: &Event) -> io::Result<()> {
        if !self.closed {
            if event.is_readable() || event.is_writable() {
                if event.is_writable() {
                    if self.tcb.state == TcpState::SynSent {
                        // writable is first triggered when the stream is connected
                        self.process_connect(selector)?;
                    } else if self.may_write() {
                        self.process_send(selector)?;
                    }
                }
                if !self.closed && event.is_readable() && self.may_read() {
                    self.process_receive(selector)?;
                }
            } else {
                cx_debug!(target: TAG, self.id, "received event = {:?}", event);
                if self.tcb.state == TcpState::SynSent {
                    COUNTERS.tcp_failed.increment();
                }
                // error or hup
                self.close(selector);
            }
            if self.closed {
                // on_ready is not called from the router, so the connection must remove itself
                self.remove_from_router();
            }
        }
        Ok(())
    }

    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process_send(&mut self, selector: &mut Selector) -> io::Result<()> {
        match self.client_to_network.write_to(&mut self.stream) {
            Ok(w) => {
                if w != 0 {
                    self.tcb.acknowledgement_number += Wrapping(w as u32);

                    if self.tcb.fin_received && self.client_to_network.is_empty() {
                        let client_rc = self.client.upgrade().expect("Expected client not found");
                        let mut client = client_rc.borrow_mut();
                        cx_debug!(
                            target: TAG,
                            self.id,
                            "No more pending data, process the pending FIN"
                        );
                        self.do_handle_fin(selector, &mut client.channel());
                    } else {
                        cx_debug!(
                            target: TAG,
                            self.id,
                            "Sending ACK {} to client",
                            self.tcb.numbers()
                        );
                        self.send_empty_packet_to_client(selector, tcp_header::FLAG_ACK);
                    }
                } else {
                    self.close(selector);
                }
            }
            Err(err) => {
                if err.kind() == io::ErrorKind::WouldBlock {
                    // rethrow
                    return Err(err);
                }
                cx_error!(
                    target: TAG,
                    self.id,
                    "Cannot write: [{:?}] {}",
                    err.kind(),
                    err
                );
                self.send_empty_packet_to_client(selector, tcp_header::FLAG_RST);
                self.close(selector);
            }
        }
        Ok(())
    }

    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process_receive(&mut self, selector: &mut Selector) -> io::Result<()> {
        // The data are not sent to the client directly: they are stored until the client
        // acknowledges them, so that they can be retransmitted.
        match self
            .send_buffer
            .read_from(&mut self.stream, READ_CHUNK_SIZE)
        {
            Ok(0) => {
                cx_debug!(target: TAG, self.id, "Network EOF");
                self.network_eof = true;
                self.flush(selector);
            }
            Ok(_) => {
                self.flush(selector);
            }
            Err(err) => {
                if err.kind() == io::ErrorKind::WouldBlock {
                    // rethrow
                    return Err(err);
                }
                cx_error!(
                    target: TAG,
                    self.id,
                    "Cannot read: [{:?}] {}",
                    err.kind(),
                    err
                );
                self.send_empty_packet_to_client(selector, tcp_header::FLAG_RST);
                self.close(selector);
            }
        }
        Ok(())
    }

    // return Err(err) with err.kind() == io::ErrorKind::WouldBlock on spurious event
    fn process_connect(&mut self, selector: &mut Selector) -> io::Result<()> {
        assert_eq!(self.tcb.state, TcpState::SynSent);
        if let Err(err) = Self::finish_connect(&self.stream) {
            if err.kind() == io::ErrorKind::WouldBlock {
                // rethrow
                return Err(err);
            }
            cx_warn!(
                target: TAG,
                self.id,
                "Cannot connect: [{:?}] {}",
                err.kind(),
                err
            );
            COUNTERS.tcp_failed.increment();
            // the RST must acknowledge the SYN, otherwise the client ignores it (RFC 793) and
            // waits until its connection attempt times out
            self.send_empty_packet_to_client(selector, tcp_header::FLAG_RST | tcp_header::FLAG_ACK);
            self.close(selector);
            return Ok(());
        }
        self.tcb.state = TcpState::SynReceived;
        COUNTERS.tcp_opened.increment();
        cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
        let client_rc = self.client.upgrade().expect("Expected client not found");
        self.send_syn_ack_to_client(selector, &mut client_rc.borrow_mut().channel());
        self.tcb.sequence_number += Wrapping(1); // SYN counts for 1 byte
                                                 // nothing is waiting for an acknowledgement yet
        self.tcb.their_acknowledgement_number = self.tcb.sequence_number.0;
        self.retransmission = Retransmission::new(self.tcb.sequence_number.0, self.tcb.client_sack);
        Ok(())
    }

    /// Borrow self.client and send empty packet to it
    ///
    /// To be used if called by on_ready() (so the client is not borrowed yet).
    fn send_empty_packet_to_client(&mut self, selector: &mut Selector, flags: u16) {
        let client_rc = self.client.upgrade().expect("Expected client not found");
        let mut client = client_rc.borrow_mut();
        self.reply_empty_packet_to_client(selector, &mut client.channel(), flags)
    }

    /// Send the SYN/ACK packet to the client.
    ///
    /// It includes the maximum segment size option: without it, the client would only send
    /// segments of the default size (536 bytes).
    ///
    /// If the client supports window scaling (RFC 7323), then it also includes the window scale
    /// option, which enables it in both directions. Likewise for the selective acknowledgements
    /// (RFC 2018), but the relay only makes use of the ones received from the client.
    fn send_syn_ack_to_client(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
    ) {
        let flags = tcp_header::FLAG_SYN | tcp_header::FLAG_ACK;
        Self::update_headers(&mut self.network_to_client, &self.tcb, flags);

        let mut options = tcp_header::mss_option(self.max_segment_size() as u16).to_vec();
        if self.tcb.client_window_shift.is_some() {
            options.extend_from_slice(&tcp_header::window_scale_option(WINDOW_SHIFT));
        }
        if self.tcb.client_sack {
            options.extend_from_slice(&tcp_header::SACK_PERMITTED_OPTION);
        }
        cx_debug!(
            target: TAG,
            self.id,
            "Sending SYN/ACK to client {}",
            self.tcb.numbers()
        );
        let mut raw = Vec::new();
        let ip_packet = self
            .network_to_client
            .packetize_tcp_options(&options, &mut raw);
        if let Err(err) = client_channel.send_to_client(selector, &ip_packet) {
            // the client will retransmit its SYN
            cx_warn!(
                target: TAG,
                self.id,
                "Cannot send packet to client: {}",
                err
            );
        }
    }

    /// Send empty packet to the client channel (that already borrows the client)
    ///
    /// To be used if called by send_to_network() (called by the client, so it is already
    /// borrowed).
    fn reply_empty_packet_to_client(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        flags: u16,
    ) {
        let ip_packet = Self::create_empty_response_packet(
            &self.id,
            &mut self.network_to_client,
            &self.tcb,
            flags,
        );
        if let Err(err) = client_channel.send_to_client(selector, &ip_packet) {
            // losing such an empty packet will not break the TCP connection
            cx_warn!(
                target: TAG,
                self.id,
                "Cannot send packet to client: {}",
                err
            );
        }
    }

    /// Send to the client the data which are not sent yet, within the limits of its window and of
    /// the client buffer.
    ///
    /// To be used if the client is not borrowed yet (otherwise, call `flush_to()`).
    fn flush(&mut self, selector: &mut Selector) {
        let client_rc = self.client.upgrade().expect("Expected client not found");
        let mut client = client_rc.borrow_mut();
        self.flush_to(selector, &mut client.channel());
    }

    /// Send to the client channel the data which are not sent yet, within the limits of its window
    /// and of the client buffer, then the FIN once all the data are sent.
    fn flush_to(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        if self.closed || !self.tcb.state.is_connected() {
            return;
        }
        while let Some(range) = self.next_range() {
            if !self.send_range(selector, client_channel, range) {
                // the client buffer is full: it will call back once some space is available
                if !self.pending {
                    self.pending = true;
                    let self_rc = self.self_weak.upgrade().unwrap();
                    client_channel.register_pending_packet_source(self_rc);
                }
                return;
            }
        }

        if self.network_eof
            && self.tcb.fin_sequence_number.is_none()
            && self.sent_len() >= self.send_buffer.len()
        {
            // all the data are sent
            self.send_fin(selector, client_channel);
        }
    }

    /// Next data (or FIN) to send: the lost ones first, then the ones not sent yet, within the
    /// limits of the client window.
    //
    // Inlining this function and send_range() into flush_to() makes the downloads ~8% slower
    // (measured on x86-64).
    #[inline(never)]
    fn next_range(&self) -> Option<Range> {
        let max_length = self.max_payload_length() as u32;
        let base = self.tcb.their_acknowledgement_number;
        if let Some(mut range) = self.retransmission.next_lost(max_length) {
            if self.tcb.fin_sequence_number == Some(range.start) {
                return Some(range);
            }
            // the FIN is sent separately
            let window_end = cmp::min(self.tcb.client_window, self.send_buffer.len() as u32);
            let end = cmp::min(range.end.wrapping_sub(base), window_end);
            if range.start.wrapping_sub(base) < end {
                range.end = base.wrapping_add(end);
                return Some(range);
            }
        }
        let unsent = self.send_buffer.len().saturating_sub(self.sent_len()) as u32;
        let window = self.tcb.remaining_client_window();
        let len = cmp::min(cmp::min(unsent, window), max_length);
        let start = self.tcb.sequence_number.0;
        (len > 0).then(|| Range {
            start,
            end: start.wrapping_add(len),
        })
    }

    /// Send data (or the FIN again) to the client channel.
    ///
    /// Return false if the client buffer is full.
    #[inline(never)]
    fn send_range(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        range: Range,
    ) -> bool {
        if self.tcb.fin_sequence_number == Some(range.start) {
            self.resend_fin(selector, client_channel);
            self.retransmission.on_resent(range);
            return true;
        }
        let retransmitted = range.start != self.tcb.sequence_number.0;
        let offset = range
            .start
            .wrapping_sub(self.tcb.their_acknowledgement_number) as usize;
        let len = range.end.wrapping_sub(range.start) as usize;
        Self::update_headers(
            &mut self.network_to_client,
            &self.tcb,
            tcp_header::FLAG_ACK | tcp_header::FLAG_PSH,
        );
        self.set_header_sequence_number(range.start);
        if self
            .forced_loss
            .must_lose(range.start, retransmitted && offset == 0)
        {
            // pretend that the packet has been sent
            cx_debug!(target: TAG, self.id, "Dropping a packet (testing)");
        } else {
            let mut source = &self.send_buffer.slice_from(offset)[..len];
            let ip_packet = self
                .network_to_client
                .packetize_read(&mut source, Some(len))
                .expect("Reading from memory cannot fail")
                .expect("The payload is not empty");
            if client_channel
                .send_stream_data_to_client(selector, &ip_packet)
                .is_err()
            {
                return false;
            }
        }
        cx_debug!(
            target: TAG,
            self.id,
            "Packet {} ({} bytes{}) sent to client {}",
            range.start,
            len,
            if retransmitted { ", again" } else { "" },
            self.tcb.numbers()
        );
        self.data_packets += 1;
        COUNTERS.data_packets.increment();
        if retransmitted {
            self.retransmitted_packets += 1;
            self.count_retransmission(range.start);
            self.retransmission.on_resent(range);
        } else {
            self.advance_sequence_number(len as u32);
        }
        true
    }

    #[cold]
    #[inline(never)]
    fn count_retransmission(&self, sequence_number: u32) {
        if self.retransmission.is_after_timeout(sequence_number) {
            COUNTERS.resent_timeout.increment();
        } else {
            COUNTERS.resent_fast.increment();
        }
    }

    /// Maximum number of bytes of data per packet received from the client (it depends on the IP
    /// version).
    fn max_segment_size(&self) -> usize {
        MTU - self.network_to_client.headers_length()
    }

    /// Maximum number of bytes of data per packet sent to the client.
    fn max_payload_length(&self) -> usize {
        cmp::min(self.max_segment_size(), usize::from(self.tcb.client_mss))
    }

    /// Number of bytes of the send buffer which are already sent (the sequence number also counts
    /// the FIN, which is not stored in the buffer).
    fn sent_len(&self) -> usize {
        (self.tcb.sequence_number - Wrapping(self.tcb.their_acknowledgement_number)).0 as usize
    }

    /// Whether some data (or the FIN) sent to the client are not acknowledged.
    fn has_unacknowledged(&self) -> bool {
        self.tcb.sequence_number.0 != self.tcb.their_acknowledgement_number
    }

    /// Increment the sequence number once data (or a FIN) are sent.
    fn advance_sequence_number(&mut self, len: u32) {
        if !self.has_unacknowledged() {
            // first data in transit: (re)start the retransmission timer
            self.last_progress = Instant::now();
            self.rto = INITIAL_RTO;
        }
        self.tcb.sequence_number += Wrapping(len);
        self.retransmission.on_sent(self.tcb.sequence_number.0);
    }

    /// Handle the acknowledgement number of a packet received from the client, and the ranges of
    /// data received out of order it reports (RFC 2018).
    ///
    /// `duplicate_candidate` must be false if the packet may not be considered as a duplicate ACK
    /// (it has a payload, a SYN or FIN flag, or it updates the window).
    ///
    /// The lost data are actually sent again by the next call to `flush_to()`.
    fn handle_acknowledgement_number(
        &mut self,
        ack: u32,
        sacked: &[Range],
        duplicate_candidate: bool,
    ) {
        let base = Wrapping(self.tcb.their_acknowledgement_number);
        let acked = (Wrapping(ack) - base).0;
        if acked > (self.tcb.sequence_number - base).0 {
            // acknowledgement of data never sent (or an obsolete packet), ignore it
            return;
        }
        let max_length = self.max_payload_length() as u32;
        let progress = self
            .retransmission
            .on_ack(ack, sacked, duplicate_candidate, max_length);
        self.tcb.their_acknowledgement_number = ack;
        // the FIN is acknowledged like a byte, but it is not stored in the buffer
        self.send_buffer
            .consume(cmp::min(acked as usize, self.send_buffer.len()));
        if progress {
            self.last_progress = Instant::now();
            self.rto = INITIAL_RTO;
        }
    }

    /// Send the FIN to the client, once all the data from the network are sent.
    fn send_fin(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        self.reply_empty_packet_to_client(
            selector,
            client_channel,
            tcp_header::FLAG_FIN | tcp_header::FLAG_ACK,
        );
        self.tcb.fin_sequence_number = Some(self.tcb.sequence_number.0);
        self.advance_sequence_number(1); // FIN counts for 1 byte
        self.tcb.state = if self.tcb.state == TcpState::CloseWait {
            TcpState::LastAck
        } else {
            TcpState::FinWait1
        };
        cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
    }

    /// Send the FIN again.
    fn resend_fin(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        // the FIN has the last sequence number
        self.tcb.sequence_number -= Wrapping(1);
        self.reply_empty_packet_to_client(
            selector,
            client_channel,
            tcp_header::FLAG_FIN | tcp_header::FLAG_ACK,
        );
        self.tcb.sequence_number += Wrapping(1);
    }

    /// Send an empty packet having an old sequence number: the client must reply with an ACK, which
    /// contains its current window.
    // Not inlined, this makes the downloads slower.
    #[cold]
    #[inline(never)]
    fn probe_window(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        cx_debug!(target: TAG, self.id, "The client window is closed, probing");
        let sequence_number = self.tcb.sequence_number;
        self.tcb.sequence_number = Wrapping(self.tcb.their_acknowledgement_number) - Wrapping(1);
        self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_ACK);
        self.tcb.sequence_number = sequence_number;
    }

    fn set_header_sequence_number(&mut self, sequence_number: u32) {
        let transport_header = self.network_to_client.transport_header_mut();
        Self::tcp_header_of_transport_mut(transport_header).set_sequence_number(sequence_number);
    }

    #[inline]
    fn tcp_header_of_transport(transport_header: TransportHeader) -> TcpHeader {
        if let TransportHeader::Tcp(tcp_header) = transport_header {
            tcp_header
        } else {
            panic!("Not a TCP header");
        }
    }

    #[inline]
    fn tcp_header_of_transport_mut(transport_header: TransportHeaderMut) -> TcpHeaderMut {
        if let TransportHeaderMut::Tcp(tcp_header) = transport_header {
            tcp_header
        } else {
            panic!("Not a TCP header");
        }
    }

    #[inline]
    fn tcp_header_of_packet<'a>(ip_packet: &'a IpPacket) -> TcpHeader<'a> {
        if let Some(TransportHeader::Tcp(tcp_header)) = ip_packet.transport_header() {
            tcp_header
        } else {
            panic!("Not a TCP packet");
        }
    }

    fn update_headers(packetizer: &mut Packetizer, tcb: &Tcb, flags: u16) {
        let mut tcp_header = Self::tcp_header_of_transport_mut(packetizer.transport_header_mut());
        tcp_header.set_sequence_number(tcb.sequence_number.0);
        tcp_header.set_acknowledgement_number(tcb.acknowledgement_number.0);
        tcp_header.set_flags(flags);
    }

    fn handle_packet(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        let tcp_header = Self::tcp_header_of_packet(ip_packet);
        if self.tcb.state == TcpState::Init {
            self.handle_first_packet(selector, client_channel, ip_packet);
            return;
        }

        if tcp_header.is_syn() {
            self.handle_duplicate_syn(selector, client_channel, ip_packet);
            return;
        }

        let expected_packet =
            (self.tcb.acknowledgement_number + Wrapping(self.client_to_network.size() as u32)).0;
        if tcp_header.sequence_number() != expected_packet {
            // ignore packet already received or out-of-order, retransmission is already
            // managed by both sides
            cx_warn!(
                target: TAG,
                self.id,
                "Ignoring packet {} (acking {}); expecting {}; flags={}",
                tcp_header.sequence_number(),
                tcp_header.acknowledgement_number(),
                expected_packet,
                tcp_header.flags()
            );
            if tcp_header.is_rst() {
                self.handle_unexpected_rst(selector, client_channel, tcp_header.sequence_number());
                return;
            }
            let already_received =
                (Wrapping(expected_packet) - Wrapping(tcp_header.sequence_number())).0 as i32 > 0;
            let has_data = tcp_header.is_fin()
                || ip_packet
                    .payload()
                    .is_some_and(|payload| !payload.is_empty());
            if (already_received || has_data) && self.tcb.state.is_connected() {
                // Either the client retransmits data: it probably did not receive our ACK, and it
                // would retransmit forever. Or some previous data are missing: the duplicate ACKs
                // tell the client to send them again without waiting for a timeout.
                self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_ACK);
            }
            return;
        }

        let window_updated = tcp_header.window() != self.tcb.client_raw_window;
        self.tcb.set_client_window(tcp_header.window());

        cx_debug!(
            target: TAG,
            self.id,
            "Receiving expected packet {} (flags={})",
            tcp_header.sequence_number(),
            tcp_header.flags()
        );

        if tcp_header.is_rst() {
            self.close(selector);
            return;
        }

        if tcp_header.is_ack() {
            cx_debug!(
                target: TAG,
                self.id,
                "Client acked {}",
                tcp_header.acknowledgement_number()
            );

            let connected = self.tcb.state.is_connected();
            self.handle_ack(selector, client_channel, ip_packet);
            if connected {
                let has_payload = ip_packet
                    .payload()
                    .is_some_and(|payload| !payload.is_empty());
                let duplicate_candidate = !has_payload && !window_updated && !tcp_header.is_fin();
                let sacked: Vec<_> = tcp_header::parse_sack(tcp_header.raw())
                    .map(|(start, end)| Range { start, end })
                    .collect();
                self.handle_acknowledgement_number(
                    tcp_header.acknowledgement_number(),
                    &sacked,
                    duplicate_candidate,
                );
            }
        }

        if tcp_header.is_fin() {
            self.handle_fin(selector, client_channel);
        }

        if self
            .tcb
            .is_fin_acknowledged_by(tcp_header.acknowledgement_number())
        {
            cx_debug!(target: TAG, self.id, "Received ACK of FIN");
            self.handle_fin_ack(selector);
        }
    }

    /// Handle a RST which does not have the expected sequence number (RFC 5961, section 3.2).
    #[cold]
    #[inline(never)]
    fn handle_unexpected_rst(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        sequence_number: u32,
    ) {
        let offset = (Wrapping(sequence_number) - self.tcb.acknowledgement_number).0;
        if offset == 0 {
            // It follows the data acknowledged by the relay server (some more are not acknowledged
            // yet): a client which does not know the connection anymore replies that way.
            self.close(selector);
        } else if offset as usize <= CLIENT_TO_NETWORK_CAPACITY && self.tcb.state.is_connected() {
            // Some data sent before it are missing, or it does not come from the client. It must
            // confirm: if it closed the connection, then it replies to this ACK by a RST having the
            // expected sequence number.
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_ACK);
        }
    }

    fn handle_first_packet(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        cx_debug!(target: TAG, self.id, "handle_first_packet()");
        let tcp_header = Self::tcp_header_of_packet(ip_packet);
        if tcp_header.is_syn() {
            let their_sequence_number = tcp_header.sequence_number();
            self.tcb.acknowledgement_number = Wrapping(their_sequence_number) + Wrapping(1);
            self.tcb.syn_sequence_number = their_sequence_number;

            self.tcb.sequence_number = Wrapping(random::<u32>());
            cx_debug!(
                target: TAG,
                self.id,
                "Initialized seq={}; ack={}",
                self.tcb.sequence_number,
                self.tcb.acknowledgement_number
            );
            self.tcb.client_window_shift = tcp_header::parse_window_shift(tcp_header.raw());
            self.tcb.client_sack = tcp_header::parse_sack_permitted(tcp_header.raw());
            self.tcb.client_mss = tcp_header::parse_mss(tcp_header.raw())
                .unwrap_or(match self.id.rewritten_destination() {
                    SocketAddr::V4(_) => DEFAULT_MSS_IPV4,
                    SocketAddr::V6(_) => DEFAULT_MSS_IPV6,
                })
                .max(MIN_MSS);
            self.tcb.set_syn_client_window(tcp_header.window());
            self.tcb.state = TcpState::SynSent;
            cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
        } else {
            cx_warn!(
                target: TAG,
                self.id,
                "Unexpected first packet {}; acking {}; flags={}",
                tcp_header.sequence_number(),
                tcp_header.acknowledgement_number(),
                tcp_header.flags()
            );
            // make a RST in the window client
            self.tcb.sequence_number = Wrapping(tcp_header.acknowledgement_number());
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_RST);
            self.close(selector);
        }
    }

    // Not inlined, this makes the downloads slower.
    #[cold]
    #[inline(never)]
    fn handle_duplicate_syn(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        let tcp_header = Self::tcp_header_of_packet(ip_packet);
        let their_sequence_number = tcp_header.sequence_number();
        if self.tcb.state == TcpState::SynSent {
            // the connection is not established yet, we can accept this packet as if it were the
            // first SYN
            self.tcb.syn_sequence_number = their_sequence_number;
            self.tcb.acknowledgement_number = Wrapping(their_sequence_number) + Wrapping(1);
        } else if their_sequence_number != self.tcb.syn_sequence_number {
            // duplicate SYN with different sequence number
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_RST);
            self.close(selector);
        } else if self.tcb.state == TcpState::SynReceived {
            // the client did not receive the SYN/ACK
            self.tcb.sequence_number -= Wrapping(1);
            self.send_syn_ack_to_client(selector, client_channel);
            self.tcb.sequence_number += Wrapping(1);
        }
    }

    fn handle_fin(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        cx_debug!(
            target: TAG,
            self.id,
            "Received a FIN from the client {}",
            self.tcb.numbers()
        );

        self.tcb.fin_received = true;
        if self.client_to_network.is_empty() {
            cx_debug!(
                target: TAG,
                self.id,
                "No pending data, process the FIN immediately"
            );
            self.do_handle_fin(selector, client_channel);
        }
        // otherwise, the FIN will be processed once client_to_network is empty
    }

    fn do_handle_fin(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        self.tcb.acknowledgement_number += Wrapping(1); // received FIN counts for 1 byte

        if self.tcb.state == TcpState::Established {
            // The client will not send anything more, but it may still receive data: tell it to the
            // server, which may be waiting for the end of the request to send its response.
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_ACK);
            self.tcb.state = TcpState::CloseWait;
            cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
            if let Err(err) = self.stream.shutdown(Shutdown::Write) {
                // the connection is broken, this will be reported on read
                cx_debug!(target: TAG, self.id, "Cannot shutdown: {}", err);
            }
        } else if self.tcb.state == TcpState::FinWait1 {
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_ACK);
            self.tcb.state = TcpState::Closing;
            cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
        } else if self.tcb.state == TcpState::FinWait2 {
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_ACK);
            self.close(selector);
        } else {
            cx_warn!(
                target: TAG,
                self.id,
                "Received FIN was state was {:?}",
                self.tcb.state
            );
        }
    }

    fn handle_fin_ack(&mut self, selector: &mut Selector) {
        if self.tcb.state == TcpState::LastAck || self.tcb.state == TcpState::Closing {
            self.close(selector);
        } else if self.tcb.state == TcpState::FinWait1 {
            self.tcb.state = TcpState::FinWait2;
            cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
        } else if self.tcb.state != TcpState::FinWait2 {
            cx_warn!(
                target: TAG,
                self.id,
                "Received FIN ACK while state was {:?}",
                self.tcb.state
            );
        }
    }

    fn handle_ack(
        &mut self,
        _selector: &mut Selector,
        _client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        cx_debug!(target: TAG, self.id, "handle_ack()");
        if self.tcb.state == TcpState::SynReceived {
            // this packet may also contain data
            self.tcb.state = TcpState::Established;
            cx_debug!(target: TAG, self.id, "State = {:?}", self.tcb.state);
        }

        if log_enabled!(target: TAG, Level::Trace) {
            cx_trace!(
                target: TAG,
                self.id,
                "{}",
                binary::build_packet_string(ip_packet.raw())
            );
        }

        let payload = ip_packet.payload().expect("No payload");
        if payload.is_empty() {
            // no data to transmit
            return;
        }

        if self.client_to_network.remaining() < payload.len() {
            cx_warn!(target: TAG, self.id, "Not enough space, dropping packet");
            return;
        }

        self.client_to_network.read_from(payload);
        // data will be ACKed once written to the network socket
    }

    fn create_empty_response_packet<'a>(
        id: &ConnectionId,
        packetizer: &'a mut Packetizer,
        tcb: &Tcb,
        flags: u16,
    ) -> IpPacket<'a> {
        Self::update_headers(packetizer, tcb, flags);
        cx_debug!(
            target: TAG,
            id,
            "Forging empty response (flags={}) {}",
            flags,
            tcb.numbers()
        );
        if (flags & tcp_header::FLAG_ACK) != 0 {
            cx_debug!(target: TAG, id, "Acking {}", tcb.numbers());
        }
        let ip_packet = packetizer.packetize_empty_payload();
        if log_enabled!(target: TAG, Level::Trace) {
            cx_trace!(
                target: TAG,
                id,
                "{}",
                binary::build_packet_string(ip_packet.raw())
            );
        }
        ip_packet
    }

    fn expected_interests(&self) -> Option<Interest> {
        if self.tcb.state == TcpState::SynSent {
            // waiting for connectable
            return Some(Interest::WRITABLE);
        }
        match (self.may_read(), self.may_write()) {
            (true, true) => Some(Interest::READABLE | Interest::WRITABLE),
            (true, false) => Some(Interest::READABLE),
            (false, true) => Some(Interest::WRITABLE),
            (false, false) => None,
        }
    }

    fn update_interests(&mut self, selector: &mut Selector) {
        assert!(!self.closed);
        if self.interests != self.expected_interests() {
            // interests must be changed
            self.rearm(selector);
        }
    }

    // Register the expected interests, even if they did not change, so that an event is reported
    // if the stream is still ready (see Selector)
    fn rearm(&mut self, selector: &mut Selector) {
        assert!(!self.closed);
        self.interests = self.expected_interests();
        cx_debug!(target: TAG, self.id, "interests: {:?}", self.interests);
        selector
            .reregister(&mut self.stream, self.token, self.interests)
            .expect("Cannot register on poll");
    }

    fn may_read(&self) -> bool {
        if !self.tcb.state.is_connected() || self.tcb.state.is_closed() || self.network_eof {
            return false;
        }
        // read from the network only if the data can be stored until the client acknowledges them
        self.send_buffer.free() > 0
    }

    fn may_write(&self) -> bool {
        !self.client_to_network.is_empty()
    }
}

impl Connection for TcpConnection {
    fn id(&self) -> &ConnectionId {
        &self.id
    }

    fn send_to_network(
        &mut self,
        selector: &mut Selector,
        client_channel: &mut ClientChannel,
        ip_packet: &IpPacket,
    ) {
        self.last_packet = Instant::now();
        self.handle_packet(selector, client_channel, ip_packet);
        if !self.closed {
            // the client may have acknowledged data or opened its window
            self.flush_to(selector, client_channel);
            self.update_interests(selector);
        }
    }

    fn close(&mut self, selector: &mut Selector) {
        cx_info!(target: TAG, self.id, "Close");
        if !self.closed && !matches!(self.tcb.state, TcpState::Init | TcpState::SynSent) {
            COUNTERS.tcp_closed.increment();
        }
        cx_debug!(
            target: TAG,
            self.id,
            "{} data packets sent to client, including {} retransmitted",
            self.data_packets,
            self.retransmitted_packets
        );
        self.closed = true;
        if let Err(err) = selector.deregister(&mut self.stream, self.token) {
            // do not panic, this can happen in mio
            // see <https://github.com/Genymobile/gnirehtet/issues/136>
            cx_warn!(
                target: TAG,
                self.id,
                "Fail to deregister TCP stream: {:?}",
                err
            );
        }
        // socket will be closed by RAII
    }

    fn tick(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel, now: Instant) {
        if self.closed {
            return;
        }
        if self.tcb.state.may_be_abandoned()
            && now.saturating_duration_since(self.last_packet) >= ABANDONED_TIMEOUT
        {
            cx_info!(target: TAG, self.id, "Abandoned by the client, resetting");
            self.reply_empty_packet_to_client(selector, client_channel, tcp_header::FLAG_RST);
            self.close(selector);
            return;
        }
        let window_is_closed = self.tcb.client_window == 0;
        let is_blocked = window_is_closed && self.sent_len() < self.send_buffer.len();
        if !self.tcb.state.is_connected() || !(self.has_unacknowledged() || is_blocked) {
            return;
        }
        if now.saturating_duration_since(self.last_progress) < self.rto {
            return;
        }
        if window_is_closed {
            // the packet which opens the window may be lost
            self.probe_window(selector, client_channel);
        }
        if !self.has_unacknowledged() {
            self.last_progress = now;
            self.rto = cmp::min(self.rto * 2, MAX_RTO);
            return;
        }
        cx_debug!(
            target: TAG,
            self.id,
            "No acknowledgement for {:?}, retransmitting from {}",
            self.rto,
            self.tcb.their_acknowledgement_number
        );
        self.last_progress = now;
        self.rto = cmp::min(self.rto * 2, MAX_RTO);
        self.retransmission
            .on_timeout(self.max_payload_length() as u32);
        self.flush_to(selector, client_channel);
        self.update_interests(selector);
    }

    fn is_expired(&self) -> bool {
        // no external timeout expiration
        false
    }

    fn is_closed(&self) -> bool {
        self.closed
    }
}

impl PacketSource for TcpConnection {
    fn send_pending(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel) {
        self.pending = false;
        if !self.closed {
            self.flush_to(selector, client_channel);
            self.update_interests(selector);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn acknowledgement_of_fin() {
        let mut tcb = Tcb::new();
        assert!(!tcb.is_fin_acknowledged_by(1));
        for (fin, acknowledgement) in [(0, 1), (1000, 1001), (u32::MAX, 0)] {
            tcb.fin_sequence_number = Some(fin);
            assert!(tcb.is_fin_acknowledged_by(acknowledgement));
            assert!(!tcb.is_fin_acknowledged_by(fin));
        }
    }

    #[test]
    fn data_are_not_delayed_to_the_network() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // a SYN packet from 10.0.0.2:1234 to 10.0.2.2 (the loopback address of the computer)
        let mut raw = vec![4u8 << 4 | 5, 0, 0, 40, 0, 0, 0, 0, 64, 6, 0, 0];
        raw.extend([10, 0, 0, 2, 10, 0, 2, 2]);
        raw.extend(1234u16.to_be_bytes());
        raw.extend(port.to_be_bytes());
        raw.extend([0, 0, 0, 0, 0, 0, 0, 0, 5 << 4, 2, 0, 0, 0, 0, 0, 0]);
        let id = ConnectionId::from_packet(&IpPacket::parse(&mut raw).unwrap()).unwrap();
        let stream = TcpConnection::create_stream(&id).unwrap();
        listener.accept().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Err(err) = TcpConnection::finish_connect(&stream) {
            assert_eq!(io::ErrorKind::WouldBlock, err.kind());
            assert!(Instant::now() < deadline, "Not connected");
        }
        assert!(stream.nodelay().unwrap());
    }
}
