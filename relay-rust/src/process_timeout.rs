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

//! Execute a command which may never terminate.

use std::io::{self, Read};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long to wait for the end of the output once the process is terminated.
const END_OF_OUTPUT_DELAY: Duration = Duration::from_millis(500);

/// Like `Command::output()`, but kill the process and return an error of kind `TimedOut` if it takes
/// too long. The standard error is ignored.
pub fn output(command: &mut Command, timeout: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut pipe = child.stdout.take().expect("the output is redirected");
    let (sender, receiver) = mpsc::channel();
    // It is never joined: the pipe may be kept open by another process (like the adb server, if it has
    // been started by this command).
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = pipe.read(&mut buffer) {
            if sender.send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });

    let mut stdout = Vec::new();
    let mut end_of_output = false;
    // the exit status, and when nothing more will be expected on the output
    let mut terminated = None;
    loop {
        if end_of_output {
            thread::sleep(POLL_INTERVAL);
        } else {
            match receiver.recv_timeout(POLL_INTERVAL) {
                Ok(content) => stdout.extend(content),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => end_of_output = true,
            }
        }
        if terminated.is_none() {
            let status = child.try_wait()?;
            terminated = status.map(|status| (status, Instant::now() + END_OF_OUTPUT_DELAY));
        }
        match terminated {
            Some((status, end)) if end_of_output || Instant::now() >= end => {
                return Ok(Output {
                    status,
                    stdout,
                    stderr: Vec::new(),
                });
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::ErrorKind::TimedOut.into());
            }
            _ => {}
        }
    }
}
