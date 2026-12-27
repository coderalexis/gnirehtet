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

//! Tests of the command `install-adb`, executed by the actual program with a fake server.

// there is no official adb for the other architectures of Linux
#![cfg(any(windows, target_os = "macos", target_arch = "x86_64"))]

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;

const ARCHIVE: &[u8] = include_bytes!("../../testdata/platform-tools.zip");

/// A directory containing the program, deleted when it is dropped.
struct Program(PathBuf);

impl Program {
    fn new(name: &str) -> Self {
        // on the same file system as the program
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "install-adb-{}{}",
            process::id(),
            name
        ));
        fs::create_dir_all(&directory).unwrap();
        let program = Self(directory);
        // Do not copy it: on Linux, a file cannot be executed as long as it is open for writing, even by
        // a process which has just been started by another test.
        fs::hard_link(env!("CARGO_BIN_EXE_gnirehtet"), program.executable()).unwrap();
        program
    }

    fn executable(&self) -> PathBuf {
        self.0.join(format!("gnirehtet{}", env::consts::EXE_SUFFIX))
    }

    fn install_adb(&self, url: &str) -> Command {
        let mut command = Command::new(self.executable());
        command
            .args(["install-adb", "-y"])
            .env("GNIREHTET_TEST_ADB_URL", url)
            .env_remove("ADB")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// The names of the files, without the program itself.
    fn list(&self) -> Vec<String> {
        list(&self.0)
            .into_iter()
            .filter(|name| !name.starts_with("gnirehtet"))
            .collect()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn list(directory: &Path) -> Vec<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// Start an HTTP server which answers to one request, then waits for the client.
///
/// The receiver is notified when the response has been sent.
fn serve(body: &'static [u8], length: usize) -> (String, mpsc::Receiver<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        let headers = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", length);
        stream.write_all(headers.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let _ = sender.send(());
        let _ = stream.read(&mut [0u8; 1]);
    });
    (url, receiver)
}

fn describe(output: &Output) -> String {
    format!(
        "{}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn install() {
    let program = Program::new("-install");
    // left by a previous execution which was killed
    fs::create_dir(program.0.join("platform-tools.tmp123")).unwrap();
    let (url, _receiver) = serve(ARCHIVE, ARCHIVE.len());
    let output = program.install_adb(&url).output().unwrap();
    let description = describe(&output);
    assert_eq!(Some(0), output.status.code(), "{}", description);
    // even with "-y"
    assert!(
        description.contains("WARNING: GNIREHTET_TEST_ADB_URL is set"),
        "{}",
        description
    );
    assert!(!description.contains("published by Google"));
    assert_eq!(vec!["platform-tools"], program.list());
    let adb = format!("adb{}", env::consts::EXE_SUFFIX);
    assert!(list(&program.0.join("platform-tools")).contains(&adb));
}

#[test]
fn invalid_archive() {
    let program = Program::new("-invalid");
    let (url, _receiver) = serve(b"invalid", 7);
    let output = program.install_adb(&url).output().unwrap();
    let description = describe(&output);
    assert_eq!(Some(3), output.status.code(), "{}", description);
    assert!(description.contains("not a valid ZIP file"));
    assert!(program.list().is_empty());
}

#[test]
#[cfg(unix)]
fn interrupted() {
    for signal in ["-INT", "-TERM"] {
        let program = Program::new(signal);
        // the end of the file is never sent
        let (url, receiver) = serve(ARCHIVE, ARCHIVE.len() + 1);
        let child = program.install_adb(&url).spawn().unwrap();
        receiver.recv().unwrap();
        assert_eq!(1, program.list().len(), "{:?}", program.list());
        // only the program receives it here, not the tool which downloads the file
        let status = Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status();
        assert!(status.unwrap().success());
        let output = child.wait_with_output().unwrap();
        let description = describe(&output);
        assert_eq!(Some(3), output.status.code(), "{}", description);
        assert!(description.contains("interrupted"), "{}", description);
        assert!(program.list().is_empty(), "{:?}", program.list());
    }
}
