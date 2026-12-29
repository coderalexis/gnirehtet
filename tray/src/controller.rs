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

//! The thread which executes what the [machine](crate::machine) decides.

use crate::cli::Cli;
use crate::ignored_devices;
use crate::machine::{Action, Machine, View};
use crate::settings::Settings;
use crate::supervisor::{self, Message};
use crate::texts;
use crate::traffic::{Meter, Traffic};
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

/// The methods are called from another thread than the one of the user interface.
pub trait UserInterface: Send + 'static {
    fn show(&self, view: &View);
    /// Called every second while it is connected.
    fn show_traffic(&self, traffic: &Traffic);
    fn notify(&self, message: &str);
    /// Everything is stopped.
    fn exit(&self);
}

pub enum Event {
    Connect,
    Disconnect,
    Quit,
    /// The user opened the menu.
    MenuOpened,
    WindowOpened,
    WindowClosed,
    /// The user switched a device on or off.
    Switch {
        serial: String,
        on: bool,
    },
    /// A USB device may have been plugged or unplugged.
    DeviceChange,
    Status(Result<crate::status::Status, String>),
    Supervisor(Message),
    SupervisorExit,
}

pub struct Controller<U> {
    cli: Cli,
    /// This program, which is also the supervisor.
    program: PathBuf,
    directory: PathBuf,
    settings: Settings,
    ui: U,
    machine: Machine,
    meter: Meter,
    devices: DeviceCommands,
    supervisor: Option<Child>,
    sender: Sender<Event>,
}

impl<U: UserInterface> Controller<U> {
    /// Start the thread. `ignored` contains the devices that the user switched off. If the user left it connected, then it connects immediately.
    pub fn start(
        cli: Cli,
        program: PathBuf,
        directory: PathBuf,
        settings: Settings,
        ignored: BTreeSet<String>,
        ui: U,
    ) -> (Sender<Event>, JoinHandle<()>) {
        let (sender, receiver) = mpsc::channel();
        if settings.connect {
            let _ = sender.send(Event::Connect);
        }
        let mut controller = Self {
            devices: DeviceCommands::start(cli.clone(), sender.clone()),
            cli,
            program,
            directory,
            settings,
            ui,
            machine: Machine::new(ignored),
            meter: Meter::default(),
            supervisor: None,
            sender: sender.clone(),
        };
        let thread = thread::spawn(move || controller.run(&receiver));
        (sender, thread)
    }

