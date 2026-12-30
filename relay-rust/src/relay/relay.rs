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
use mio::Events;
use std::cell::RefCell;
use std::cmp::min;
use std::io;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::selector::Selector;
use super::tunnel_server::TunnelServer;
use super::udp_connection::IDLE_TIMEOUT_SECONDS;
use crate::journal;

const TAG: &str = "Relay";
const CLEANING_INTERVAL: Duration = Duration::from_secs(60);
// interval between two checks of the retransmission timeouts of the connections
const TICK_INTERVAL: Duration = Duration::from_millis(200);

pub struct Relay {
    port: u16,
}

impl Relay {
    pub fn new(port: u16) -> Self {
        Self { port }
    }

    pub fn run(&self) -> io::Result<()> {
        let mut selector = Selector::create()?;
        let tunnel_server = TunnelServer::create(self.port, &mut selector)?;
        info!(target: TAG, "Relay server started");
        self.poll_loop(&mut selector, &tunnel_server)
    }

    fn poll_loop(
        &self,
        selector: &mut Selector,
        tunnel_server: &Rc<RefCell<TunnelServer>>,
    ) -> io::Result<()> {
        let mut events = Events::with_capacity(1024);
        // No connection may expire before the UDP idle timeout delay.
        //
        // The deadlines do not depend on the date of the computer, which may be changed. While the
        // computer is suspended, Instant advances on Windows, but not on Linux and macOS. This is not
        // important: a UDP connection may survive a suspension, and expire normally afterwards.
        let mut next_cleaning = Instant::now() + Duration::from_secs(IDLE_TIMEOUT_SECONDS);
        let mut next_tick = Instant::now() + TICK_INTERVAL;
        loop {
            retry_on_intr!({
                let deadline = min(next_cleaning, next_tick);
                let timeout = deadline.saturating_duration_since(Instant::now());
                selector.poll(&mut events, Some(timeout))
            })?;

            if !events.is_empty() {
                selector.run_handlers(&events);
            }
            if selector.take_woken_up() {
                tunnel_server.borrow_mut().send_ping_replies(selector);
            }

            let now = Instant::now();
            if now >= next_tick {
                tunnel_server.borrow_mut().tick(selector, now);
                journal::tick(now);
                next_tick = now + TICK_INTERVAL;
            }

            if now >= next_cleaning {
                tunnel_server.borrow_mut().clean_up(selector);
                next_cleaning = now + CLEANING_INTERVAL;
            }
        }
    }
}
