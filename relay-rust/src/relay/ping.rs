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

//! ICMP and ICMPv6 echo requests (`ping`).
//!
//! An unprivileged program may not send arbitrary ICMP packets, but the systems allow it to send echo
//! requests. These functions are blocking on Windows, so every request is executed in its own thread.

use log::*;
use mio::Waker;
use std::io;
use std::net::IpAddr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::checksum;
use super::connection;
use super::ip_packet::IpPacket;
use super::ipv6_header::IPV6_HEADER_LENGTH;
use super::stats::COUNTERS;

const TAG: &str = "Ping";

const ICMP: u8 = 1;
const ICMPV6: u8 = 58;
const ICMP_ECHO_REQUEST: u8 = 8;
const ICMP_ECHO_REPLY: u8 = 0;
const ICMPV6_ECHO_REQUEST: u8 = 128;
const ICMPV6_ECHO_REPLY: u8 = 129;
const ICMP_HEADER_LENGTH: usize = 8;
const IPV4_HEADER_LENGTH: usize = 20;

/// Maximum number of requests waiting for a reply, per client.
const MAX_REQUESTS: usize = 32;
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const THREAD_STACK_SIZE: usize = 128 * 1024;

/// An echo request received from the client.
pub struct EchoRequest {
    source: IpAddr,
    destination: IpAddr,
    // identifier and sequence number
    id: [u8; 4],
    data: Vec<u8>,
}

impl EchoRequest {
    /// Return `None` if the packet is not a valid echo request.
    pub fn parse(ip_packet: &IpPacket) -> Option<Self> {
        let raw = ip_packet.raw();
        let (source, destination) = (ip_packet.source(), ip_packet.destination());
        let (protocol, header_length, expected_type) = match *ip_packet {
            IpPacket::V4(_) => (raw[9], usize::from(raw[0] & 0xF) * 4, ICMP_ECHO_REQUEST),
            IpPacket::V6(_) => (raw[6], IPV6_HEADER_LENGTH, ICMPV6_ECHO_REQUEST),
        };
        let expected_protocol = if source.is_ipv4() { ICMP } else { ICMPV6 };
        let message = &raw[header_length..];
        if protocol != expected_protocol
            || message.len() < ICMP_HEADER_LENGTH
            || message[..2] != [expected_type, 0]
            || icmp_checksum(source, destination, message) != 0
        {
            return None;
        }
        let (header, data) = message.split_at(ICMP_HEADER_LENGTH);
        Some(Self {
            source,
            destination,
            id: [header[4], header[5], header[6], header[7]],
            data: data.to_vec(),
        })
    }

    /// Create the IP packet containing the reply.
    fn create_reply(&self) -> Vec<u8> {
        // the source and the destination are swapped
        let (source, destination) = (self.destination, self.source);
        let reply_type = if source.is_ipv4() {
            ICMP_ECHO_REPLY
        } else {
            ICMPV6_ECHO_REPLY
        };
        let mut message = create_echo_message(reply_type, self.id, &self.data);
        let checksum = icmp_checksum(source, destination, &message);
        message[2..4].copy_from_slice(&checksum.to_be_bytes());

        // the length does not exceed 16 bits, it is the same as the one of the request (or lower)
        let mut raw = Vec::with_capacity(IPV6_HEADER_LENGTH + message.len());
        match (source, destination) {
            (IpAddr::V4(source), IpAddr::V4(destination)) => {
                let length = (IPV4_HEADER_LENGTH + message.len()) as u16;
                raw.extend([4 << 4 | 5, 0]);
                raw.extend(length.to_be_bytes());
                raw.extend([0, 0, 0, 0, 64, ICMP, 0, 0]);
                raw.extend(source.octets());
                raw.extend(destination.octets());
                let checksum = !checksum::fold(checksum::sum(&raw));
                raw[10..12].copy_from_slice(&checksum.to_be_bytes());
            }
            (IpAddr::V6(source), IpAddr::V6(destination)) => {
                raw.extend([6 << 4, 0, 0, 0]);
                raw.extend((message.len() as u16).to_be_bytes());
                raw.extend([ICMPV6, 64]);
                raw.extend(source.octets());
                raw.extend(destination.octets());
            }
            _ => unreachable!("The addresses come from the same packet"),
        }
        raw.extend(message);
        raw
    }
}

/// Create an ICMP message without checksum.
fn create_echo_message(message_type: u8, id: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(ICMP_HEADER_LENGTH + data.len());
    message.extend([message_type, 0, 0, 0]);
    message.extend(id);
    message.extend(data);
    message
}

