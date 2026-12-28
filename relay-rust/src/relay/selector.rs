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
use mio::event::{Event, Source};
use mio::{Events, Interest, Poll, Token, Waker};
use slab::Slab;
use std::io;
use std::mem;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const TAG: &str = "Selector";

// the tokens of the sources are indices, so they never have this value
const WAKER_TOKEN: Token = Token(usize::MAX);

pub trait EventHandler {
    fn on_ready(&self, selector: &mut Selector, event: &Event);
}

impl<F> EventHandler for F
where
    F: Fn(&mut Selector, &Event),
{
    fn on_ready(&self, selector: &mut Selector, event: &Event) {
        self(selector, event);
    }
}

struct Registration {
    handler: Rc<dyn EventHandler>,
    // whether the source is currently registered to the poll (it is not when it has no interests)
    registered: bool,
}

/// Event loop selector.
///
/// The underlying poll (mio) is edge-triggered: an event is reported only once, when a source
/// _becomes_ ready. The relay is designed for level-triggered events instead (a source is reported
/// as long as it _is_ ready, according to the interests it is registered with).
///
/// To get the level-triggered behavior, a source must be rearmed by calling `reregister()` after
/// its events have been handled (even if its interests did not change): this makes the poll report
/// the source again if it is still ready.
///
/// In addition, contrary to mio, a source may be registered with no interests (`None`).
pub struct Selector {
    poll: Poll,
    registrations: Slab<Registration>,
    // tokens to be removed after all the current poll events are executed
    tokens_to_remove: Vec<Token>,
    waker: Arc<Waker>,
    woken_up: bool,
}

impl Selector {
    pub fn create() -> io::Result<Self> {
        let poll = Poll::new()?;
        let waker = Arc::new(Waker::new(poll.registry(), WAKER_TOKEN)?);
        Ok(Self {
            poll,
            registrations: Slab::with_capacity(1024),
            tokens_to_remove: Vec::new(),
            waker,
            woken_up: false,
        })
    }

    /// Return the object which allows another thread to interrupt `poll()`.
    pub fn waker(&self) -> Arc<Waker> {
        self.waker.clone()
    }

    /// Indicate whether the waker has been used since the last call.
    pub fn take_woken_up(&mut self) -> bool {
        mem::take(&mut self.woken_up)
    }

    pub fn register<S, H>(
        &mut self,
        source: &mut S,
        handler: H,
        interests: Option<Interest>,
    ) -> io::Result<Token>
    where
        S: Source + ?Sized,
        H: EventHandler + 'static,
    {
        let token = Token(self.registrations.insert(Registration {
            handler: Rc::new(handler),
            registered: interests.is_some(),
        }));
        if let Some(interests) = interests {
            if let Err(err) = self.poll.registry().register(source, token, interests) {
                // remove the token we just added
                self.registrations.remove(token.0);
                return Err(err);
            }
        }
        Ok(token)
    }

    /// Set the interests of a source, and rearm it: if it is ready for any of these interests, an
    /// event will be reported on the next poll.
    pub fn reregister<S>(
        &mut self,
        source: &mut S,
        token: Token,
        interests: Option<Interest>,
    ) -> io::Result<()>
    where
        S: Source + ?Sized,
    {
        let registration = self
            .registrations
            .get_mut(token.0)
            .expect("Token not found");
        let registry = self.poll.registry();
        match (registration.registered, interests) {
            (true, Some(interests)) => registry.reregister(source, token, interests),
            (false, Some(interests)) => {
                registry.register(source, token, interests)?;
                registration.registered = true;
                Ok(())
            }
            (true, None) => {
                registration.registered = false;
                registry.deregister(source)
            }
            (false, None) => Ok(()),
        }
    }

    pub fn deregister<S>(&mut self, source: &mut S, token: Token) -> io::Result<()>
    where
        S: Source + ?Sized,
    {
        // remove them before next poll()
        self.tokens_to_remove.push(token);
        let registration = self
            .registrations
            .get_mut(token.0)
            .expect("Token not found");
        if registration.registered {
            registration.registered = false;
            self.poll.registry().deregister(source)?;
        }
        Ok(())
    }

    fn clean_removed_tokens(&mut self) {
        for &token in &self.tokens_to_remove {
            self.registrations.remove(token.0);
        }
        self.tokens_to_remove.clear();
    }

