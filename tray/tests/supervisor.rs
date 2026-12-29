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

//! Execute the real program (without its user interface) with a fake `gnirehtet`.

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use traylib::cli::Cli;
use traylib::controller::{Controller, Event, UserInterface};
use traylib::machine::{State, View};
use traylib::platform::EXECUTABLE_SUFFIX;
use traylib::settings::Settings;
use traylib::supervisor::ARGUMENT;
use traylib::traffic::Traffic;
use traylib::{ignored_devices, machine::Link};

const TIMEOUT: Duration = Duration::from_secs(30);

/// A directory containing the program and the fake `gnirehtet`, deleted at the end of the test.
struct Installation {
    directory: PathBuf,
}

impl Installation {
    fn new(devices: &[&str]) -> Self {
        static NEXT_ID: AtomicU32 = AtomicU32::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let name = format!("gnirehtet tray {} {}", std::process::id(), id);
        let installation = Self {
            directory: env::temp_dir().join(name),
        };
        fs::create_dir_all(&installation.directory).unwrap();
        let program = Path::new(env!("CARGO_BIN_EXE_gnirehtet-tray"));
        let fake = program
            .with_file_name("examples")
            .join(format!("fake-gnirehtet{}", EXECUTABLE_SUFFIX));
        assert!(
            fake.is_file(),
            "execute 'cargo build --example fake-gnirehtet'"
        );
        fs::copy(program, installation.program()).unwrap();
        let gnirehtet = format!("gnirehtet{}", EXECUTABLE_SUFFIX);
        fs::copy(fake, installation.directory.join(gnirehtet)).unwrap();
        installation.write("devices", &devices.join("\n"));
        installation
    }

    fn program(&self) -> PathBuf {
        self.directory
            .join(format!("gnirehtet-tray{}", EXECUTABLE_SUFFIX))
    }

    fn write(&self, name: &str, content: &str) {
        fs::write(self.directory.join(name), content).unwrap();
    }

    fn exists(&self, name: &str) -> bool {
        self.directory.join(name).exists()
    }

    fn calls(&self) -> Vec<String> {
        let content = fs::read_to_string(self.directory.join("calls")).unwrap_or_default();
        content.lines().map(String::from).collect()
    }

    /// Indicate whether `gnirehtet autorun` is being executed.
    fn is_running(&self) -> bool {
        // "status" also deletes this file
        let _ = fs::remove_file(self.directory.join("running"));
        thread::sleep(Duration::from_millis(500));
        self.exists("running")
    }

