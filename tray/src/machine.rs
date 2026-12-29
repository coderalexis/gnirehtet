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

//! What to do, and what to display. It does not execute anything itself, and does not read the clock.
//!
//! `gnirehtet status` takes about 3 seconds with a phone, executes several commands on it, and opens a
//! connection to the relay server, which writes two lines to the usage journal. Therefore, it is
//! executed:
//!  - when something may have changed: a message of `gnirehtet autorun`, a USB device plugged or
//!    unplugged, the menu opened;
//!  - otherwise, less and less often (`MIN_INTERVAL` to `MAX_INTERVAL`), in case an event was missed;
//!  - never, if the user did not request to connect.

use crate::icon::Icon;
use crate::status::Status;
use std::time::{Duration, Instant};

/// Several events typically occur at the same time: wait for the last ones.
const SETTLE_DELAY: Duration = Duration::from_secs(2);
const MIN_INTERVAL: Duration = Duration::from_secs(10);
const MAX_INTERVAL: Duration = Duration::from_secs(300);
/// Opening the menu does not check a status which is more recent.
const FRESH: Duration = Duration::from_secs(10);
/// Installing the application and starting the VPN may take this time: this is not a problem yet.
const START_DELAY: Duration = Duration::from_secs(20);
/// Stopping several devices which do not answer may take some time.
const STOP_TIMEOUT: Duration = Duration::from_secs(90);
/// Delays before starting `gnirehtet` again after a failure.
const MIN_RETRY_DELAY: Duration = Duration::from_secs(5);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(120);
/// If it worked for longer, then the next failure is the first one.
const WORKING_DURATION: Duration = Duration::from_secs(60);

/// A tooltip is limited to 127 characters, including the name of the program.
const MAX_ERROR_LENGTH: usize = 90;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Starting,
    Stopping,
    NoDevice,
    Connected {
        count: usize,
        /// Why another device is not connected.
        issue: Option<String>,
    },
    Problem(String),
}

/// What to display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub state: State,
    /// The user requested to connect: the menu contains "Disconnect" instead of "Connect".
    pub connect: bool,
}

impl View {
    pub fn icon(&self) -> Icon {
        match self.state {
            State::Stopped | State::Stopping => Icon::Stopped,
            State::Starting | State::NoDevice => Icon::Waiting,
            State::Connected { .. } => Icon::Connected,
            State::Problem(_) => Icon::Problem,
        }
    }

    pub fn text(&self) -> String {
        match &self.state {
            State::Stopped => "Disconnected".to_string(),
            State::Starting => "Connecting…".to_string(),
            State::Stopping => "Disconnecting…".to_string(),
            State::NoDevice => "Waiting for a device".to_string(),
            State::Connected { count, issue } => {
                let plural = if *count > 1 { "s" } else { "" };
                let mut text = format!("Connected ({} device{})", count, plural);
                if let Some(issue) = issue {
                    text.push_str(&format!(". {}", issue));
                }
                text
            }
            State::Problem(message) => format!("Problem: {}", message),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start the supervisor.
    Start,
    /// Ask the supervisor to stop.
    Stop,
    /// Kill the supervisor.
    Kill,
    /// Execute `gnirehtet status`, then call `on_status()`.
    CheckStatus,
    /// Remember whether the user left it connected.
    Save(bool),
    Notify(String),
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Running { since: Instant },
    Stopping { deadline: Instant },
}

pub struct Machine {
    connect: bool,
    quitting: bool,
    phase: Phase,
    state: State,
    // gnirehtet stopped, but the supervisor has not terminated yet
    failed: bool,
    // the last error printed by the current execution of gnirehtet
    last_error: Option<String>,
    // the problem already notified to the user
    notified: Option<String>,
    checking: bool,
    // something changed during the current check
    check_again: bool,
    next_check: Option<Instant>,
    interval: Duration,
    last_check: Option<Instant>,
    // since when the devices are not connected, although this may be only temporary
    starting_since: Option<Instant>,
    retry_at: Option<Instant>,
    retry_delay: Duration,
}

impl Machine {
    /// Create a machine which is not connected.
    pub fn new() -> Self {
        Self {
            connect: false,
            quitting: false,
            phase: Phase::Idle,
            state: State::Stopped,
            failed: false,
            last_error: None,
            notified: None,
            checking: false,
            check_again: false,
            next_check: None,
            interval: MIN_INTERVAL,
            last_check: None,
            starting_since: None,
            retry_at: None,
            retry_delay: MIN_RETRY_DELAY,
        }
    }

    pub fn view(&self) -> View {
        View {
            state: self.state.clone(),
            connect: self.connect,
        }
    }

    /// When `on_tick()` must be called, or `None` if there is nothing to do.
    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::Idle => self.retry_at,
            // the end of a check is an event
            Phase::Running { .. } => self.next_check.filter(|_| !self.checking),
            Phase::Stopping { deadline } => Some(deadline),
        }
    }

