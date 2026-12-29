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
use crate::machine::{Action, Machine, View};
use crate::settings::Settings;
use crate::supervisor::{self, Message};
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

/// The methods are called from another thread than the one of the user interface.
pub trait UserInterface: Send + 'static {
    fn show(&self, view: &View);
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
    supervisor: Option<Child>,
    sender: Sender<Event>,
}

impl<U: UserInterface> Controller<U> {
    /// Start the thread. If the user left it connected, then it connects immediately.
    pub fn start(
        cli: Cli,
        program: PathBuf,
        directory: PathBuf,
        settings: Settings,
        ui: U,
    ) -> (Sender<Event>, JoinHandle<()>) {
        let (sender, receiver) = mpsc::channel();
        if settings.connect {
            let _ = sender.send(Event::Connect);
        }
        let mut controller = Self {
            cli,
            program,
            directory,
            settings,
            ui,
            machine: Machine::new(),
            supervisor: None,
            sender: sender.clone(),
        };
        let thread = thread::spawn(move || controller.run(&receiver));
        (sender, thread)
    }

    fn run(&mut self, receiver: &Receiver<Event>) {
        let mut view = self.machine.view();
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
            Some(Event::Connect) => return self.machine.on_connect(now),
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
                return self.machine.on_supervisor_exit(now);
            }
        }
        Vec::new()
    }

    fn execute(&mut self, action: Action) {
        match action {
            Action::Start => {
                if let Err(err) = self.start_supervisor() {
                    let message = format!("could not start gnirehtet: {}", err);
                    let _ = self.sender.send(Event::Supervisor(Message::Error(message)));
                    let _ = self.sender.send(Event::SupervisorExit);
                }
            }
            Action::Stop => {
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
                    self.ui
                        .notify(&format!("Could not save the settings: {}", err));
                }
            }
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

/// Read the messages until the end of the supervisor (it never shares its output with its children).
fn read_messages(stdout: ChildStdout, sender: &Sender<Event>) {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(message) = Message::parse(&line) {
            let _ = sender.send(Event::Supervisor(message));
        }
    }
    let _ = sender.send(Event::SupervisorExit);
}
