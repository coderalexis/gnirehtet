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

use crate::cli::{find_error, Cli};
use crate::ignored_devices;
use crate::journal::Summary;
use crate::machine::{Action, Machine, State, View};
use crate::pages::{AdbInstall, JournalContent, JournalView, Panel, Saving};
use crate::reason::Reason;
use crate::settings::{LanguageChoice, Options, Settings};
use crate::supervisor::{self, Message};
use crate::texts::{self, Language};
use crate::traffic::{Meter, Traffic};
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, PipeReader, Read, Write};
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
    /// The content of the other pages of the window changed.
    fn show_panel(&self, panel: &Panel);
    fn notify(&self, message: &str);
    /// Everything is stopped.
    fn exit(&self);
}

#[derive(Debug, PartialEq)]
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
    /// Try again to connect the devices which are not connected.
    Retry,
    /// The guide is displayed, or not anymore.
    GuideOpened(bool),
    /// Change a setting which is used immediately.
    Change(Change),
    /// Save the options of the connection, if `gnirehtet` accepts them.
    SaveOptions(Options),
    /// The user confirmed how to use the options.
    ApplyOptions {
        reconnect: bool,
    },
    CancelOptions,
    OptionsChecked(Options, Result<(), String>),
    /// Request what must be displayed before installing adb.
    OfferAdb,
    AcceptAdb,
    CancelAdb,
    Adb(u32, AdbOutput),
    LoadJournal(Option<u32>),
    JournalLoaded(Option<u32>, Result<Summary, String>),
    /// A USB device may have been plugged or unplugged.
    DeviceChange,
    Status(Result<crate::status::Status, String>),
    Supervisor(Message),
    SupervisorExit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Reconnect(bool),
    Language(LanguageChoice),
}

/// What `gnirehtet install-adb` printed.
#[derive(Debug, PartialEq, Eq)]
pub enum AdbOutput {
    /// It is waiting for a confirmation.
    Offer(String),
    /// It is terminated.
    End(String),
}

/// The end of the text printed by `gnirehtet install-adb` before waiting for a confirmation.
const ADB_QUESTION: &str = "Continue? [y/N] ";

pub struct Controller<U> {
    cli: Cli,
    /// This program, which is also the supervisor.
    program: PathBuf,
    directory: PathBuf,
    panel: Panel,
    /// The options that the user wants to save.
    candidate: Option<Options>,
    /// `gnirehtet install-adb`, until it is terminated or cancelled.
    adb: Option<Child>,
    /// Identify the current execution, to ignore the previous ones.
    adb_id: u32,
    system_language: Language,
    ui: U,
    machine: Machine,
    meter: Meter,
    devices: DeviceCommands,
    supervisor: Option<Child>,
    sender: Sender<Event>,
}