    pub fn on_connect(&mut self, now: Instant) -> Vec<Action> {
        if self.quitting || self.connect {
            return Vec::new();
        }
        self.connect = true;
        self.notified = None;
        self.retry_delay = MIN_RETRY_DELAY;
        let mut actions = vec![Action::Save(true)];
        actions.extend(self.update(now));
        actions
    }

    pub fn on_disconnect(&mut self, now: Instant) -> Vec<Action> {
        if self.quitting || !self.connect {
            return Vec::new();
        }
        self.connect = false;
        let mut actions = vec![Action::Save(false)];
        actions.extend(self.update(now));
        actions
    }

    /// Stop everything, then exit. The choice of the user is not changed, so it will be connected again
    /// the next time.
    pub fn on_quit(&mut self, now: Instant) -> Vec<Action> {
        if self.quitting {
            return Vec::new();
        }
        self.quitting = true;
        self.update(now)
    }

    /// Something may have changed.
    pub fn on_activity(&mut self, now: Instant) {
        if self.failed {
            // the relay server which is listening, if there is one, is not ours
        } else if self.checking {
            self.check_again = true;
        } else {
            self.schedule_soon(now);
        }
    }

    /// The user looks at the status.
    pub fn on_menu_opened(&mut self, now: Instant) {
        let fresh = |last: Instant| now.duration_since(last) < FRESH;
        if !self.checking && !self.failed && !self.last_check.is_some_and(fresh) {
            self.next_check = Some(now);
        }
    }

    pub fn on_error(&mut self, message: &str) {
        self.last_error = Some(shorten(message));
    }

    pub fn on_status(&mut self, now: Instant, status: Result<Status, String>) -> Vec<Action> {
        self.checking = false;
        self.last_check = Some(now);
        if self.failed || !matches!(self.phase, Phase::Running { .. }) {
            return Vec::new();
        }
        let (state, transient) = match status {
            Ok(status) => describe(&status),
            Err(message) => (State::Problem(message), true),
        };
        let state = if transient {
            let since = *self.starting_since.get_or_insert(now);
            if now.duration_since(since) < START_DELAY {
                State::Starting
            } else {
                state
            }
        } else {
            self.starting_since = None;
            state
        };
        self.interval = if state == State::Starting || state != self.state {
            MIN_INTERVAL
        } else {
            (self.interval * 2).min(MAX_INTERVAL)
        };
        if std::mem::take(&mut self.check_again) {
            self.schedule_soon(now);
        } else {
            self.next_check = Some(now + self.interval);
        }
        self.set_state(state)
    }

    /// `gnirehtet` stopped unexpectedly. The supervisor will terminate soon.
    pub fn on_failure(&mut self) -> Vec<Action> {
        if !matches!(self.phase, Phase::Running { .. }) {
            return Vec::new();
        }
        self.failed = true;
        self.next_check = None;
        let message = self
            .last_error
            .clone()
            .unwrap_or_else(|| "gnirehtet stopped unexpectedly".to_string());
        self.set_state(State::Problem(message))
    }

