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

use crate::adb;
use crate::status;
use log::*;
use relaylib::byte_buffer::ByteBuffer;
use relaylib::journal::{self, ErrorCategory, Event};
use std::convert::Infallible;
use std::env;
use std::io::{self, Read, Write};
use std::mem;
use std::net::{SocketAddr, TcpStream};
use std::process;
use std::str;
use std::thread;
use std::time::{Duration, Instant};

const TAG: &str = "AdbMonitor";

pub trait AdbMonitorCallback {
    fn on_new_device_connected(&self, serial: &str);
}

impl<F> AdbMonitorCallback for F
where
    F: Fn(&str),
{
    fn on_new_device_connected(&self, serial: &str) {
        self(serial);
    }
}

pub struct AdbMonitor {
    callback: Box<dyn AdbMonitorCallback>,
    server_address: SocketAddr,
    buf: ByteBuffer,
    connected_devices: Vec<String>,
    // all the devices detected since the beginning: the journal only contains their index
    known_devices: Vec<String>,
    // number of consecutive failures
    failures: u32,
    // when the devices have been received for the first time on the current connection
    working_since: Option<Instant>,
    min_working_duration: Duration,
}

impl AdbMonitor {
    const TRACK_DEVICES_REQUEST: &'static [u8] = b"0012host:track-devices";
    const DEFAULT_ADB_SERVER_PORT: u16 = 5037;
    const LENGTH_FIELD_SIZE: usize = 4;
    // the length is written with 4 hexadecimal digits
    const MAX_PACKET_SIZE: usize = 0xffff;
    const BUFFER_SIZE: usize = Self::LENGTH_FIELD_SIZE + Self::MAX_PACKET_SIZE;
    const RETRY_DELAY_ADB_DAEMON_OK: u64 = 1000;
    const RETRY_DELAY_ADB_DAEMON_KO: u64 = 5000;
    const RETRY_DELAY_MAX_MS: u64 = 30000;
    /// A shorter connection is a failure, even if the adb daemon answered: for example, if two
    /// versions of adb are used at the same time, each one kills the daemon started by the other one.
    const MIN_WORKING_DURATION: Duration = Duration::from_secs(5);

    pub fn new(callback: Box<dyn AdbMonitorCallback>) -> Self {
        Self {
            callback,
            server_address: SocketAddr::from(([127, 0, 0, 1], Self::adb_server_port())),
            buf: ByteBuffer::new(Self::BUFFER_SIZE),
            connected_devices: Vec::new(),
            known_devices: Vec::new(),
            failures: 0,
            working_since: None,
            min_working_duration: Self::MIN_WORKING_DURATION,
        }
    }

