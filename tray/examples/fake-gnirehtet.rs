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

//! Replace `gnirehtet` in the tests: the "devices" are files next to this program.
//!
//!  - `devices`: the serials, one per line;
//!  - `vpn-SERIAL`: the VPN is active on this device;
//!  - `other-relay`: another relay server uses the port;
//!  - `crash`: `autorun` fails as soon as this file exists;
//!  - `stop-fails`: `stop` does nothing;
//!  - `running`: written again and again by `autorun`;
//!  - `calls`: what has been executed.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::exit;
use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    // the program must be started in its own directory, where gnirehtet.apk is searched
    match args[..] {
        ["autorun", "--check-options", "-p", "0"] => {
            eprintln!("2026-12-28 10:00:00.000 ERROR Main: Invalid port: 0");
            exit(2);
        }
        ["autorun", "--check-options", ..] => {}
        ["autorun", "--journal", "--live-stats", "--ignore-devices", path] => autorun(path),
        // the other options are recorded
        ["autorun", "--live-stats", "--ignore-devices", path, ref options @ ..] => {
            record(&options.join(" "));
            autorun(path)
        }
        ["install-adb"] => install_adb(),
        ["start", "-s", serial, ..] => start(serial),
        ["status", "--json", ..] => status(),
        ["stop", "-s", serial] => stop(serial),
        ["journal", "--json", ..] => {
            println!("{}", include_str!("../../testdata/journal/report.json"))
        }
        _ => exit(1),
    }
}

fn install_adb() {
    print!("Address\nhttps://license\nContinue? [y/N] ");
    std::io::stdout().flush().unwrap();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).unwrap();
    record(&format!("install-adb {:?}", answer));
    if answer.trim() != "y" || exists("no-network") {
        eprintln!("2026-12-28 10:00:00.000 ERROR Main: Execution error: the download failed");
        exit(3);
    }
}

fn exists(name: &str) -> bool {
    Path::new(name).exists()
}

fn devices() -> Vec<String> {
    let content = fs::read_to_string("devices").unwrap_or_default();
    content.lines().map(String::from).collect()
}

fn record(call: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open("calls")
        .unwrap();
    writeln!(file, "{}", call).unwrap();
}

fn autorun(ignored: &str) {
    interruption::handle();
    if exists("other-relay") {
        eprintln!(
            "2026-12-28 10:00:00.000 ERROR Main: Execution error: cannot listen on port 31416"
        );
        exit(3);
    }
    record("autorun");
    let ignored = fs::read_to_string(ignored).unwrap_or_default();
    let is_ignored = |serial: &String| ignored.lines().any(|line| line == serial);
    for serial in devices().iter().filter(|serial| !is_ignored(serial)) {
        println!("2026-12-28 10:00:00.000 INFO Main: Starting client...");
        fs::write(format!("vpn-{}", serial), "").unwrap();
        println!("2026-12-28 10:00:00.000 INFO TunnelServer: Client #0 connected");
    }
    let mut count = 0;
    while !interruption::received() {
        if count % 50 == 0 {
            println!(
                "{{\"e\":\"stats\",\"schema\":1,\"uptime_ms\":{},\"down_bytes\":{},\"up_bytes\":{}}}",
                count * 20,
                count * 1000,
                count
            );
        }
        count += 1;
        if exists("crash") {
            exit(3);
        }
        let _ = fs::write("running", "");
        thread::sleep(Duration::from_millis(20));
    }
    record("interrupted");
}

fn status() {
    let devices: Vec<_> = devices()
        .iter()
        .map(|serial| {
            let vpn = exists(&format!("vpn-{}", serial));
            format!(
                r#"{{"serial": "{serial}", "state": "device", "ok": {vpn},
                    "apk": {{"installed": true, "version_code": 15, "compatible": true}},
                    "tunnel": {{"present": true, "port": 31416}},
                    "vpn": {{"active": {vpn}, "families": [], "dns": null}}}}"#
            )
        })
        .collect();
    // the relay server listens if "autorun" is being executed
    let _ = fs::remove_file("running");
    thread::sleep(Duration::from_millis(200));
    println!(
        r#"{{"schema": 1, "adb": {{"found": true, "error": null}},
            "relay": {{"port": 31416, "listening": {}}}, "devices": [{}]}}"#,
        exists("running") || exists("other-relay"),
        devices.join(",")
    );
}

fn start(serial: &str) {
    record(&format!("start {}", serial));
    fs::write(format!("vpn-{}", serial), "").unwrap();
}

fn stop(serial: &str) {
    record(&format!("stop {}", serial));
    if !exists("stop-fails") {
        let _ = fs::remove_file(format!("vpn-{}", serial));
    }
}

#[cfg(windows)]
mod interruption {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::core::BOOL;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    static RECEIVED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn handler(_: u32) -> BOOL {
        RECEIVED.store(true, Ordering::Relaxed);
        1
    }

    /// Like the real program.
    pub fn handle() {
        assert_ne!(0, unsafe { SetConsoleCtrlHandler(Some(handler), 1) });
    }

    pub fn received() -> bool {
        RECEIVED.load(Ordering::Relaxed)
    }
}

/// The signal terminates the program.
#[cfg(not(windows))]
mod interruption {
    pub fn handle() {}

    pub fn received() -> bool {
        false
    }
}