    /// The supervisor terminated, or could not be started.
    pub fn on_supervisor_exit(&mut self, now: Instant) -> Vec<Action> {
        let mut actions = Vec::new();
        if let Phase::Running { since } = self.phase {
            if now.duration_since(since) >= WORKING_DURATION {
                self.retry_delay = MIN_RETRY_DELAY;
            }
            self.retry_at = Some(now + self.retry_delay);
            self.retry_delay = (self.retry_delay * 2).min(MAX_RETRY_DELAY);
            actions.extend(self.on_failure());
        }
        self.phase = Phase::Idle;
        self.failed = false;
        actions.extend(self.update(now));
        actions
    }

    pub fn on_tick(&mut self, now: Instant) -> Vec<Action> {
        match self.phase {
            Phase::Stopping { deadline } if now >= deadline => {
                // on_supervisor_exit() is called afterwards
                self.phase = Phase::Stopping {
                    deadline: now + STOP_TIMEOUT,
                };
                vec![Action::Kill]
            }
            Phase::Running { .. }
                if !self.checking && self.next_check.is_some_and(|next| now >= next) =>
            {
                self.checking = true;
                self.next_check = None;
                vec![Action::CheckStatus]
            }
            Phase::Idle => self.update(now),
            _ => Vec::new(),
        }
    }

    /// Start or stop according to what the user requested.
    fn update(&mut self, now: Instant) -> Vec<Action> {
        let connect = self.connect && !self.quitting;
        match self.phase {
            Phase::Idle if connect => {
                if self.retry_at.is_some_and(|retry_at| now < retry_at) {
                    return Vec::new();
                }
                self.phase = Phase::Running { since: now };
                if self.retry_at.take().is_none() {
                    self.state = State::Starting;
                } // otherwise, keep displaying the problem until it is fixed
                self.last_error = None;
                self.starting_since = None;
                self.schedule_soon(now);
                vec![Action::Start]
            }
            Phase::Idle => {
                self.retry_at = None;
                self.state = State::Stopped;
                if self.quitting {
                    vec![Action::Exit]
                } else {
                    Vec::new()
                }
            }
            Phase::Running { .. } if !connect => {
                self.phase = Phase::Stopping {
                    deadline: now + STOP_TIMEOUT,
                };
                self.state = State::Stopping;
                self.next_check = None;
                self.check_again = false;
                vec![Action::Stop]
            }
            _ => Vec::new(),
        }
    }

    fn schedule_soon(&mut self, now: Instant) {
        if matches!(self.phase, Phase::Running { .. }) {
            self.interval = MIN_INTERVAL;
            let soon = now + SETTLE_DELAY;
            self.next_check = Some(self.next_check.map_or(soon, |next| next.min(soon)));
        }
    }