/// Compute the checksum of an ICMP message. It is 0 if the message contains a valid checksum.
fn icmp_checksum(source: IpAddr, destination: IpAddr, message: &[u8]) -> u16 {
    // contrary to ICMP, the checksum of ICMPv6 includes a pseudo-header (RFC 4443, section 2.3)
    let pseudo_header_sum = match source {
        IpAddr::V4(_) => 0,
        IpAddr::V6(_) => checksum::pseudo_header_sum(source, destination, ICMPV6, message.len()),
    };
    !checksum::fold(pseudo_header_sum + checksum::sum(message))
}

struct Response {
    request: EchoRequest,
    // whether the destination replied
    result: io::Result<bool>,
}

/// Forward the echo requests of a client.
pub struct Pinger {
    sender: Sender<Response>,
    receiver: Receiver<Response>,
    pending_requests: usize,
}

impl Pinger {
    pub fn new() -> Self {
        let (sender, receiver) = channel();
        Self {
            sender,
            receiver,
            pending_requests: 0,
        }
    }

    /// Send a request to its destination. Once `waker` is called, `next_reply()` must be called.
    pub fn send(&mut self, request: EchoRequest, waker: Arc<Waker>) {
        if self.pending_requests >= MAX_REQUESTS {
            debug!(target: TAG, "Too many pending requests, dropping");
            return;
        }
        let sender = self.sender.clone();
        let ping = move || {
            let destination = connection::rewrite_destination(request.destination);
            let result = system::ping(destination, request.id, &request.data, REPLY_TIMEOUT);
            // it fails if the client is disconnected: there is nothing to do
            if sender.send(Response { request, result }).is_ok() {
                if let Err(err) = waker.wake() {
                    error!(target: TAG, "Cannot wake up the relay server: {}", err);
                }
            }
        };
        let builder = thread::Builder::new()
            .name("ping".into())
            .stack_size(THREAD_STACK_SIZE);
        match builder.spawn(ping) {
            Ok(_) => {
                self.pending_requests += 1;
                COUNTERS.pings.increment();
            }
            Err(err) => warn!(target: TAG, "Cannot start a thread: {}", err),
        }
    }

    /// Return the next packet to send to the client.
    pub fn next_reply(&mut self) -> Option<Vec<u8>> {
        while let Ok(Response { request, result }) = self.receiver.try_recv() {
            self.pending_requests -= 1;
            let destination = request.destination;
            match result {
                Ok(true) => return Some(request.create_reply()),
                Ok(false) => debug!(target: TAG, "No reply from {}", destination),
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                    warn!(target: TAG, "The system does not allow to send a ping: {}", err);
                }
                Err(err) => debug!(target: TAG, "Cannot ping {}: {}", destination, err),
            }
        }
        None
    }
}

#[cfg(unix)]
mod system {
    use super::*;
    use std::net::{SocketAddr, UdpSocket};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::Instant;

    // the maximum length of an IP packet
    const BUFFER_LENGTH: usize = 65535;

    /// Send an echo request, and indicate whether a reply has been received.
    pub fn ping(
        destination: IpAddr,
        id: [u8; 4],
        data: &[u8],
        timeout: Duration,
    ) -> io::Result<bool> {
        let deadline = Instant::now() + timeout;
        let socket = match create_socket(destination) {
            #[cfg(target_os = "linux")]
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                return execute_ping(destination, data.len(), timeout).map_err(|_| err);
            }
            result => result?,
        };
        socket.connect(SocketAddr::new(destination, 0))?;

        let request_type = match destination {
            IpAddr::V4(_) => ICMP_ECHO_REQUEST,
            IpAddr::V6(_) => ICMPV6_ECHO_REQUEST,
        };
        let mut request = create_echo_message(request_type, id, data);
        if destination.is_ipv4() {
            // Linux computes it, but not macOS (both compute the one of ICMPv6)
            let checksum = icmp_checksum(destination, destination, &request);
            request[2..4].copy_from_slice(&checksum.to_be_bytes());
        }
        socket.send(&request)?;