    pub fn poll(&mut self, events: &mut Events, timeout: Option<Duration>) -> io::Result<()> {
        self.poll.poll(events, timeout)
    }

    pub fn run_handlers(&mut self, events: &Events) {
        for event in events {
            debug!(target: TAG, "event={:?}", event);
            if event.token() == WAKER_TOKEN {
                self.woken_up = true;
                continue;
            }
            let handler = self
                .registrations
                .get(event.token().0)
                .expect("Token not found")
                .handler
                .clone();
            handler.on_ready(self, event);
        }

        // remove the tokens marked as removed
        self.clean_removed_tokens();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mio::net::TcpStream;
    use std::cell::{Cell, RefCell};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    struct Fixture {
        selector: Selector,
        // the remote side of the registered stream
        peer: std::net::TcpStream,
        stream: Rc<RefCell<TcpStream>>,
        token: Token,
        received: Rc<RefCell<Vec<u8>>>,
    }

    // Register a connected stream with a handler reading only 1 byte per event (so the stream is
    // typically still readable once the event is handled), rearming the stream if requested.
    fn create_fixture(rearm: bool) -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (peer, _) = listener.accept().unwrap();

        let mut selector = Selector::create().unwrap();
        let stream = Rc::new(RefCell::new(stream));
        let received = Rc::new(RefCell::new(Vec::new()));
        let token_cell = Rc::new(Cell::new(Token(0)));

        let handler = {
            let stream = stream.clone();
            let received = received.clone();
            let token_cell = token_cell.clone();
            move |selector: &mut Selector, event: &Event| {
                let mut stream = stream.borrow_mut();
                if event.is_readable() {
                    let mut buf = [0u8; 1];
                    if let Ok(1) = stream.read(&mut buf) {
                        received.borrow_mut().push(buf[0]);
                    }
                }
                if rearm {
                    selector
                        .reregister(&mut *stream, token_cell.get(), Some(Interest::READABLE))
                        .unwrap();
                }
            }
        };
        let token = selector
            .register(&mut *stream.borrow_mut(), handler, Some(Interest::READABLE))
            .unwrap();
        token_cell.set(token);

        Fixture {
            selector,
            peer,
            stream,
            token,
            received,
        }
    }

    // Run the event loop until the expected number of bytes is received or the duration elapsed
    fn run(fixture: &mut Fixture, expected_len: usize, duration: Duration) {
        let mut events = Events::with_capacity(16);
        let deadline = Instant::now() + duration;
        while fixture.received.borrow().len() < expected_len {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let timeout = Some(deadline - now);
            match fixture.selector.poll(&mut events, timeout) {
                Ok(_) => fixture.selector.run_handlers(&events),
                Err(ref err) if err.kind() == io::ErrorKind::Interrupted => (),
                Err(err) => panic!("poll failed: {}", err),
            }
        }
    }

    #[test]
    fn rearm_reports_a_source_which_is_still_ready() {
        let mut fixture = create_fixture(true);
        fixture.peer.write_all(b"0123456789").unwrap();
        // only 1 byte is consumed per event, so every byte requires the source to be reported again
        run(&mut fixture, 10, Duration::from_secs(10));
        assert_eq!(b"0123456789", &fixture.received.borrow()[..]);
    }

    #[test]
    fn source_without_interests_is_not_reported() {
        let mut fixture = create_fixture(true);
        let token = fixture.token;

        // disable the events
        fixture
            .selector
            .reregister(&mut *fixture.stream.borrow_mut(), token, None)
            .unwrap();
        fixture.peer.write_all(b"abc").unwrap();
        run(&mut fixture, 1, Duration::from_millis(300));
        assert!(fixture.received.borrow().is_empty());

        // enable them again: the pending data must be reported
        fixture
            .selector
            .reregister(
                &mut *fixture.stream.borrow_mut(),
                token,
                Some(Interest::READABLE),
            )
            .unwrap();
        run(&mut fixture, 3, Duration::from_secs(10));
        assert_eq!(b"abc", &fixture.received.borrow()[..]);
    }

    #[test]
    fn deregistered_source_is_not_reported() {
        let mut fixture = create_fixture(true);
        let token = fixture.token;
        fixture
            .selector
            .deregister(&mut *fixture.stream.borrow_mut(), token)
            .unwrap();
        fixture.peer.write_all(b"abc").unwrap();
        run(&mut fixture, 1, Duration::from_millis(300));
        assert!(fixture.received.borrow().is_empty());
    }
}