    /// Start the supervisor, as the user interface does.
    fn supervise(&self) -> Child {
        Command::new(self.program())
            .arg(ARGUMENT)
            // the current directory must not matter
            .current_dir(env::temp_dir())
            .env("GNIREHTET_TRAY_DIR", self.directory.join("settings"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        // an executable cannot be deleted immediately after its end on Windows
        for _ in 0..20 {
            if fs::remove_dir_all(&self.directory).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn wait_until<F: Fn() -> bool>(what: &str, condition: F) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "timeout: {}", what);
        thread::sleep(Duration::from_millis(50));
    }
}

/// On the other systems, the fake program is terminated by the signal, so it does not record it.
fn with_interruption(calls: &[&str]) -> Vec<String> {
    calls
        .iter()
        .filter(|call| cfg!(windows) || **call != "interrupted")
        .map(|call| call.to_string())
        .collect()
}

fn read_all(child: &mut Child) -> String {
    let mut output = String::new();
    let mut stdout = child.stdout.take().unwrap();
    stdout.read_to_string(&mut output).unwrap();
    output
}

/// This is also what happens when the user interface is killed.
#[test]
fn stop_everything_when_the_input_is_closed() {
    let installation = Installation::new(&["phone", "tablet"]);
    let mut supervisor = installation.supervise();
    wait_until("start", || installation.exists("vpn-tablet"));
    assert!(installation.is_running());

    drop(supervisor.stdin.take());
    let output = read_all(&mut supervisor);
    assert!(supervisor.wait().unwrap().success());
    assert!(!installation.is_running());
    assert!(!installation.exists("vpn-phone") && !installation.exists("vpn-tablet"));
    assert_eq!(
        with_interruption(&["autorun", "interrupted", "stop phone", "stop tablet"]),
        installation.calls()
    );
    assert!(!output.contains("not-stopped"), "{}", output);
}

#[test]
fn report_what_could_not_be_stopped() {
    let installation = Installation::new(&["phone"]);
    installation.write("stop-fails", "");
    let mut supervisor = installation.supervise();
    wait_until("start", || installation.exists("vpn-phone"));
    drop(supervisor.stdin.take());
    let output = read_all(&mut supervisor);
    assert!(
        output.contains("not-stopped the VPN may still be active on phone"),
        "{}",
        output
    );
    assert_eq!(
        with_interruption(&[
            "autorun",
            "interrupted",
            "stop phone",
            "stop phone",
            "stop phone"
        ]),
        installation.calls()
    );
}

#[test]
fn stop_the_clients_if_gnirehtet_fails() {
    let installation = Installation::new(&["phone"]);
    let mut supervisor = installation.supervise();
    wait_until("start", || installation.exists("vpn-phone"));
    installation.write("crash", "");
    // the input is still open
    let _input = supervisor.stdin.take();
    read_all(&mut supervisor);
    assert_eq!(vec!["autorun", "stop phone"], installation.calls());
}

/// Typically, the user has already started `gnirehtet` in a console.
#[test]
fn do_not_stop_the_clients_of_another_relay() {
    let installation = Installation::new(&["phone"]);
    installation.write("vpn-phone", "");
    installation.write("other-relay", "");
    let mut supervisor = installation.supervise();
    let _input = supervisor.stdin.take();
    let output = read_all(&mut supervisor);
    let expected = "error Execution error: cannot listen on port 31416\nactivity\nfailed\n";
    assert_eq!(expected, output);
    assert!(installation.exists("vpn-phone"));
    assert!(installation.calls().is_empty());
}

/// Report a real connection, but not the logs.
#[test]
fn report_activity() {
    let installation = Installation::new(&["phone"]);
    let mut supervisor = installation.supervise();
    let mut lines = BufReader::new(supervisor.stdout.take().unwrap()).lines();
    // the client is started, then it has been connected for one second
    let is_stats = |line: &String| line.starts_with("stats ");
    let mut stats = Vec::new();
    let mut activities = 0;
    while activities < 2 {
        let line = lines.next().unwrap().unwrap();
        if is_stats(&line) {
            stats.push(line);
        } else {
            assert_eq!("activity", line);
            activities += 1;
        }
    }
    assert_eq!("stats 0 0 0", stats[0]);
    drop(supervisor.stdin.take());
    assert!(lines.all(|line| is_stats(&line.unwrap())));
    supervisor.wait().unwrap();
}

/// The clients cannot be stopped in that case, but no process must be left.
#[cfg(windows)]
#[test]
fn gnirehtet_is_killed_with_the_supervisor() {
    let installation = Installation::new(&["phone"]);
    let mut supervisor = installation.supervise();
    wait_until("start", || installation.exists("vpn-phone"));
    assert!(installation.is_running());
    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
    assert!(!installation.is_running());
    assert_eq!(vec!["autorun"], installation.calls());
}

/// If the user interface is killed then started again, the first supervisor must not stop the clients
/// of the second one.
#[test]
fn wait_for_the_previous_supervisor() {
    let installation = Installation::new(&["phone"]);
    let mut first = installation.supervise();
    wait_until("start", || installation.exists("vpn-phone"));
    let mut second = installation.supervise();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(vec!["autorun"], installation.calls());
    drop(first.stdin.take());
    first.wait().unwrap();
    wait_until("second start", || {
        installation.calls().last().map(String::as_str) == Some("autorun")
            && installation.exists("vpn-phone")
    });
    assert_eq!(
        with_interruption(&["autorun", "interrupted", "stop phone", "autorun"]),
        installation.calls()
    );
    drop(second.stdin.take());
    second.wait().unwrap();
    assert!(!installation.exists("vpn-phone"));
}

enum Displayed {
    View(View),
    Traffic(Traffic),
    Notification(String),
    Exit,
}

struct FakeInterface(Sender<Displayed>);

impl UserInterface for FakeInterface {
    fn show(&self, view: &View) {
        let _ = self.0.send(Displayed::View(view.clone()));
    }

    fn show_traffic(&self, traffic: &Traffic) {
        let _ = self.0.send(Displayed::Traffic(*traffic));
    }

    fn notify(&self, message: &str) {
        let _ = self.0.send(Displayed::Notification(message.to_string()));
    }

    fn exit(&self) {
        let _ = self.0.send(Displayed::Exit);
    }
}

fn wait_state(displayed: &Receiver<Displayed>, expected: &State) {
    wait_view(displayed, |view| view.state == *expected);
}

fn wait_view<F: Fn(&View) -> bool>(displayed: &Receiver<Displayed>, condition: F) {
    loop {
        match displayed.recv_timeout(TIMEOUT).unwrap() {
            Displayed::View(view) if condition(&view) => return,
            Displayed::View(_) | Displayed::Traffic(_) => {}
            Displayed::Notification(message) => panic!("unexpected notification: {}", message),
            Displayed::Exit => panic!("unexpected exit"),
        }
    }
}

/// The whole program, except the icon and the menu.
#[test]
fn connect_disconnect_and_quit() {
    let installation = Installation::new(&["phone"]);
    let settings = installation.directory.join("settings");
    // inherited by the supervisor (the other tests set it explicitly)
    env::set_var("GNIREHTET_TRAY_DIR", &settings);
    let connected = State::Connected {
        count: 1,
        issue: None,
    };
    let start = || {
        let (sender, displayed) = mpsc::channel();
        let (events, thread) = Controller::start(
            Cli::in_directory(&installation.directory).unwrap(),
            installation.program(),
            settings.clone(),
            Settings::load(&settings).unwrap().unwrap_or_default(),
            ignored_devices::load(&settings).unwrap(),
            FakeInterface(sender),
        );
        (events, displayed, thread)
    };

    let (events, displayed, thread) = start();
    wait_state(&displayed, &State::Stopped);
    events.send(Event::Connect).unwrap();
    wait_state(&displayed, &State::Starting);
    wait_state(&displayed, &connected);
    events.send(Event::Disconnect).unwrap();
    wait_state(&displayed, &State::Stopping);
    wait_state(&displayed, &State::Stopped);
    assert!(!installation.exists("vpn-phone"));
    assert!(!installation.is_running());

    events.send(Event::Connect).unwrap();
    wait_state(&displayed, &connected);
    events.send(Event::Quit).unwrap();
    wait_state(&displayed, &State::Stopping);
    wait_state(&displayed, &State::Stopped);
    loop {
        match displayed.recv_timeout(TIMEOUT).unwrap() {
            Displayed::Exit => break,
            // the speeds are not displayed anymore
            Displayed::Traffic(traffic) => assert_eq!(None, traffic.speeds),
            _ => panic!("nothing else must be displayed"),
        }
    }
    thread.join().unwrap();
    assert!(!installation.exists("vpn-phone"));
    assert!(!installation.is_running());

    // it was connected before quitting, so it connects automatically
    let (events, displayed, thread) = start();
    wait_state(&displayed, &connected);
    events.send(Event::Disconnect).unwrap();
    wait_state(&displayed, &State::Stopped);
    events.send(Event::Quit).unwrap();
    thread.join().unwrap();

    // it was not
    let (events, displayed, thread) = start();
    events.send(Event::Quit).unwrap();
    thread.join().unwrap();
    assert!(displayed.iter().all(|displayed| match displayed {
        Displayed::View(view) => view.state == State::Stopped,
        _ => true,
    }));
    let cycle = ["autorun", "interrupted", "stop phone"];
    assert_eq!(
        with_interruption(&[cycle, cycle, cycle].concat()),
        installation.calls()
    );

    switch_devices();
}

/// Switch a device off, then on. It is called by the other test because of the environment variable.
fn switch_devices() {
    let installation = Installation::new(&["phone", "tablet"]);
    let settings = installation.directory.join("settings");
    env::set_var("GNIREHTET_TRAY_DIR", &settings);
    let start = || {
        let (sender, displayed) = mpsc::channel();
        let (events, thread) = Controller::start(
            Cli::in_directory(&installation.directory).unwrap(),
            installation.program(),
            settings.clone(),
            Settings::load(&settings).unwrap().unwrap_or_default(),
            ignored_devices::load(&settings).unwrap(),
            FakeInterface(sender),
        );
        (events, displayed, thread)
    };
    let links = |displayed: &Receiver<Displayed>, expected: [Link; 2]| {
        wait_view(displayed, |view| {
            let devices = view.devices.iter().flatten();
            devices.map(|device| device.link).eq(expected)
        });
    };
    let switch = |on| Event::Switch {
        serial: "tablet".to_string(),
        on,
    };

    let (events, displayed, thread) = start();
    // the devices are displayed although nothing is started
    events.send(Event::WindowOpened).unwrap();
    links(&displayed, [Link::Ready, Link::Ready]);
    events.send(Event::Connect).unwrap();
    links(&displayed, [Link::Connected, Link::Connected]);
    let traffic = loop {
        match displayed.recv_timeout(TIMEOUT).unwrap() {
            Displayed::Traffic(traffic) if traffic.speeds.is_some() => break traffic,
            _ => {}
        }
    };
    assert_eq!(Some((50_000, 50)), traffic.speeds);

    events.send(switch(false)).unwrap();
    links(&displayed, [Link::Connected, Link::Off]);
    wait_until("stop", || !installation.exists("vpn-tablet"));
    assert!(installation.exists("vpn-phone"));
    events.send(Event::Quit).unwrap();
    thread.join().unwrap();

    // it is still off the next time, until it is switched on
    let (events, displayed, thread) = start();
    wait_state(
        &displayed,
        &State::Connected {
            count: 1,
            issue: None,
        },
    );
    assert!(installation.exists("vpn-phone") && !installation.exists("vpn-tablet"));
    events.send(switch(true)).unwrap();
    wait_until("start", || installation.exists("vpn-tablet"));
    links(&displayed, [Link::Connected, Link::Connected]);
    events.send(Event::Disconnect).unwrap();
    wait_state(&displayed, &State::Stopped);
    assert!(!installation.exists("vpn-phone") && !installation.exists("vpn-tablet"));
    events.send(Event::Quit).unwrap();
    thread.join().unwrap();
}
