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

use chrono::prelude::Local;
use log::*;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};

static LOGGER: SimpleLogger = SimpleLogger;
const DEFAULT_LEVEL: LevelFilter = LevelFilter::Info;
static ONLY_STDERR: AtomicBool = AtomicBool::new(false);

pub struct SimpleLogger;

impl Log for SimpleLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= max_level()
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let date = Local::now();
            let formatted_date = date.format("%Y-%m-%d %H:%M:%S%.3f");
            let msg = format!(
                "{} {} {}: {}",
                formatted_date,
                record.level(),
                record.target(),
                record.args()
            );
            if record.level() == Level::Error || ONLY_STDERR.load(Ordering::Relaxed) {
                eprintln!("{}", msg);
            } else {
                println!("{}", msg);
            }
        }
    }

    fn flush(&self) {
        io::stdout().flush().unwrap();
        io::stderr().flush().unwrap();
    }
}

pub fn init() -> Result<(), SetLoggerError> {
    set_max_level(DEFAULT_LEVEL);
    set_logger(&LOGGER)
}

/// Print all the logs on the standard error, so that they are not mixed with the output of a command
/// intended to be parsed.
pub fn use_only_stderr() {
    ONLY_STDERR.store(true, Ordering::Relaxed);
}

/// Change the log level (for all the threads).
pub fn set_level(level: LevelFilter) {
    set_max_level(level);
}