impl<U: UserInterface> Controller<U> {
    /// Start the thread. `ignored` contains the devices that the user switched off. If the user left it
    /// connected, then it connects immediately (unless the settings disable it).
    pub fn start(
        mut cli: Cli,
        program: PathBuf,
        directory: PathBuf,
        mut settings: Settings,
        ignored: BTreeSet<String>,
        system_language: Language,
        ui: U,
    ) -> (Sender<Event>, JoinHandle<()>) {
        let (sender, receiver) = mpsc::channel();
        settings.connect &= settings.reconnect;
        if settings.connect {
            let _ = sender.send(Event::Connect);
        }
        cli.options = settings.options.clone();
        let mut controller = Self {
            devices: DeviceCommands::start(sender.clone()),
            cli,
            program,
            directory,
            panel: Panel {
                settings,
                ..Panel::default()
            },
            candidate: None,
            adb: None,
            adb_id: 0,
            system_language,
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
        let mut panel = self.panel.clone();
        self.ui.show_panel(&panel);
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
            if matches!(new_view.state, State::Connected { .. }) && !self.panel.settings.guide_done
            {
                // it works: the guide is not necessary anymore
                self.panel.settings.guide_done = true;
                self.save_settings();
            }
            let language_changed = self.panel.settings.language != panel.settings.language;
            if self.panel != panel {
                panel = self.panel.clone();
                self.ui.show_panel(&panel);
            }
            if new_view != view || language_changed {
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
            Some(Event::Retry) => return self.machine.on_retry(now),
            Some(Event::GuideOpened(open)) => self.machine.on_guide(now, open),
            Some(Event::Change(change)) => {
                match change {
                    Change::Reconnect(value) => self.panel.settings.reconnect = value,
                    Change::Language(language) => {
                        self.panel.settings.language = language;
                        texts::set_language(language.resolve(self.system_language));
                    }
                }
                self.save_settings();
            }
            Some(Event::SaveOptions(options)) => self.check_options(options),
            Some(Event::OptionsChecked(options, result)) => {
                self.on_options_checked(options, result)
            }
            Some(Event::ApplyOptions { reconnect }) => {
                if let Some(options) = self.candidate.take() {
                    self.save_options(options);
                    if reconnect {
                        self.panel.saving = Saving::Saved;
                        return self.machine.on_reconnect(now);
                    }
                    self.panel.saving = Saving::SavedForLater;
                }
            }
            Some(Event::CancelOptions) => {
                self.candidate = None;
                self.panel.saving = Saving::Idle;
            }
            Some(Event::OfferAdb) => self.offer_adb(),
            Some(Event::AcceptAdb) => self.accept_adb(),
            Some(Event::CancelAdb) => self.cancel_adb(),
            Some(Event::Adb(id, output)) if id == self.adb_id => self.on_adb_output(now, output),
            Some(Event::Adb(..)) => {}
            Some(Event::LoadJournal(days)) => self.load_journal(days),
            Some(Event::JournalLoaded(days, result)) => {
                // the user may have chosen another period
                if let Some(journal) = self.panel.journal.as_mut().filter(|j| j.days == days) {
                    journal.content = match result {
                        Ok(summary) => JournalContent::Ready(summary),
                        Err(err) => JournalContent::Failed(err),
                    };
                }
            }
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
            Some(Event::Supervisor(Message::NotStopped(devices))) => {
                return vec![Action::Notify(Reason::NotStopped(devices))]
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
                self.cli.options = self.panel.settings.options.clone();
                self.devices.enable(true);
                if let Err(err) = self.start_supervisor() {
                    self.machine.on_start_error(err.to_string());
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
                self.panel.settings.connect = connect;
                self.save_settings();
            }
            Action::SaveIgnored(serials) => {
                if let Err(err) = ignored_devices::save(&self.directory, &serials) {
                    self.ui.notify(&Reason::SaveError(err.to_string()).text());
                }
            }
            Action::StartDevice(serial) => self.devices.send(&self.cli, serial, true),
            Action::StopDevice(serial) => self.devices.send(&self.cli, serial, false),
            Action::Notify(reason) => self.ui.notify(&reason.text()),
            Action::Exit => unreachable!("handled by the caller"),
        }
    }

    fn save_settings(&self) {
        if let Err(err) = self.panel.settings.save(&self.directory) {
            self.ui.notify(&Reason::SaveError(err.to_string()).text());
        }
    }

    fn check_options(&mut self, options: Options) {
        self.candidate = Some(options.clone());
        self.panel.saving = Saving::Checking;
        let cli = self.cli.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = cli.check_options(&options);
            let _ = sender.send(Event::OptionsChecked(options, result));
        });
    }

    fn on_options_checked(&mut self, options: Options, result: Result<(), String>) {
        if self.candidate.as_ref() != Some(&options) || self.panel.saving != Saving::Checking {
            // cancelled
            return;
        }
        if let Err(err) = result {
            self.candidate = None;
            self.panel.saving = Saving::Refused(err);
        } else if self.machine.view().connect && options != self.cli.options {
            self.panel.saving = Saving::Confirm;
        } else {
            self.candidate = None;
            self.save_options(options);
            self.panel.saving = Saving::Saved;
        }
    }

    fn save_options(&mut self, options: Options) {
        self.panel.settings.options = options;
        self.save_settings();
        if self.machine.view().state == State::Stopped {
            // otherwise, the options of the current connection must still be used to check and stop it
            self.cli.options = self.panel.settings.options.clone();
        }
    }