        let mut buffer = vec![0; BUFFER_LENGTH];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            socket.set_read_timeout(Some(remaining))?;
            match socket.recv(&mut buffer) {
                Ok(length) => {
                    if is_reply(&buffer[..length], destination.is_ipv4(), id, data) {
                        return Ok(true);
                    }
                }
                Err(err) => match err.kind() {
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => return Ok(false),
                    io::ErrorKind::Interrupted => (),
                    _ => return Err(err),
                },
            }
        }
    }

    /// Execute the command `ping`, which has more privileges.
    ///
    /// Some distributions (Debian, Ubuntu...) do not allow the ICMP sockets by default, see
    /// net.ipv4.ping_group_range in icmp(7).
    #[cfg(target_os = "linux")]
    fn execute_ping(
        destination: IpAddr,
        data_length: usize,
        timeout: Duration,
    ) -> io::Result<bool> {
        use std::process::{Command, Stdio};

        let timeout = timeout.as_secs().to_string();
        let status = Command::new("ping")
            .args(["-n", "-q", "-c", "1", "-W", &timeout, "-w", &timeout])
            .args(["-s", &data_length.to_string()])
            .arg(destination.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        Ok(status.success())
    }

    /// Create an ICMP socket which does not require any privilege: it can only send echo requests.
    fn create_socket(destination: IpAddr) -> io::Result<UdpSocket> {
        let (family, protocol) = match destination {
            IpAddr::V4(_) => (libc::AF_INET, libc::IPPROTO_ICMP),
            IpAddr::V6(_) => (libc::AF_INET6, libc::IPPROTO_ICMPV6),
        };
        // SAFETY: these functions have no memory safety requirement, and the file descriptor is
        // valid and only owned by `fd`
        let fd = unsafe {
            let fd = libc::socket(family, libc::SOCK_DGRAM, protocol);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(fd)
        };
        // the processes started by gnirehtet (adb) must not inherit it
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // it is not a UDP socket, but the same functions may be used
        Ok(fd.into())
    }

    /// Indicate whether a received message is the reply to our request.
    fn is_reply(received: &[u8], ipv4: bool, id: [u8; 4], data: &[u8]) -> bool {
        let mut message = received;
        // macOS includes the IPv4 header (the type of an echo reply is 0, so there is no ambiguity)
        if ipv4 && message.first().is_some_and(|byte| byte >> 4 == 4) {
            let header_length = usize::from(message[0] & 0xF) * 4;
            message = message.get(header_length..).unwrap_or(&[]);
        }
        let reply_type = if ipv4 {
            ICMP_ECHO_REPLY
        } else {
            ICMPV6_ECHO_REPLY
        };
        // Linux replaces the identifier (the first 2 bytes of the id) by its own one
        message.len() >= ICMP_HEADER_LENGTH
            && message[..2] == [reply_type, 0]
            && message[6..8] == id[2..]
            && message[ICMP_HEADER_LENGTH..] == *data
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::mem;
    use std::ptr;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        Icmp6CreateFile, Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
        ICMPV6_ECHO_REPLY_LH, ICMP_ECHO_REPLY, IP_REQ_TIMED_OUT, IP_SUCCESS,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET6, SOCKADDR_IN6};

    struct IcmpHandle(HANDLE);

    impl IcmpHandle {
        fn new(handle: HANDLE) -> io::Result<Self> {
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle))
        }
    }

    impl Drop for IcmpHandle {
        fn drop(&mut self) {
            // SAFETY: the handle is valid, and is not used anymore
            unsafe { IcmpCloseHandle(self.0) };
        }
    }

    /// Send an echo request, and indicate whether a reply has been received.
    ///
    /// The system chooses the identifier and the sequence number.
    pub fn ping(
        destination: IpAddr,
        _id: [u8; 4],
        data: &[u8],
        timeout: Duration,
    ) -> io::Result<bool> {
        let data_length = data.len() as u16; // it is a part of an IP packet
        let timeout = timeout.as_millis() as u32;
        // One reply, its data, and the additional space required by the functions: 8 bytes for an
        // ICMP error, and an IO_STATUS_BLOCK. The elements are u64 so that it is correctly aligned.
        let reply_length =
            mem::size_of::<ICMP_ECHO_REPLY>().max(mem::size_of::<ICMPV6_ECHO_REPLY_LH>());
        let mut buffer = vec![0u64; (reply_length + data.len() + 8 + 16).div_ceil(8)];
        let buffer_length = mem::size_of_val(&buffer[..]) as u32;
        let buffer = buffer.as_mut_ptr();

        // SAFETY: the pointers and the lengths describe valid buffers, which are only used during
        // the calls (they are synchronous, because there is no event and no callback). If the result
        // is not 0, then the buffer starts with a reply.
        let (count, status) = unsafe {
            match destination {
                IpAddr::V4(destination) => {
                    let handle = IcmpHandle::new(IcmpCreateFile())?;
                    let count = IcmpSendEcho(
                        handle.0,
                        u32::from_ne_bytes(destination.octets()),
                        data.as_ptr().cast(),
                        data_length,
                        ptr::null(),
                        buffer.cast(),
                        buffer_length,
                        timeout,
                    );
                    (count, (*buffer.cast::<ICMP_ECHO_REPLY>()).Status)
                }
                IpAddr::V6(destination) => {
                    let handle = IcmpHandle::new(Icmp6CreateFile())?;
                    let source = SOCKADDR_IN6 {
                        sin6_family: AF_INET6,
                        ..Default::default()
                    };
                    let mut target = source;
                    target.sin6_addr.u.Byte = destination.octets();
                    let count = Icmp6SendEcho2(
                        handle.0,
                        ptr::null_mut(),
                        None,
                        ptr::null(),
                        &source,
                        &target,
                        data.as_ptr().cast(),
                        data_length,
                        ptr::null(),
                        buffer.cast(),
                        buffer_length,
                        timeout,
                    );
                    (count, (*buffer.cast::<ICMPV6_ECHO_REPLY_LH>()).Status)
                }
            }
        };
        if count == 0 {
            let err = io::Error::last_os_error();
            return if err.raw_os_error() == Some(IP_REQ_TIMED_OUT as i32) {
                Ok(false)
            } else {
                Err(err)
            };
        }
        // otherwise, it is an error reported by the network (typically, unreachable)
        Ok(status == IP_SUCCESS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_request(ipv6: bool, data: &[u8]) -> Vec<u8> {
        let (source, destination): (IpAddr, IpAddr) = if ipv6 {
            ("fd00::2".parse().unwrap(), "fd00::1".parse().unwrap())
        } else {
            ([10, 0, 0, 2].into(), [10, 0, 2, 2].into())
        };
        // a reply is a request from the other side, except its type
        let mut raw = EchoRequest {
            source: destination,
            destination: source,
            id: [0x12, 0x34, 0, 1],
            data: data.to_vec(),
        }
        .create_reply();
        let message = &mut raw[if ipv6 { 40 } else { 20 }..];
        message[0] = if ipv6 { 128 } else { 8 };
        message[2..4].fill(0);
        let checksum = icmp_checksum(source, destination, message);
        message[2..4].copy_from_slice(&checksum.to_be_bytes());
        raw
    }

    fn parse(raw: &mut [u8]) -> Option<EchoRequest> {
        EchoRequest::parse(&IpPacket::parse(raw).unwrap())
    }

    #[test]
    fn known_checksum() {
        // computed by another implementation
        let mut raw = create_request(false, b"abcdefgh");
        assert_eq!([0x54, 0x35], raw[22..24]);
        assert!(parse(&mut raw).is_some());
    }

    #[test]
    fn reply_to_a_request() {
        for ipv6 in [false, true] {
            for data in [&b""[..], b"hello"] {
                let mut raw = create_request(ipv6, data);
                let request = parse(&mut raw).unwrap();
                assert_eq!([0x12, 0x34, 0, 1], request.id);
                assert_eq!(data, request.data);

                let mut reply = request.create_reply();
                assert_eq!(raw.len(), reply.len());
                let packet = IpPacket::parse(&mut reply).unwrap();
                assert!(packet.has_valid_checksums());
                assert_eq!(request.destination, packet.source());
                assert_eq!(request.source, packet.destination());
                let message = &packet.raw()[if ipv6 { 40 } else { 20 }..];
                assert_eq!([if ipv6 { 129 } else { 0 }, 0], message[..2]);
                assert_eq!(request.id, message[4..8]);
                assert_eq!(data, &message[8..]);
                assert_eq!(
                    0,
                    icmp_checksum(packet.source(), packet.destination(), message)
                );
            }
        }
    }

    #[test]
    fn other_packets_are_not_requests() {
        for ipv6 in [false, true] {
            let header_length = if ipv6 { 40 } else { 20 };
            let protocol_index = if ipv6 { 6 } else { 9 };
            // the protocol, the type, the code, the checksum and the data
            for index in [
                protocol_index,
                header_length,
                header_length + 1,
                header_length + 2,
                header_length + 8,
            ] {
                let mut raw = create_request(ipv6, b"hello");
                raw[index] ^= 0x40;
                assert!(parse(&mut raw).is_none(), "{index}");
            }
            // truncated
            let mut raw = create_request(ipv6, b"");
            raw.pop();
            let length = (raw.len() - if ipv6 { 40 } else { 0 }) as u8;
            raw[if ipv6 { 5 } else { 3 }] = length;
            assert!(parse(&mut raw).is_none());
        }
    }
}
