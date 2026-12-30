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

//! Execute the actual command `status` with a fake `adb`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT_MESSAGE: &str = "adb did not answer within 10 seconds";
const TIMEOUT_HINT: &str =
    "unplug the device and plug it back, or restart adb with 'adb kill-server'";

fn fake_adb() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_gnirehtet"));
    let adb = program
        .with_file_name("examples")
        .join(format!("fake-adb{}", env::consts::EXE_SUFFIX));
    assert!(adb.is_file(), "execute 'cargo build --example fake-adb'");
    adb
}

fn status(args: &[&str], variables: &[(&str, &str)]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_gnirehtet"))
        .arg("status")
        .args(args)
        // do not depend on the DNS servers of this computer
        .args(["-d", "192.0.2.1"])
        .env("ADB", fake_adb())
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    assert_eq!(Some(0), output.status.code());
    String::from_utf8(output.stdout)
        .unwrap()
        .replace("\r\n", "\n")
}

/// Same as `status()`, but adb never answers to some commands. Check that it is not left running.
fn status_with_timeout(name: &str, args: &[&str], hanging: &str) -> (String, Duration) {
    let running = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let start = Instant::now();
    let output = status(
        args,
        &[
            ("FAKE_ADB_HANG", hanging),
            ("FAKE_ADB_RUNNING", running.to_str().unwrap()),
        ],
    );
    let duration = start.elapsed();
    fs::remove_file(&running).expect("adb has not been executed");
    thread::sleep(Duration::from_millis(500));
    assert!(!running.exists(), "adb is still running");
    (output, duration)
}

#[test]
fn everything_answers() {
    let report = status(&[], &[]);
    assert!(
        report.starts_with(
            "[ OK ] The device is connected via adb\n\
             [ OK ] The client is installed on the device\n\
             [ OK ] The tunnel to port 31416 is set up\n"
        ),
        "{}",
        report
    );
    assert!(report.contains("[ OK ] The VPN is active on the device\n"));
    assert!(!report.contains(TIMEOUT_MESSAGE));
    let report = status(&["--json"], &[]);
    assert!(report.contains("\"name\": \"Google Phone\""), "{}", report);
    assert!(!report.contains(TIMEOUT_MESSAGE));
}

/// The name of the interface depends on the other VPNs.
#[test]
fn vpn_on_another_interface() {
    let variables = [("FAKE_ADB_TUN", "tun1")];
    let report = status(&[], &variables);
    assert!(
        report.contains("[ OK ] The VPN is active on the device\n"),
        "{}",
        report
    );
    let report = status(&["--json"], &variables);
    assert!(report.contains("\"active\": true"), "{}", report);
}

/// The other checks are still executed, and the client is not supposed to be missing.
#[test]
fn text_with_a_command_which_hangs() {
    let (report, duration) = status_with_timeout("text", &[], "dumpsys");
    let expected = format!(
        "[ OK ] The device is connected via adb\n\
         [FAIL] {}\n       -> {}\n\
         [ OK ] The tunnel to port 31416 is set up\n",
        TIMEOUT_MESSAGE, TIMEOUT_HINT
    );
    assert!(report.starts_with(&expected), "{}", report);
    assert!(report.contains("[ OK ] The VPN is active on the device\n"));
    assert!(duration < Duration::from_secs(20), "{:?}", duration);
}

#[test]
fn text_without_any_answer() {
    let (report, duration) = status_with_timeout("text-all", &[], "get-state,devices");
    assert!(report.starts_with(&format!("[FAIL] {}\n", TIMEOUT_MESSAGE)));
    // the same problem is not repeated
    assert_eq!(1, report.matches(TIMEOUT_MESSAGE).count(), "{}", report);
    assert!(!report.contains("No device is available"), "{}", report);
    assert!(report.contains("The relay server"), "{}", report);
    assert!(duration < Duration::from_secs(30), "{:?}", duration);
}

/// The commands are executed at the same time: the delays are not added.
#[test]
fn json_with_a_device_which_hangs() {
    let (report, duration) = status_with_timeout("json", &["--json"], "dumpsys,getprop");
    let problem = format!(
        "\"message\": \"{}\",\n          \"hint\": \"{}\"",
        TIMEOUT_MESSAGE, TIMEOUT_HINT
    );
    assert_eq!(1, report.matches(&problem).count(), "{}", report);
    assert!(report.contains("\"id\": \"device_answer\""), "{}", report);
    assert!(report.contains("\"apk\": null"), "{}", report);
    assert!(
        report.contains("\"present\": true,\n        \"port\": 31416"),
        "{}",
        report
    );
    assert!(duration < Duration::from_secs(20), "{:?}", duration);
}

#[test]
fn json_without_any_answer() {
    let (report, duration) = status_with_timeout("json-all", &["--json"], "version,devices");
    assert!(report.contains("\"found\": true"), "{}", report);
    let error = format!("\"error\": \"{}\"", TIMEOUT_MESSAGE);
    assert!(report.contains(&error), "{}", report);
    assert!(report.contains(TIMEOUT_HINT), "{}", report);
    assert!(report.contains("\"id\": \"adb\""), "{}", report);
    assert!(duration < Duration::from_secs(20), "{:?}", duration);
}
