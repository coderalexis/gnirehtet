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

//! Helpers for the `status` command.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);
const DNS_PORT: u16 = 53;
const QUERY_ID: u16 = 0x6772;

/// Build a DNS query for the `A` records of `example.com`.
fn build_dns_query() -> Vec<u8> {
    let mut query = Vec::with_capacity(29);
    query.extend_from_slice(&QUERY_ID.to_be_bytes());
    query.extend_from_slice(&[0x01, 0x00]); // flags: recursion desired
    query.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // 1 question, no other records
    for label in ["example", "com"] {
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.push(0); // end of the name
    query.extend_from_slice(&[0, 1, 0, 1]); // type A, class IN
    query
}

/// Indicate whether the datagram is a response to our query (whatever its result is).
fn is_dns_response(datagram: &[u8]) -> bool {
    datagram.len() >= 12 && datagram[..2] == QUERY_ID.to_be_bytes() && (datagram[2] & 0x80) != 0
    // QR bit
}

/// Send a DNS query to the server, and return whether it answered.
pub fn dns_server_answers(server: IpAddr) -> io::Result<bool> {
    let socket = match server {
        IpAddr::V4(_) => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?,
        IpAddr::V6(_) => UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?,
    };
    socket.set_read_timeout(Some(TIMEOUT))?;
    socket.send_to(&build_dns_query(), (server, DNS_PORT))?;
    let mut buf = [0u8; 512];
    match socket.recv_from(&mut buf) {
        Ok((len, _)) => Ok(is_dns_response(&buf[..len])),
        Err(ref err)
            if err.kind() == io::ErrorKind::WouldBlock || err.kind() == io::ErrorKind::TimedOut =>
        {
            Ok(false)
        }
        Err(err) => Err(err),
    }
}

/// Indicate whether something (supposedly the relay server) listens on the local port.
pub fn is_listening(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&addr, TIMEOUT).is_ok()
}

/// Find the local TCP port of the "adb reverse" tunnel in the output of `adb reverse --list`.
pub fn parse_reverse_port(reverse_list: &str) -> Option<u16> {
    reverse_list.lines().find_map(|line| {
        let mut tokens = line
            .split_whitespace()
            .skip_while(|&t| t != "localabstract:gnirehtet");
        tokens.next()?;
        tokens.next()?.strip_prefix("tcp:")?.parse().ok()
    })
}

/// Find the version code of the client in the output of `dumpsys package`.
pub fn parse_version_code(dumpsys: &str) -> Option<&str> {
    const KEY: &str = "    versionCode=";
    let start = dumpsys.find(KEY)? + KEY.len();
    let end = dumpsys[start..].find(' ')?;
    Some(&dumpsys[start..start + end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_query() {
        let query = build_dns_query();
        assert_eq!(29, query.len());
        // the name is encoded as length-prefixed labels
        assert_eq!(b"\x07example\x03com\x00", &query[12..25]);
        // a query is not a response
        assert!(!is_dns_response(&query));
    }

    #[test]
    fn dns_response() {
        let mut response = build_dns_query();
        response[2] |= 0x80;
        assert!(is_dns_response(&response));
        // unexpected id
        response[0] ^= 0xff;
        assert!(!is_dns_response(&response));
        // too short
        assert!(!is_dns_response(&[0x67, 0x72, 0x80]));
    }

    #[test]
    fn reverse_port() {
        let list = "UsbFfs tcp:5000 tcp:5001\n\
                    emulator-5554 localabstract:gnirehtet tcp:31416\n";
        assert_eq!(Some(31416), parse_reverse_port(list));
        assert_eq!(None, parse_reverse_port("UsbFfs tcp:5000 tcp:5001\n"));
        assert_eq!(None, parse_reverse_port(""));
    }

    #[test]
    fn version_code() {
        let dumpsys = "Packages:\n  Package [com.genymobile.gnirehtet] (1234):\n    \
                       versionCode=13 minSdk=21 targetSdk=34\n    versionName=2.6.2\n";
        assert_eq!(Some("13"), parse_version_code(dumpsys));
        assert_eq!(None, parse_version_code("Unable to find package"));
    }
}
