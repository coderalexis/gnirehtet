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

//! The end of the usage journal, in its own process because the journal is global.

use relaylib::journal::{self, Event};
use std::fs;
use std::path::Path;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// The other threads may still be writing when the journal is stopped.
#[test]
fn nothing_is_written_after_the_end() {
    let name = format!("journal-stop-{}", process::id());
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let finished = AtomicBool::new(false);
    let last_lines: Vec<String> = thread::scope(|scope| {
        for client in 0..8 {
            let finished = &finished;
            scope.spawn(move || {
                while !finished.load(Ordering::Relaxed) {
                    journal::record(Event::ClientConnected { client });
                    // let the other threads write too
                    thread::sleep(Duration::from_millis(1));
                }
            });
        }
        let last_lines = (0..40)
            .map(|_| {
                journal::start(directory.clone(), journal::Command::Run, None);
                thread::sleep(Duration::from_millis(10));
                journal::stop(journal::StopReason::Interrupted);
                // enough to write something else
                thread::sleep(Duration::from_millis(10));
                let file = fs::read_dir(&directory).unwrap().next().unwrap().unwrap();
                let content = fs::read_to_string(file.path()).unwrap();
                content.lines().last().unwrap().to_string()
            })
            .collect();
        finished.store(true, Ordering::Relaxed);
        last_lines
    });
    fs::remove_dir_all(directory).unwrap();
    for line in last_lines {
        assert!(line.contains("\"e\":\"stop\""), "{}", line);
    }
}
