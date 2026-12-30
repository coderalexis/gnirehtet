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

//! Start the relay server.

use crate::execution_error::CommandExecutionError;
use crate::TAG;
use relaylib::journal::{self, ErrorCategory, Event, StopReason};
use relaylib::live_stats;
use std::io;
use std::net::{Ipv4Addr, TcpListener};

/// Fail before changing anything on the device if the relay server cannot be started.
pub fn check_port_available(port: u16) -> Result<(), CommandExecutionError> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|err| {
        let message = format!(
            "cannot listen on port {} (is another relay server already started?): {}",
            port, err
        );
        io::Error::new(err.kind(), message)
    })?;
    Ok(())
}

pub fn cmd_relay(port: u16) -> Result<(), CommandExecutionError> {
    /// Write the end of the journal, even in case of panic: the relay server only stops on error.
    struct JournalGuard;

    impl Drop for JournalGuard {
        fn drop(&mut self) {
            journal::record(Event::Error(ErrorCategory::Relay));
            journal::stop(StopReason::Error);
        }
    }

    let _guard = JournalGuard;
    info!(target: TAG, "Starting relay server on port {}...", port);
    relaylib::relay(port)?;
    Ok(())
}

/// Print the counters for another program, if it is requested.
pub fn start_live_stats(requested: bool) -> io::Result<()> {
    if requested {
        live_stats::start()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_not_available() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let err = check_port_available(port).unwrap_err().to_string();
        assert!(err.contains(&format!("cannot listen on port {}", port)));
    }

    /// The relay server must be able to listen on the port just after it has been checked.
    #[test]
    fn port_available_after_check() {
        // The other tests, executed in parallel, may use a port which has just been released, so try
        // several ones: they would all fail if the check itself prevented to use the port.
        let mut errors = Vec::new();
        for _ in 0..10 {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            drop(listener);
            let result = check_port_available(port)
                .map_err(|err| err.to_string())
                .and_then(|_| {
                    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|err| err.to_string())
                });
            match result {
                Ok(_) => return,
                Err(err) => errors.push(err),
            }
        }
        panic!("{:?}", errors);
    }
}