    fn run(&mut self, receiver: &Receiver<Event>) {
        let mut view = self.machine.view();
        let mut traffic = self.meter.traffic();
        self.ui.show(&view);
        loop {
            let event = match self.machine.deadline() {
                Some(deadline) => {
                    let timeout = deadline.saturating_duration_since(Instant::now());
                    match receiver.recv_timeout(timeout) {
                        Ok(event) => Some(event),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                None => match receiver.recv() {
                    Ok(event) => Some(event),
                    Err(_) => return,
                },
            };
            let actions = self.handle(event);
            let new_view = self.machine.view();
            if new_view != view {
                view = new_view;
                self.ui.show(&view);
            }
            let new_traffic = self.meter.traffic();
            if new_traffic != traffic {
                traffic = new_traffic;
                self.ui.show_traffic(&traffic);
            }
            for action in actions {
                if action == Action::Exit {
                    self.ui.exit();
                    return;
                }
                self.execute(action);
            }
        }
    }

    fn handle(&mut self, event: Option<Event>) -> Vec<Action> {
        let now = Instant::now();
        match event {
            None => return self.machine.on_tick(now),
            Some(Event::Connect) => {
                if !self.machine.view().connect {
                    // this is a new session
                    self.meter = Meter::default();
                }
                return self.machine.on_connect(now);
            }
            Some(Event::Switch { serial, on }) => return self.machine.on_switch(now, &serial, on),
            Some(Event::WindowOpened) => self.machine.on_window_opened(now),
            Some(Event::WindowClosed) => self.machine.on_window_closed(),
            Some(Event::Supervisor(Message::Stats(stats))) => self.meter.on_stats(stats),
            Some(Event::Disconnect) => return self.machine.on_disconnect(now),
            Some(Event::Quit) => return self.machine.on_quit(now),
            Some(Event::Status(status)) => return self.machine.on_status(now, status),
            Some(Event::MenuOpened) => self.machine.on_menu_opened(now),
            Some(Event::DeviceChange) | Some(Event::Supervisor(Message::Activity)) => {
                self.machine.on_activity(now)
            }
            Some(Event::Supervisor(Message::Error(message))) => self.machine.on_error(&message),
            Some(Event::Supervisor(Message::Failed)) => return self.machine.on_failure(),
            Some(Event::Supervisor(Message::NotStopped(message))) => {
                return vec![Action::Notify(message)]
            }
            Some(Event::SupervisorExit) => {
                if let Some(mut supervisor) = self.supervisor.take() {
                    let _ = supervisor.wait();
                }
                self.meter.on_stop();
                return self.machine.on_supervisor_exit(now);
            }
        }
        Vec::new()
    }

    fn execute(&mut self, action: Action) {
        match action {
            Action::Start => {
                self.devices.enable(true);
                if let Err(err) = self.start_supervisor() {
                    let message = texts::start_error(err);
                    let _ = self.sender.send(Event::Supervisor(Message::Error(message)));
                    let _ = self.sender.send(Event::SupervisorExit);
                }
            }
            Action::Stop => {
                self.devices.enable(false);
                if let Some(supervisor) = &mut self.supervisor {
                    // this is the request to stop
                    drop(supervisor.stdin.take());
                }
            }
            Action::Kill => {
                if let Some(supervisor) = &mut self.supervisor {
                    let _ = supervisor.kill();
                }
            }
            Action::CheckStatus => {
                let cli = self.cli.clone();
                let sender = self.sender.clone();
                thread::spawn(move || {
                    let _ = sender.send(Event::Status(cli.status()));
                });
            }
            Action::Save(connect) => {
                self.settings.connect = connect;
                if let Err(err) = self.settings.save(&self.directory) {
                    self.ui.notify(&texts::save_settings_error(err));
                }
            }
            Action::SaveIgnored(serials) => {
                if let Err(err) = ignored_devices::save(&self.directory, &serials) {
                    self.ui.notify(&texts::save_settings_error(err));
                }
            }
            Action::StartDevice(serial) => self.devices.send(serial, true),
            Action::StopDevice(serial) => self.devices.send(serial, false),
            Action::Notify(message) => self.ui.notify(&message),
            Action::Exit => unreachable!("handled by the caller"),
        }
    }

    fn start_supervisor(&mut self) -> io::Result<()> {
        let mut child = Command::new(&self.program)
            .arg(supervisor::ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child.stdout.take().expect("the output is redirected");
        self.supervisor = Some(child);
        let sender = self.sender.clone();
        thread::spawn(move || read_messages(stdout, &sender));
        Ok(())
    }
}

/// Start and stop the clients on some devices, one after the other: two commands about the same device
/// must not be executed in another order.
struct DeviceCommands {
    sender: Sender<(String, bool)>,
    enabled: Arc<AtomicBool>,
}

impl DeviceCommands {
    fn start(cli: Cli, events: Sender<Event>) -> Self {
        let (sender, receiver) = mpsc::channel::<(String, bool)>();
        let enabled = Arc::new(AtomicBool::new(false));
        let commands = Self {
            sender,
            enabled: enabled.clone(),
        };
        thread::spawn(move || {
            for (serial, start) in receiver {
                if !enabled.load(Ordering::Relaxed) {
                    // the supervisor is stopping all the devices
                    continue;
                }
                // if it fails, then the status explains why
                let _ = if start {
                    cli.start(&serial)
                } else {
                    cli.stop(&serial)
                };
                let _ = events.send(Event::DeviceChange);
            }
        });
        commands
    }

    fn enable(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    fn send(&self, serial: String, start: bool) {
        // it fails if the thread panicked: the status will not be the expected one
        let _ = self.sender.send((serial, start));
    }
}

/// Read the messages until the end of the supervisor (it never shares its output with its children).
fn read_messages(stdout: ChildStdout, sender: &Sender<Event>) {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(message) = Message::parse(&line) {
            let _ = sender.send(Event::Supervisor(message));
        }
    }
    let _ = sender.send(Event::SupervisorExit);
}