    /// The port may be changed by the same environment variable as for adb.
    fn adb_server_port() -> u16 {
        env::var("ANDROID_ADB_SERVER_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(Self::DEFAULT_ADB_SERVER_PORT)
    }

    pub fn monitor(&mut self) {
        loop {
            let err = self.track_devices();
            error!(target: TAG, "Failed to monitor adb devices: {}", err);
            if self.failures == 1 {
                journal::record(Event::Error(ErrorCategory::AdbServer));
            }
            // always wait before a new attempt, whatever the error is
            Self::repair_adb_daemon(self.failures);
        }
    }

    /// Track the devices until the connection to the adb daemon is lost: this always ends with an
    /// error.
    fn track_devices(&mut self) -> io::Error {
        // Forget everything about the previous connection. In particular, if the adb daemon has been
        // restarted, then all the tunnels are lost, so all the devices must be considered as new ones,
        // even if they have never been unplugged (connected_devices is cleared below).
        self.buf = ByteBuffer::new(Self::BUFFER_SIZE);
        self.working_since = None;

        let result = TcpStream::connect(self.server_address)
            .and_then(|mut stream| self.track_devices_on_stream(&mut stream));
        if self
            .working_since
            .is_some_and(|start| start.elapsed() >= self.min_working_duration)
        {
            // the adb daemon worked, this is the first failure
            self.failures = 0;
        }
        self.failures += 1;
        for serial in mem::take(&mut self.connected_devices) {
            self.record_disconnected(&serial);
        }
        match result {
            Ok(never) => match never {},
            Err(err) => err,
        }
    }

    fn track_devices_on_stream<S: Read + Write>(
        &mut self,
        stream: &mut S,
    ) -> io::Result<Infallible> {
        stream.write_all(Self::TRACK_DEVICES_REQUEST)?;
        self.consume_okay(stream)?;
        loop {
            let packet = self.next_packet(stream)?;
            self.working_since.get_or_insert_with(Instant::now);
            self.handle_packet(packet.as_str());
        }
    }

    /// The daemon initially sends "OKAY" if it accepts the request, or "FAIL" followed by a message.
    fn consume_okay<R: Read>(&mut self, stream: &mut R) -> io::Result<()> {
        const STATUS_SIZE: usize = 4;
        while self.buf.peek().len() < STATUS_SIZE {
            self.fill_buffer_from(stream)?;
        }
        let status = String::from_utf8_lossy(&self.buf.peek()[..STATUS_SIZE]).into_owned();
        self.buf.consume(STATUS_SIZE);
        match status.as_str() {
            "OKAY" => Ok(()),
            "FAIL" => {
                let message = self.next_packet(stream)?;
                Err(io::Error::other(format!(
                    "ADB daemon refused to track the devices: {}",
                    message
                )))
            }
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unexpected response from ADB daemon: {:?}", status),
            )),
        }
    }

    fn read_packet(buf: &mut ByteBuffer) -> io::Result<Option<String>> {
        let packet_length = Self::available_packet_length(buf.peek())?;
        if let Some(len) = packet_length {
            // retrieve the content and consume the packet
            let data = Self::binary_to_string(&buf.peek()[4..len])?;
            buf.consume(len);
            Ok(Some(data))
        } else {
            Ok(None)
        }
    }

    fn next_packet<R: Read>(&mut self, stream: &mut R) -> io::Result<String> {
        loop {
            let packet = Self::read_packet(&mut self.buf)?;
            if let Some(packet) = packet {
                return Ok(packet);
            } else {
                self.fill_buffer_from(stream)?;
            }
        }
    }

    fn fill_buffer_from<R: Read>(&mut self, stream: &mut R) -> io::Result<()> {
        match self.buf.read_from(stream) {
            Ok(false) => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "ADB daemon closed the track-devices connexion",
            )),
            Ok(_) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn available_packet_length(input: &[u8]) -> io::Result<Option<usize>> {
        if input.len() < 4 {
            Ok(None)
        } else {
            // each packet contains 4 bytes representing the String length in hexa, followed by a
            // list of device information;
            // each line contains: the device serial, `\t', the state, '\n'
            // for example:
            // "00360123456789abcdef\tdevice\nfedcba9876543210\tunauthorized\n":
            //  - 0036 indicates that the data is 0x36 (54) bytes length
            //  - the device with serial 0123456789abcdef is connected
            //  - the device with serial fedcba9876543210 is unauthorized
            let len = Self::parse_length(&input[0..4])?;
            if input.len() - 4usize >= len as usize {
                Ok(Some(4usize + len as usize))
            } else {
                // not enough data
                Ok(None)
            }
        }
    }

    fn handle_packet(&mut self, packet: &str) {
        let current_connected_devices = Self::parse_connected_devices(packet);
        for serial in &current_connected_devices {
            if !self.connected_devices.contains(serial) {
                let device = self.device_index(serial);
                journal::record(Event::DeviceConnected { device });
                self.callback.on_new_device_connected(serial.as_str());
            }
        }
        let previous = mem::replace(&mut self.connected_devices, current_connected_devices);
        for serial in &previous {
            if !self.connected_devices.contains(serial) {
                self.record_disconnected(serial);
            }
        }
    }

    fn record_disconnected(&mut self, serial: &str) {
        let device = self.device_index(serial);
        journal::record(Event::DeviceDisconnected { device });
    }

    /// Return a number identifying the device until the end of the program.
    fn device_index(&mut self, serial: &str) -> usize {
        let index = self.known_devices.iter().position(|known| known == serial);
        index.unwrap_or_else(|| {
            self.known_devices.push(serial.to_string());
            self.known_devices.len() - 1
        })
    }

    fn parse_connected_devices(packet: &str) -> Vec<String> {
        status::parse_devices(packet)
            .into_iter()
            .filter(|device| device.state == status::DEVICE_READY)
            .map(|device| device.serial)
            .collect()
    }

    fn parse_length(data: &[u8]) -> io::Result<u32> {
        assert!(data.len() == 4, "Invalid length field value");
        let hexa = str::from_utf8(data).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Cannot read hexa length as UTF-8 ({})", err),
            )
        })?;
        u32::from_str_radix(hexa, 0x10).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Cannot parse hexa length ({})", err),
            )
        })
    }

    fn repair_adb_daemon(failures: u32) {
        if Self::start_adb_daemon(failures) {
            thread::sleep(Duration::from_millis(Self::compute_retry_delay(
                Self::RETRY_DELAY_ADB_DAEMON_OK,
                failures,
            )));
        } else {
            thread::sleep(Duration::from_millis(Self::compute_retry_delay(
                Self::RETRY_DELAY_ADB_DAEMON_KO,
                failures,
            )));
        }
    }

    fn compute_retry_delay(base_delay: u64, failures: u32) -> u64 {
        let exponent = failures.saturating_sub(1).min(5);
        let factor = 1u64 << exponent;
        (base_delay.saturating_mul(factor)).min(Self::RETRY_DELAY_MAX_MS)
    }

    fn start_adb_daemon(failures: u32) -> bool {
        info!(target: TAG, "Restarting adb daemon");
        let adb = match adb::find() {
            Ok(adb) => adb,
            Err(err) => {
                // only explain where it has been searched once
                if failures <= 1 {
                    error!(target: TAG, "Could not restart adb daemon: {}", err);
                } else {
                    error!(target: TAG, "Could not restart adb daemon: adb not found");
                }
                return false;
            }
        };
        match process::Command::new(&adb.path)
            .args(["start-server"])
            .status()
        {
            Ok(exit_status) => {
                if exit_status.success() {
                    true
                } else {
                    error!(
                        target: TAG,
                        "Could not restart adb daemon (exited on error)"
                    );
                    false
                }
            }
            Err(err) => {
                error!(target: TAG, "Could not restart adb daemon: {}", err);
                false
            }
        }
    }

    fn binary_to_string(data: &[u8]) -> io::Result<String> {
        let raw_content = data.to_vec();
        let content = String::from_utf8(raw_content);
        if let Ok(content) = content {
            Ok(content)
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Track-devices string is not valid UTF-8",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::starting_devices::StartingDevices;
    use std::cell::RefCell;
    use std::net::TcpListener;
    use std::rc::Rc;
    use std::sync::{mpsc, Arc, Mutex};

    #[test]
    fn test_read_valid_packet() {
        let mut buf = ByteBuffer::new(64);
        let raw = "00180123456789ABCDEF\tdevice\n".as_bytes();

        let mut cursor = io::Cursor::new(raw);
        buf.read_from(&mut cursor).unwrap();

        let packet = AdbMonitor::read_packet(&mut buf).unwrap().unwrap();
        assert_eq!("0123456789ABCDEF\tdevice\n", packet);
    }

    #[test]
    fn test_read_valid_packets() {
        let mut buf = ByteBuffer::new(64);
        let raw = "00300123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n".as_bytes();

        let mut cursor = io::Cursor::new(raw);
        buf.read_from(&mut cursor).unwrap();

        let packet = AdbMonitor::read_packet(&mut buf).unwrap().unwrap();
        assert_eq!(
            "0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n",
            packet
        );
    }

    #[test]
    fn test_read_valid_packet_with_garbage() {
        let mut buf = ByteBuffer::new(64);
        let raw = "00180123456789ABCDEF\tdevice\ngarbage".as_bytes();

        let mut cursor = io::Cursor::new(raw);
        buf.read_from(&mut cursor).unwrap();

        let packet = AdbMonitor::read_packet(&mut buf).unwrap().unwrap();
        assert_eq!("0123456789ABCDEF\tdevice\n", packet);
    }

    #[test]
    fn test_read_short_packet() {
        let mut buf = ByteBuffer::new(64);
        let raw = "00180123456789ABCDEF\tdevi".as_bytes();

        let mut cursor = io::Cursor::new(raw);
        buf.read_from(&mut cursor).unwrap();

        let packet = AdbMonitor::read_packet(&mut buf).unwrap();
        assert!(packet.is_none());
    }

    #[test]
    fn test_handle_packet_device() {
        let serial = Rc::new(RefCell::new(None));
        let serial_clone = serial.clone();

        let mut monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            serial_clone.replace(Some(serial.to_string()));
        }));
        monitor.handle_packet("0123456789ABCDEF\tdevice\n");

        assert_eq!("0123456789ABCDEF", serial.borrow().as_ref().unwrap());
    }

    #[test]
    fn test_handle_packet_offline() {
        let serial = Rc::new(RefCell::new(None));
        let serial_clone = serial.clone();

        let mut monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            serial_clone.replace(Some(serial.to_string()));
        }));
        monitor.handle_packet("0123456789ABCDEF\toffline\n");

        assert!(serial.borrow().is_none());
    }

    #[test]
    fn test_multiple_connected_devices() {
        let serials = Rc::new(RefCell::new(Vec::new()));
        let serials_clone = serials.clone();

        let mut monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            serials_clone.borrow_mut().push(serial.to_string());
        }));
        monitor.handle_packet("0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n");

        let vec = serials.borrow();
        assert_eq!(2, vec.len());
        assert_eq!("0123456789ABCDEF", vec[0]);
        assert_eq!("FEDCBA9876543210", vec[1]);
    }

    #[test]
    fn test_multiple_connected_devices_with_disconnection() {
        let serials = Rc::new(RefCell::new(Vec::new()));
        let serials_clone = serials.clone();

        let mut monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            serials_clone.borrow_mut().push(serial.to_string());
        }));
        monitor.handle_packet("0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n");
        monitor.handle_packet("0123456789ABCDEF\tdevice\n");
        monitor.handle_packet("0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n");

        let vec = serials.borrow();
        assert_eq!(3, vec.len());
        assert_eq!("0123456789ABCDEF", vec[0]);
        assert_eq!("FEDCBA9876543210", vec[1]);
        assert_eq!("FEDCBA9876543210", vec[2]);
    }

    #[test]
    fn test_device_index() {
        let mut monitor = AdbMonitor::new(Box::new(|_: &str| ()));
        monitor.handle_packet("A\tdevice\n");
        monitor.handle_packet("A\toffline\nB\tdevice\n");
        assert_eq!(["B"], monitor.connected_devices[..]);
        monitor.handle_packet("B\tdevice\nA\tdevice\n");
        // it does not change when the device is connected again
        assert_eq!(0, monitor.device_index("A"));
        assert_eq!(1, monitor.device_index("B"));
    }

    #[test]
    fn test_split_packets() {
        // several devices, more than what the initial buffer (1024 bytes) could contain
        let mut devices = String::new();
        for i in 0..100 {
            devices.push_str(&format!("emulator-{:04}\tdevice\n", i));
        }
        let raw = format!("{:04x}{}0004abc", devices.len(), devices);
        let mut buf = ByteBuffer::new(AdbMonitor::BUFFER_SIZE);
        buf.read_from(&mut io::Cursor::new(raw.as_bytes())).unwrap();
        assert_eq!(devices, AdbMonitor::read_packet(&mut buf).unwrap().unwrap());
        // the last one is not complete
        assert!(AdbMonitor::read_packet(&mut buf).unwrap().is_none());
        buf.read_from(&mut io::Cursor::new(b"d")).unwrap();
        assert_eq!("abcd", AdbMonitor::read_packet(&mut buf).unwrap().unwrap());
    }

    /// Execute a fake adb daemon, which sends one of the responses to each client then closes the
    /// connection.
    ///
    /// Return, for each connection, the error, the number of consecutive failures and the serials
    /// passed to the callback.
    fn track_devices_on_fake_daemon(
        responses: &'static [&'static [u8]],
        min_working_duration: Duration,
    ) -> Vec<(io::Error, u32, Vec<String>)> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server_address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; AdbMonitor::TRACK_DEVICES_REQUEST.len()];
                stream.read_exact(&mut request).unwrap();
                assert_eq!(AdbMonitor::TRACK_DEVICES_REQUEST, request);
                stream.write_all(response).unwrap();
            }
        });

        // in a separate thread, so that an infinite loop is reported as a failure
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let serials = Rc::new(RefCell::new(Vec::new()));
            let serials_clone = serials.clone();
            let mut monitor = AdbMonitor::new(Box::new(move |serial: &str| {
                serials_clone.borrow_mut().push(serial.to_string());
            }));
            monitor.server_address = server_address;
            monitor.min_working_duration = min_working_duration;
            for _ in responses {
                let err = monitor.track_devices();
                let result = (err, monitor.failures, serials.take());
                sender.send(result).unwrap();
            }
        });
        responses
            .iter()
            .map(|response| {
                receiver
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap_or_else(|_| panic!("Blocked after {:?}", response))
            })
            .collect()
    }

    #[test]
    fn test_connection_closed_before_okay() {
        let results = track_devices_on_fake_daemon(&[b"", b"OK", b"OKAY", b""], Duration::ZERO);
        for (i, (err, failures, serials)) in results.iter().enumerate() {
            assert_eq!(io::ErrorKind::UnexpectedEof, err.kind());
            // it is used to compute the delay before the next attempt
            assert_eq!(i as u32 + 1, *failures);
            assert!(serials.is_empty());
        }
    }

    #[test]
    fn test_request_refused() {
        let results =
            track_devices_on_fake_daemon(&[b"FAIL0007unknown", b"garbage"], Duration::ZERO);
        assert!(results[0].0.to_string().ends_with("devices: unknown"));
        assert_eq!(io::ErrorKind::InvalidData, results[1].0.kind());
        assert_eq!(2, results[1].1);
    }

    #[test]
    fn test_daemon_restarted() {
        // the last packet of each connection is truncated: it must not be read by the next one
        let responses: &[&[u8]] = &[
            b"OKAY0009A\tdevice\n0012A\tdevice\nB\tdev",
            b"",
            b"OKAY0012A\tdevice\nB\tdevice\n00",
            b"OKAYzzzz",
            b"OKAY0009A\tdevice\n",
        ];
        let results = track_devices_on_fake_daemon(responses, Duration::ZERO);
        // The tunnels are lost when the daemon is restarted, so the devices which are still connected
        // are new ones for each connection
        let serials: Vec<_> = results.iter().map(|result| result.2.join(",")).collect();
        assert_eq!(vec!["A", "", "A,B", "", "A"], serials);
        // reset once the daemon works
        let failures =
            |results: &[(_, u32, _)]| -> Vec<_> { results.iter().map(|result| result.1).collect() };
        assert_eq!(vec![1, 2, 1, 2, 1], failures(&results));

        // the daemon answers, but it is always stopped immediately
        let results = track_devices_on_fake_daemon(responses, AdbMonitor::MIN_WORKING_DURATION);
        assert_eq!(vec![1, 2, 3, 4, 5], failures(&results));
    }

    /// A device which is reported several times while its client is being started.
    #[test]
    fn test_device_flapping_while_starting() {
        let (started, start_receiver) = mpsc::channel();
        let (resume_sender, resume) = mpsc::channel::<()>();
        let resume = Arc::new(Mutex::new(resume));
        let (skipped, skip_receiver) = mpsc::channel();
        let starting_devices = StartingDevices::default();
        let mut monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            let serial = serial.to_string();
            let (started, resume, skipped) = (started.clone(), resume.clone(), skipped.clone());
            let starting_devices = starting_devices.clone();
            thread::spawn(move || {
                let start = || {
                    started.send(serial.clone()).unwrap();
                    // several starts at the same time would be blocked by the mutex, but reported above
                    resume.lock().unwrap().recv().unwrap();
                    true
                };
                if !starting_devices.run(&serial, start) {
                    skipped.send(()).unwrap();
                }
            });
        }));
        const TIMEOUT: Duration = Duration::from_secs(10);
        monitor.handle_packet("A\tdevice\n");
        assert_eq!("A", start_receiver.recv_timeout(TIMEOUT).unwrap());
        for _ in 0..3 {
            monitor.handle_packet("A\toffline\n");
            monitor.handle_packet("A\tdevice\n");
        }
        for _ in 0..3 {
            skip_receiver.recv_timeout(TIMEOUT).unwrap();
        }
        assert!(start_receiver.try_recv().is_err());

        // its tunnel may have been lost in the meantime, so it is started again, but only once
        resume_sender.send(()).unwrap();
        assert_eq!("A", start_receiver.recv_timeout(TIMEOUT).unwrap());
        resume_sender.send(()).unwrap();
        // all the senders are dropped with the monitor and its threads
        drop(monitor);
        assert_eq!(
            Err(mpsc::RecvTimeoutError::Disconnected),
            start_receiver.recv_timeout(TIMEOUT)
        );
    }

    #[test]
    fn test_retry_delay() {
        assert_eq!(1000, AdbMonitor::compute_retry_delay(1000, 1));
        assert_eq!(2000, AdbMonitor::compute_retry_delay(1000, 2));
        assert_eq!(30000, AdbMonitor::compute_retry_delay(1000, 100));
        assert_eq!(30000, AdbMonitor::compute_retry_delay(5000, 100));
    }
}
