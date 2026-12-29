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

//! Tests of the usage journal, written then read by the actual program.

use std::env;
use std::fs;
use std::io::Read;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);

/// A directory deleted when it is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let name = format!("journal-{}-{}", process::id(), name);
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// Return the content of all the files, recursively.
    fn content(&self) -> String {
        fn read(directory: &Path, content: &mut String) {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    read(&path, content);
                } else {
                    content.push_str(&fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut content = String::new();
        read(&self.0, &mut content);
        content
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The program, for which all the possible locations of the journal are in `directory`.
fn gnirehtet(directory: &TempDir, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gnirehtet"));
    command.args(args).env_remove("GNIREHTET_JOURNAL");
    for name in ["LOCALAPPDATA", "XDG_STATE_HOME", "HOME"] {
        command.env(name, &directory.0);
    }
    command
}

/// Print the report as JSON, and return the value of its first field having this name.
fn report_value(directory: &TempDir, name: &str) -> String {
    let output = gnirehtet(directory, &["journal", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report = String::from_utf8(output.stdout).unwrap();
    let prefix = format!("  \"{}\": ", name);
    let line = report.lines().find_map(|line| line.strip_prefix(&prefix));
    line.unwrap().trim_end_matches(',').to_string()
}

/// A relay server, killed when it is dropped.
struct Relay {
    process: Child,
    port: u16,
}

impl Relay {
    fn start(directory: &TempDir, args: &[&str], variable: Option<&Path>) -> Self {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let mut command = gnirehtet(directory, &["relay", "-p", &port.to_string()]);
        if let Some(variable) = variable {
            command.env("GNIREHTET_JOURNAL", variable);
        }
        command.args(args).stdout(Stdio::null());
        Self {
            process: command.spawn().unwrap(),
            port,
        }
    }

    /// Connect to the relay server, like the application does.
    fn connect(&self) -> TcpStream {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)) {
                Ok(mut stream) => {
                    // the id of the client
                    stream.read_exact(&mut [0; 4]).unwrap();
                    return stream;
                }
                Err(err) => assert!(Instant::now() < deadline, "Cannot connect: {}", err),
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn wait_for_events(directory: &TempDir, event: &str, count: usize) {
    let deadline = Instant::now() + TIMEOUT;
    let expected = format!("\"e\":\"{}\"", event);
    while directory.content().matches(&expected).count() < count {
        assert!(Instant::now() < deadline, "{}", directory.content());
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn connections() {
    let directory = TempDir::new("connections");
    let relay = Relay::start(&directory, &["--journal"], None);
    for i in 1..=3 {
        let client = relay.connect();
        // this is how the command "status" checks that the relay server is listening
        drop(relay.connect());
        thread::sleep(Duration::from_millis(1100));
        drop(client);
        wait_for_events(&directory, "client_disconnected", 2 * i);
    }
    drop(relay);
    assert_eq!("1", report_value(&directory, "sessions"));
    assert_eq!("2", report_value(&directory, "reconnections"));

    let content = directory.content();
    let lines: Vec<_> = content.lines().collect();
    assert!(lines[0].contains("\"e\":\"start\",\"schema\":1,"));
    assert!(lines[0].contains("\"command\":\"relay\""));
    // this is unknown for this command
    assert!(!lines[0].contains("ipv6"));
    assert!(lines[1].ends_with("\"e\":\"client_connected\",\"client\":0}"));
    // neither are the connections closed immediately reported as errors
    assert_eq!(
        12,
        lines
            .iter()
            .filter(|line| line.contains("connected"))
            .count()
    );
}

/// The end is only written if the program is interrupted, not if it is killed.
#[cfg(unix)]
#[test]
fn interruption() {
    let directory = TempDir::new("interruption");
    let mut relay = Relay::start(&directory, &["--journal"], None);
    let _client = relay.connect();
    wait_for_events(&directory, "client_connected", 1);
    let kill = Command::new("kill")
        .args(["-INT", &relay.process.id().to_string()])
        .status();
    assert!(kill.unwrap().success());
    assert_eq!(Some(0), relay.process.wait().unwrap().code());

    let content = directory.content();
    // what happened since the last minute
    let minute = content.lines().rev().nth(1);
    assert!(minute.unwrap().contains("\"e\":\"minute\""));
    let stop = content.lines().last().unwrap();
    assert!(stop.contains("\"e\":\"stop\",\"reason\":\"interrupted\",\"duration_s\":"));
}

#[test]
fn directory_of_the_environment_variable() {
    let directory = TempDir::new("variable");
    let journal = TempDir::new("variable-journal");
    let relay = Relay::start(&directory, &[], Some(&journal.0));
    let _client = relay.connect();
    wait_for_events(&journal, "client_connected", 1);
    assert_eq!("", directory.content());
}

#[test]
fn disabled_by_default() {
    let directory = TempDir::new("disabled");
    let relay = Relay::start(&directory, &[], None);
    let _client = relay.connect();
    drop(relay);
    assert_eq!(0, fs::read_dir(&directory.0).unwrap().count());

    let output = gnirehtet(&directory, &["journal"]).output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("add --journal"), "{}", text);
    assert_eq!("0", report_value(&directory, "sessions"));
}

/// The relay server works even if the journal cannot be written.
#[test]
fn directory_not_writable() {
    let directory = TempDir::new("not-writable");
    let file = directory.0.join("file");
    fs::write(&file, "content").unwrap();
    let relay = Relay::start(&directory, &["--journal"], Some(&file));
    drop(relay.connect());
    drop(relay.connect());
    assert_eq!("content", directory.content());
}

/// If another relay server is running, its journal must not be disturbed.
#[test]
fn port_not_available() {
    let directory = TempDir::new("port");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let output = gnirehtet(&directory, &["relay", "-p", &port, "--journal"])
        .output()
        .unwrap();
    assert_eq!(Some(3), output.status.code());
    assert_eq!("", directory.content());
}
