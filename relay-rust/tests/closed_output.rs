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

//! Execute the actual program while nobody reads its output, like with `gnirehtet status | head -1`.

use std::env;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug)]
enum Closed {
    Stdout,
    Stderr,
}

/// Start an adb server which only reports one device, and return its port.
fn start_adb_server() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            // the program may already be terminated
            thread::spawn(|| track_devices(stream?));
        }
        io::Result::Ok(())
    });
    port
}

fn track_devices(mut stream: TcpStream) -> io::Result<()> {
    let mut request = [0; 4 + "host:track-devices".len()];
    stream.read_exact(&mut request)?;
    let devices = "phone\tdevice\n";
    write!(stream, "OKAY{:04x}{}", devices.len(), devices)?;
    // until the other side is closed
    io::copy(&mut stream, &mut io::sink())?;
    Ok(())
}

/// Return the exit status and what is printed on the other output.
fn execute(args: &[&str], closed: Closed, adb_port: u16) -> (ExitStatus, String) {
    let program = Path::new(env!("CARGO_BIN_EXE_gnirehtet"));
    let adb = program
        .with_file_name("examples")
        .join(format!("fake-adb{}", env::consts::EXE_SUFFIX));
    assert!(adb.is_file(), "execute 'cargo build --example fake-adb'");
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let mut command = Command::new(program);
    command
        .args(args)
        .env("ADB", adb)
        .env("ANDROID_ADB_SERVER_PORT", adb_port.to_string())
        .env(
            "GNIREHTET_JOURNAL",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("closed-output"),
        )
        // never used: the program must not go so far
        .env("GNIREHTET_TEST_ADB_URL", "http://127.0.0.1:1")
        .stdin(Stdio::null());
    match closed {
        Closed::Stdout => command.stdout(writer).stderr(Stdio::piped()),
        Closed::Stderr => command.stderr(writer).stdout(Stdio::piped()),
    };
    let mut child = command.spawn().unwrap();
    drop(command);
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("{:?} is still running", args);
        }
        thread::sleep(Duration::from_millis(20));
    };
    let mut other = String::new();
    match closed {
        Closed::Stdout => child.stderr.take().unwrap().read_to_string(&mut other),
        Closed::Stderr => child.stdout.take().unwrap().read_to_string(&mut other),
    }
    .unwrap();
    (status, other)
}

#[cfg(unix)]
fn is_expected(status: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(13) // SIGPIPE
}

#[cfg(not(unix))]
fn is_expected(status: ExitStatus) -> bool {
    status.code() == Some(3)
}

#[test]
fn terminate_silently() {
    let adb_port = start_adb_server();
    // the other tests may use it later, but the program does not listen on it for long
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .unwrap()
        .port()
        .to_string();
    let port = port.as_str();
    let stdout: &[&[&str]] = &[
        &["status", "-d", "192.0.2.1"],
        &["status", "--json", "-d", "192.0.2.1"],
        &["journal"],
        &["journal", "--json"],
        // only logs
        &["install"],
        &["uninstall"],
        &["reinstall"],
        &["start"],
        &["stop"],
        &["restart"],
        &["-v", "tunnel"],
        &["relay", "-p", port],
        &["run", "-p", port],
        &["autorun", "-p", port],
        &["-v", "autostart"],
    ];
    // on the other platforms, it fails before it prints anything on the standard output
    let install_adb: &[&[&str]] = if cfg!(any(windows, target_os = "macos", target_arch = "x86_64"))
    {
        &[&["install-adb"], &["install-adb", "-y"]]
    } else {
        &[]
    };
    let stderr: &[&[&str]] = &[&[], &["--help"], &["status", "--bad"], &["tunnel"]];
    let stdout = stdout
        .iter()
        .chain(install_adb)
        .map(|args| (*args, Closed::Stdout));
    let stderr = stderr.iter().map(|args| (*args, Closed::Stderr));
    for (args, closed) in stdout.chain(stderr) {
        let (status, other) = execute(args, closed, adb_port);
        assert!(
            is_expected(status),
            "{:?} {:?}: {} {}",
            args,
            closed,
            status,
            other
        );
        assert_eq!("", other, "{:?}", args);
    }
}