    fn set_state(&mut self, state: State) -> Vec<Action> {
        let mut actions = Vec::new();
        match &state {
            State::Problem(message) if self.notified.as_ref() != Some(message) => {
                self.notified = Some(message.clone());
                actions.push(Action::Notify(message.clone()));
            }
            State::Connected { .. } => self.notified = None,
            _ => {}
        }
        self.state = state;
        actions
    }
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

/// Make an error of `gnirehtet` fit in a tooltip.
fn shorten(message: &str) -> String {
    let mut message = message;
    for prefix in ["Execution error: ", "IO error: "] {
        message = message.strip_prefix(prefix).unwrap_or(message);
    }
    if message.chars().count() <= MAX_ERROR_LENGTH {
        return message.to_string();
    }
    let start: String = message.chars().take(MAX_ERROR_LENGTH - 1).collect();
    format!("{}…", start.trim_end())
}

/// Return the state corresponding to a report, and whether it may be only temporary because
/// `gnirehtet` has just been started or because a device has just been plugged.
fn describe(status: &Status) -> (State, bool) {
    let problem = |message: &str, transient| (State::Problem(message.to_string()), transient);
    if !status.adb_found {
        return problem("adb is not found, execute 'gnirehtet install-adb'", false);
    }
    if status.adb_error.is_some() {
        return problem("adb does not work, execute 'gnirehtet status'", true);
    }
    if !status.relay_listening {
        return problem("the relay server does not answer", true);
    }
    if status.devices.is_empty() {
        return (State::NoDevice, false);
    }
    let count = status.devices.iter().filter(|device| device.ok).count();
    let issue = status.devices.iter().find_map(|device| {
        let mut issue = device.issue()?;
        if status.devices.len() > 1 {
            issue.message = format!("{}: {}", device.serial, issue.message);
        }
        Some(issue)
    });
    match issue {
        Some(issue) if count == 0 => (State::Problem(issue.message), issue.transient),
        issue => {
            let issue = issue.map(|issue| issue.message);
            (State::Connected { count, issue }, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::tests::{device, status};
    use crate::status::Device;

    const fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn unauthorized() -> Device {
        Device {
            ok: false,
            state: "unauthorized".to_string(),
            installed: None,
            compatible: None,
            tunnel: None,
            vpn_active: None,
            ..device("phone")
        }
    }

    fn without_vpn() -> Device {
        Device {
            ok: false,
            vpn_active: Some(false),
            ..device("phone")
        }
    }

    fn connected() -> State {
        State::Connected {
            count: 1,
            issue: None,
        }
    }

    /// Start, and execute the first check.
    fn started(now: Instant) -> Machine {
        let mut machine = Machine::new();
        let actions = machine.on_connect(now);
        assert_eq!(vec![Action::Save(true), Action::Start], actions);
        assert_eq!(State::Starting, machine.view().state);
        machine
    }

    /// Wait for the next check, and return how long it took.
    fn check(machine: &mut Machine, now: &mut Instant, result: Result<Status, String>) -> Duration {
        let deadline = machine.deadline().unwrap();
        let delay = deadline.saturating_duration_since(*now);
        *now += delay;
        assert_eq!(vec![Action::CheckStatus], machine.on_tick(*now));
        // nothing else must be started during a check
        assert_eq!(None, machine.deadline());
        assert!(machine.on_tick(*now + seconds(3600)).is_empty());
        machine.on_status(*now, result);
        delay
    }

    #[test]
    fn connect_and_disconnect() {
        let mut now = Instant::now();
        let mut machine = started(now);
        assert!(machine.on_connect(now).is_empty());
        check(&mut machine, &mut now, Ok(status(vec![device("phone")])));
        assert_eq!(connected(), machine.view().state);
        assert_eq!(Icon::Connected, machine.view().icon());
        assert_eq!("Connected (1 device)", machine.view().text());

        assert_eq!(
            vec![Action::Save(false), Action::Stop],
            machine.on_disconnect(now)
        );
        assert_eq!(State::Stopping, machine.view().state);
        assert!(machine.on_disconnect(now).is_empty());
        assert!(machine.on_supervisor_exit(now).is_empty());
        assert_eq!(State::Stopped, machine.view().state);
        // nothing wakes up the program anymore
        machine.on_activity(now);
        machine.on_menu_opened(now);
        assert_eq!(None, machine.deadline());
    }

    #[test]
    fn check_less_and_less_often() {
        let mut now = Instant::now();
        let mut machine = started(now);
        let mut delays = Vec::new();
        for _ in 0..9 {
            let result = Ok(status(vec![device("phone")]));
            delays.push(check(&mut machine, &mut now, result).as_secs());
        }
        assert_eq!(vec![2, 10, 20, 40, 80, 160, 300, 300, 300], delays);

        // an event is considered quickly
        machine.on_activity(now);
        machine.on_activity(now + seconds(1));
        let result = Ok(status(vec![]));
        assert_eq!(seconds(2), check(&mut machine, &mut now, result));
        assert_eq!(State::NoDevice, machine.view().state);
        assert_eq!(Icon::Waiting, machine.view().icon());
        let result = Ok(status(vec![]));
        assert_eq!(seconds(10), check(&mut machine, &mut now, result));
    }

    #[test]
    fn event_during_a_check() {
        let mut now = Instant::now();
        let mut machine = started(now);
        now += seconds(2);
        assert_eq!(vec![Action::CheckStatus], machine.on_tick(now));
        machine.on_activity(now);
        machine.on_status(now, Ok(status(vec![])));
        let result = Ok(status(vec![device("phone")]));
        assert_eq!(seconds(2), check(&mut machine, &mut now, result));
        assert_eq!(connected(), machine.view().state);
    }

    #[test]
    fn open_menu() {
        let mut now = Instant::now();
        let mut machine = started(now);
        for _ in 0..5 {
            let result = Ok(status(vec![device("phone")]));
            check(&mut machine, &mut now, result);
        }
        // the status has just been checked
        machine.on_menu_opened(now + seconds(1));
        assert_eq!(Some(now + seconds(160)), machine.deadline());
        now += seconds(60);
        machine.on_menu_opened(now);
        assert_eq!(Some(now), machine.deadline());
    }

    #[test]
    fn wait_before_reporting_a_problem() {
        let mut now = Instant::now();
        let mut machine = started(now);
        for _ in 0..2 {
            let result = Ok(status(vec![without_vpn()]));
            check(&mut machine, &mut now, result);
            assert_eq!(State::Starting, machine.view().state);
        }
        check(&mut machine, &mut now, Ok(status(vec![without_vpn()])));
        assert!(machine.view().text().contains("VPN"));
        assert_eq!(Icon::Problem, machine.view().icon());

        // connected, then the VPN is stopped: this may be temporary again
        check(&mut machine, &mut now, Ok(status(vec![device("phone")])));
        check(&mut machine, &mut now, Ok(status(vec![without_vpn()])));
        assert_eq!(State::Starting, machine.view().state);
    }

    #[test]
    fn notify_problems_once() {
        let mut now = Instant::now();
        let mut machine = started(now);
        let notifications = |machine: &mut Machine, status| {
            machine.on_activity(now);
            now += seconds(2);
            machine.on_tick(now);
            machine.on_status(now, Ok(status)).len()
        };
        let mut notifications = notifications;
        let unauthorized = || status(vec![unauthorized()]);
        assert_eq!(1, notifications(&mut machine, unauthorized()));
        assert!(machine.view().text().contains("USB debugging"));
        assert_eq!(0, notifications(&mut machine, unauthorized()));
        assert_eq!(0, notifications(&mut machine, status(vec![])));
        assert_eq!(0, notifications(&mut machine, unauthorized()));
        assert_eq!(0, notifications(&mut machine, status(vec![device("a")])));
        assert_eq!(1, notifications(&mut machine, unauthorized()));
    }

    #[test]
    fn describe_reports() {
        let mut report = status(vec![device("a"), unauthorized(), device("b")]);
        let view = View {
            state: describe(&report).0,
            connect: true,
        };
        assert_eq!(
            "Connected (2 devices). phone: accept the USB debugging request on the device",
            view.text()
        );
        report.relay_listening = false;
        assert!(matches!(describe(&report), (State::Problem(message), true)
            if message.contains("relay")));
        report.adb_error = Some("error".to_string());
        assert!(matches!(describe(&report), (State::Problem(message), true)
            if message.contains("adb")));
        report.adb_found = false;
        assert!(matches!(describe(&report), (State::Problem(message), false)
            if message.contains("install-adb")));
    }

    #[test]
    fn retry_after_a_failure() {
        let mut now = Instant::now();
        let mut machine = started(now);
        let mut delays = Vec::new();
        for i in 0..7 {
            machine.on_error("Execution error: IO error: cannot listen on port 31416");
            let actions = machine.on_supervisor_exit(now);
            // only notified once
            assert_eq!(usize::from(i == 0), actions.len());
            assert_eq!(
                "Problem: cannot listen on port 31416",
                machine.view().text()
            );
            let retry = machine.deadline().unwrap();
            delays.push(retry.duration_since(now).as_secs());
            assert!(machine.on_tick(now).is_empty());
            now = retry;
            assert_eq!(vec![Action::Start], machine.on_tick(now));
            // the problem is still displayed
            assert_eq!(Icon::Problem, machine.view().icon());
        }
        assert_eq!(vec![5, 10, 20, 40, 80, 120, 120], delays);

        check(&mut machine, &mut now, Ok(status(vec![device("phone")])));
        assert_eq!(connected(), machine.view().state);
        now += seconds(60);
        let actions = machine.on_supervisor_exit(now);
        assert_eq!(1, actions.len());
        assert!(machine.view().text().contains("unexpectedly"));
        assert_eq!(Some(now + seconds(5)), machine.deadline());

        // the user gives up
        assert_eq!(vec![Action::Save(false)], machine.on_disconnect(now));
        assert_eq!(State::Stopped, machine.view().state);
        assert_eq!(None, machine.deadline());
    }

    /// `gnirehtet status` also reports the clients of the relay server which prevents ours to start.
    #[test]
    fn ignore_the_status_after_a_failure() {
        let mut now = Instant::now();
        let mut machine = started(now);
        now += seconds(2);
        assert_eq!(vec![Action::CheckStatus], machine.on_tick(now));
        machine.on_error("cannot listen");
        assert_eq!(1, machine.on_failure().len());
        let result = Ok(status(vec![device("phone")]));
        assert!(machine.on_status(now, result).is_empty());
        machine.on_activity(now);
        machine.on_menu_opened(now + seconds(20));
        assert_eq!(None, machine.deadline());
        assert_eq!("Problem: cannot listen", machine.view().text());
        // already notified
        assert!(machine.on_supervisor_exit(now).is_empty());
        assert_eq!(Some(now + seconds(5)), machine.deadline());
    }

    #[test]
    fn shorten_errors() {
        assert_eq!("é", shorten("IO error: é"));
        let long = format!("Execution error: {}", "é".repeat(200));
        assert_eq!(MAX_ERROR_LENGTH, shorten(&long).chars().count());
        assert!(shorten(&long).ends_with("é…"));
    }

    #[test]
    fn quit() {
        let now = Instant::now();
        let mut machine = Machine::new();
        assert_eq!(vec![Action::Exit], machine.on_quit(now));

        let mut machine = started(now);
        // the choice of the user is not modified
        assert_eq!(vec![Action::Stop], machine.on_quit(now));
        assert!(machine.on_quit(now).is_empty());
        assert!(machine.on_disconnect(now).is_empty());
        assert_eq!(vec![Action::Exit], machine.on_supervisor_exit(now));
    }

    #[test]
    fn change_during_the_stop() {
        let now = Instant::now();
        let mut machine = started(now);
        machine.on_disconnect(now);
        // it will be started once everything is stopped
        assert_eq!(vec![Action::Save(true)], machine.on_connect(now));
        assert_eq!(vec![Action::Start], machine.on_supervisor_exit(now));
        assert_eq!(State::Starting, machine.view().state);
        machine.on_disconnect(now);
        assert!(machine.on_quit(now).is_empty());
        assert_eq!(vec![Action::Exit], machine.on_supervisor_exit(now));
    }

    #[test]
    fn kill_if_it_does_not_stop() {
        let now = Instant::now();
        let mut machine = started(now);
        machine.on_disconnect(now);
        let deadline = machine.deadline().unwrap();
        assert!(machine.on_tick(deadline - seconds(1)).is_empty());
        assert_eq!(vec![Action::Kill], machine.on_tick(deadline));
        assert!(machine.on_tick(deadline).is_empty());
    }

    #[test]
    fn late_status() {
        let now = Instant::now();
        let mut machine = started(now);
        machine.on_tick(now + seconds(2));
        machine.on_disconnect(now + seconds(2));
        let result = Ok(status(vec![device("phone")]));
        assert!(machine.on_status(now + seconds(3), result).is_empty());
        assert_eq!(State::Stopping, machine.view().state);
    }
}
