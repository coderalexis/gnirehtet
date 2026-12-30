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

//! Print to the standard output and to the standard error.
//!
//! The macros of the standard library panic if nobody reads the output anymore, for example with
//! `gnirehtet status | head -1`. The ones defined here replace them in the whole program (they must be
//! declared before the other modules): in that case, they terminate it silently.

use std::fmt::Arguments;
use std::io::{self, ErrorKind, Write};
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};

static IGNORE_CLOSED: AtomicBool = AtomicBool::new(false);

macro_rules! print {
    ($($arg:tt)*) => { $crate::output::write_stdout(format_args!($($arg)*)) };
}

macro_rules! println {
    () => { print!("\n") };
    ($($arg:tt)*) => { print!("{}\n", format_args!($($arg)*)) };
}

macro_rules! eprint {
    ($($arg:tt)*) => { $crate::output::write_stderr(format_args!($($arg)*)) };
}

macro_rules! eprintln {
    ($($arg:tt)*) => { eprint!("{}\n", format_args!($($arg)*)) };
}

/// From now on, continue even if nobody reads the output anymore, because something must be finished.
pub fn ignore_closed() {
    IGNORE_CLOSED.store(true, Ordering::Relaxed);
}

pub fn write_stdout(text: Arguments) {
    check(io::stdout().write_fmt(text), "stdout");
}

pub fn flush() {
    check(io::stdout().flush(), "stdout");
}

pub fn write_stderr(text: Arguments) {
    check(io::stderr().write_fmt(text), "stderr");
}

fn check(result: io::Result<()>, name: &str) {
    match result {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::BrokenPipe => {
            if !IGNORE_CLOSED.load(Ordering::Relaxed) {
                terminate();
            }
        }
        // like the standard library
        Err(err) => panic!("failed printing to {}: {}", name, err),
    }
}

/// Like the other programs, be killed by `SIGPIPE`. Rust ignores this signal by default. It is only
/// restored here, because it must never be sent if a socket is closed.
#[cfg(unix)]
fn terminate() -> ! {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::raise(libc::SIGPIPE);
    }
    exit(crate::EXIT_EXECUTION_ERROR);
}

/// There is no such signal, so this is an execution error: the output is not complete.
#[cfg(not(unix))]
fn terminate() -> ! {
    exit(crate::EXIT_EXECUTION_ERROR);
}