    fn offer_adb(&mut self) {
        if self.adb.is_some() {
            return;
        }
        self.adb_id += 1;
        match self.cli.install_adb() {
            Ok((child, reader)) => {
                self.adb = Some(child);
                self.panel.adb = AdbInstall::Loading;
                let (id, sender) = (self.adb_id, self.sender.clone());
                thread::spawn(move || read_adb_output(reader, id, &sender));
            }
            Err(err) => self.panel.adb = AdbInstall::Failed(err.to_string()),
        }
    }

    /// The user accepted what is displayed.
    fn accept_adb(&mut self) {
        if !matches!(self.panel.adb, AdbInstall::Offer(_)) {
            return;
        }
        if let Some(mut stdin) = self.adb.as_mut().and_then(|child| child.stdin.take()) {
            // on failure, the end of the command is reported
            let _ = stdin.write_all(b"y\n");
            self.panel.adb = AdbInstall::Installing;
        }
    }

    fn cancel_adb(&mut self) {
        if !matches!(self.panel.adb, AdbInstall::Offer(_)) {
            return;
        }
        // the end of its input is a refusal
        if let Some(mut child) = self.adb.take() {
            drop(child.stdin.take());
            thread::spawn(move || child.wait());
        }
        self.adb_id += 1;
        self.panel.adb = AdbInstall::Idle;
    }

    fn on_adb_output(&mut self, now: Instant, output: AdbOutput) {
        match output {
            AdbOutput::Offer(offer) => self.panel.adb = AdbInstall::Offer(offer),
            AdbOutput::End(text) => {
                let status = self.adb.take().map(|mut child| child.wait());
                self.panel.adb = match status {
                    Some(Ok(status)) if status.success() => AdbInstall::Idle,
                    _ => AdbInstall::Failed(find_error(&text).unwrap_or_default()),
                };
                self.machine.on_activity(now);
            }
        }
    }

    fn load_journal(&mut self, days: Option<u32>) {
        if self.panel.journal.as_ref().is_none_or(|j| j.days != days) {
            self.panel.journal = Some(JournalView {
                days,
                content: JournalContent::Loading,
            });
        } // otherwise, keep displaying the previous values
        let cli = self.cli.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let _ = sender.send(Event::JournalLoaded(days, cli.journal(days)));
        });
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
    sender: Sender<(Cli, String, bool)>,
    enabled: Arc<AtomicBool>,
}

impl DeviceCommands {
    fn start(events: Sender<Event>) -> Self {
        let (sender, receiver) = mpsc::channel::<(Cli, String, bool)>();
        let enabled = Arc::new(AtomicBool::new(false));
        let commands = Self {
            sender,
            enabled: enabled.clone(),
        };
        thread::spawn(move || {
            for (cli, serial, start) in receiver {
                if !enabled.load(Ordering::Relaxed) {
                    // the supervisor is stopping all the devices
                    continue;
                }
                let result = if start {
                    cli.start(&serial)
                } else {
                    cli.stop(&serial)
                };
                // the status only describes the consequences
                if let Err(err) = result {
                    let _ = events.send(Event::Supervisor(Message::Error(err.to_string())));
                }
                let _ = events.send(Event::DeviceChange);
            }
        });
        commands
    }

    fn enable(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    fn send(&self, cli: &Cli, serial: String, start: bool) {
        // it fails if the thread panicked: the status will not be the expected one
        let _ = self.sender.send((cli.clone(), serial, start));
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

/// Report what `gnirehtet install-adb` displays, when it waits for a confirmation and at its end.
fn read_adb_output(mut reader: PipeReader, id: u32, sender: &Sender<Event>) {
    let mut output = Vec::new();
    let mut buffer = [0; 1024];
    let mut offered = false;
    while let Ok(count @ 1..) = reader.read(&mut buffer) {
        output.extend(&buffer[..count]);
        if !offered && output.ends_with(ADB_QUESTION.as_bytes()) {
            offered = true;
            let text = String::from_utf8_lossy(&output).replace('\r', "");
            let offer = text.trim_end_matches(ADB_QUESTION).to_string();
            let _ = sender.send(Event::Adb(id, AdbOutput::Offer(offer)));
        }
    }
    // the next message is on the same line as the question, because the answer is not displayed
    let text = String::from_utf8_lossy(&output).replace(ADB_QUESTION, "\n");
    let _ = sender.send(Event::Adb(id, AdbOutput::End(text)));
}
