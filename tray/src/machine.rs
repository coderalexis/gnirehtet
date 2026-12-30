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
//!    unplugged, the menu or the window opened;
//!  - otherwise, less and less often (`MIN_INTERVAL` to `MAX_INTERVAL`), in case an event was missed;
//!  - never, if the user did not request to connect, unless the window is open (it displays the
//!    devices).
//!
//! The user may switch off a device. Then, `gnirehtet autorun` ignores it, so it is not connected
//! until the user switches it on again, even if it is unplugged or if this program is started again.
//! This is independent of the global state: nothing is connected if the user disconnects everything,
//! and only the other devices are connected afterwards.

use crate::guide::{self, Progress};
use crate::icon::Icon;
use crate::reason::Reason;
use crate::status::{Device, Problem, Status};
use crate::texts::{self, fill, t};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

/// Several events typically occur at the same time: wait for the last ones.
const SETTLE_DELAY: Duration = Duration::from_secs(2);
const MIN_INTERVAL: Duration = Duration::from_secs(10);
const MAX_INTERVAL: Duration = Duration::from_secs(300);
/// While the guide is waiting for the user: something like the authorization of the computer is not
/// always an event for the system.
const GUIDE_INTERVAL: Duration = Duration::from_secs(4);
/// Opening the menu does not check a status which is more recent.
const FRESH: Duration = Duration::from_secs(10);
/// Installing the application and starting the VPN may take this time: this is not a problem yet.
const START_DELAY: Duration = Duration::from_secs(20);
/// After a device is switched off, its VPN is stopped again if it is still active: `gnirehtet` may
/// have been starting it at the same time. Later, it has been started by something else.
const SWITCH_OFF_DELAY: Duration = Duration::from_secs(60);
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
    /// There are devices, but the user switched all of them off.
    AllDevicesOff,
    Connected {
        count: usize,
        /// Why another device is not connected.
        issue: Option<Reason>,
    },
    Problem(Reason),
}

/// What to display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub state: State,
    /// The user requested to connect: the menu contains "Disconnect" instead of "Connect".
    pub connect: bool,
    // only displayed by the window
    /// `None` if they are not known yet.
    pub devices: Option<Vec<DeviceView>>,
    /// `adb` does not work, so there may be devices even if none is known.
    pub devices_unknown: bool,
    pub problems: Vec<ProblemView>,
    /// Where the user is in the guide.
    pub guide: Progress,
    /// The last error of the current connection, in English.
    pub last_error: Option<String>,
    /// Whether this computer has IPv6 connectivity (or why it has not), if it is known.
    pub ipv6: Option<Result<(), String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceView {
    pub serial: String,
    pub label: String,
    /// The user wants this device to be connected.
    pub on: bool,
    pub link: Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Connected,
    Connecting,
    NotConnected,
    Off,
    /// It is not controlled by this program.
    OffButActive,
    /// It will be connected if the user requests to connect.
    Ready,
    /// Same as `Ready`, but there is a problem.
    NotReady,
    /// The user did not request to connect, but something else did.
    AlreadyActive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemView {
    /// The label of the device, if it is about a device.
    pub device: Option<String>,
    pub problem: Problem,
}

impl View {
    pub fn icon(&self) -> Icon {
        match self.state {
            State::Stopped | State::Stopping => Icon::Stopped,
            State::Starting | State::NoDevice | State::AllDevicesOff => Icon::Waiting,
            State::Connected { .. } => Icon::Connected,
            State::Problem(_) => Icon::Problem,
        }
    }

    pub fn text(&self) -> String {
        match &self.state {
            State::Stopped => t().stopped.to_string(),
            State::Starting => t().starting.to_string(),
            State::Stopping => t().stopping.to_string(),
            State::NoDevice => t().no_device.to_string(),
            State::AllDevicesOff => t().all_devices_off.to_string(),
            State::Connected { count, issue } => {
                let issue = issue.as_ref().map(Reason::text);
                texts::connected(*count, issue.as_deref())
            }
            State::Problem(reason) => fill(t().problem, &[&reason.text()]),
        }
    }

    /// It is not a problem yet if something does not work.
    pub fn is_connecting(&self) -> bool {
        let devices = self.devices.iter().flatten();
        self.state == State::Starting
            || self.state == State::Stopping
            || devices.into_iter().any(|d| d.link == Link::Connecting)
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
    /// Remember the devices that the user switched off (before starting or stopping them).
    SaveIgnored(BTreeSet<String>),
    StartDevice(String),
    StopDevice(String),
    Notify(Reason),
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
    start_error: Option<String>,
    // the problem already notified to the user
    notified: Option<Reason>,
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
    window_open: bool,
    guide_open: bool,
    // the devices that the user switched off
    ignored: BTreeSet<String>,
    // until when the VPN of these devices must be stopped if it is active
    switching_off: HashMap<String, Instant>,
    // the last report
    status: Option<Status>,
    // since when these devices are not connected, although this may be only temporary
    not_connected_since: HashMap<String, Instant>,
}

impl Machine {
    /// Create a machine which is not connected.
    pub fn new(ignored: BTreeSet<String>) -> Self {
        Self {
            window_open: false,
            guide_open: false,
            ignored,
            switching_off: HashMap::new(),
            status: None,
            not_connected_since: HashMap::new(),
            connect: false,
            quitting: false,
            phase: Phase::Idle,
            state: State::Stopped,
            failed: false,
            last_error: None,
            start_error: None,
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
            devices: self.status.as_ref().map(|status| {
                let devices = status.devices.iter();
                devices
                    .map(|device| DeviceView {
                        serial: device.serial.clone(),
                        label: status.label(device),
                        on: !self.ignored.contains(&device.serial),
                        link: self.link(device),
                    })
                    .collect()
            }),
            devices_unknown: self
                .status
                .as_ref()
                .is_some_and(|status| !status.adb_found || status.adb_error.is_some()),
            problems: self.problems(),
            guide: self.guide(),
            last_error: self.last_error.clone(),
            ipv6: self.status.as_ref().and_then(|status| {
                let error = || status.ipv6_error.clone().unwrap_or_default();
                status.ipv6.map(|ok| if ok { Ok(()) } else { Err(error()) })
            }),
        }
    }

    fn guide(&self) -> Progress {
        let connected = matches!(self.state, State::Connected { .. });
        guide::progress(self.status.as_ref(), &self.ignored, connected)
    }

    fn is_working(&self) -> bool {
        !self.failed && matches!(self.phase, Phase::Running { .. })
    }

    /// Indicate whether the status is useful.
    fn can_check(&self) -> bool {
        self.is_working()
            || (self.window_open
                && !self.connect
                && !self.quitting
                && matches!(self.phase, Phase::Idle))
    }

    fn link(&self, device: &Device) -> Link {
        let active = device.vpn_active == Some(true);
        if self.ignored.contains(&device.serial) {
            return if active {
                Link::OffButActive
            } else {
                Link::Off
            };
        }
        if self.is_working() {
            if device.ok {
                Link::Connected
            } else if self.is_connecting(&device.serial) {
                Link::Connecting
            } else {
                Link::NotConnected
            }
        } else if !device.is_usable() {
            Link::NotReady
        } else if active {
            Link::AlreadyActive
        } else {
            Link::Ready
        }
    }

    /// Indicate whether the device was probably being connected at the last check.
    fn is_connecting(&self, serial: &str) -> bool {
        match (self.not_connected_since.get(serial), self.last_check) {
            (Some(since), Some(now)) => now.saturating_duration_since(*since) < START_DELAY,
            _ => false,
        }
    }

    /// Select the problems which are neither expected in the current state, nor about a device which
    /// is switched off.
    fn problems(&self) -> Vec<ProblemView> {
        let Some(status) = &self.status else {
            return Vec::new();
        };
        let working = self.is_working();
        let mut problems = Vec::new();
        for problem in &status.problems {
            // the relay server is started by "Connect"
            if problem.id != "relay" || (working && self.state != State::Starting) {
                problems.push((None, problem));
            }
        }
        for device in &status.devices {
            let relevant = match self.link(device) {
                Link::NotConnected => true,
                // "Connect" cannot fix it
                Link::NotReady => true,
                _ => false,
            };
            if relevant {
                let problems_of_device = device.problems.iter();
                problems.extend(problems_of_device.map(|p| (Some(status.label(device)), p)));
            }
        }
        problems
            .into_iter()
            .map(|(device, problem)| ProblemView {
                device,
                problem: problem.clone(),
            })
            .collect()
    }

    /// When `on_tick()` must be called, or `None` if there is nothing to do.
    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            // it never waits for both of them
            Phase::Idle => self.retry_at.or(self.next_check.filter(|_| !self.checking)),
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

    /// Connect again, with other options.
    pub fn on_reconnect(&mut self, now: Instant) -> Vec<Action> {
        if !matches!(self.phase, Phase::Running { .. }) {
            // the next connection will use them
            return Vec::new();
        }
        // it will be started again by on_supervisor_exit()
        self.stop(now)
    }

    /// `gnirehtet` could not even be started. `on_supervisor_exit()` must be called next.
    pub fn on_start_error(&mut self, error: String) {
        self.start_error = Some(error);
    }

    /// Start again the clients which are not connected, typically because the user refused something on
    /// the device.
    pub fn on_retry(&mut self, now: Instant) -> Vec<Action> {
        if !self.is_working() {
            return Vec::new();
        }
        self.last_error = None;
        let devices = self.status.iter().flat_map(|status| &status.devices);
        let serials: Vec<_> = devices
            .filter(|device| {
                device.is_usable() && !device.ok && !self.ignored.contains(&device.serial)
            })
            .map(|device| device.serial.clone())
            .collect();
        for serial in &serials {
            self.not_connected_since.insert(serial.clone(), now);
        }
        self.starting_since = Some(now);
        self.last_check = Some(now);
        self.state = State::Starting;
        self.schedule_soon(now);
        serials.into_iter().map(Action::StartDevice).collect()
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

    /// The user switched a device on or off.
    pub fn on_switch(&mut self, now: Instant, serial: &str, on: bool) -> Vec<Action> {
        let changed = if on {
            self.ignored.remove(serial)
        } else {
            self.ignored.insert(serial.to_string())
        };
        if !changed {
            return Vec::new();
        }
        let mut actions = vec![Action::SaveIgnored(self.ignored.clone())];
        self.switching_off.remove(serial);
        self.not_connected_since.remove(serial);
        if self.is_working() {
            let serial = serial.to_string();
            if on {
                self.not_connected_since.insert(serial.clone(), now);
                self.last_check = Some(now);
                actions.push(Action::StartDevice(serial));
            } else {
                // do not display the previous state until the next check
                self.forget_vpn(Some(&serial));
                self.switching_off
                    .insert(serial.clone(), now + SWITCH_OFF_DELAY);
                actions.push(Action::StopDevice(serial));
            }
            self.schedule_soon(now);
        }
        actions
    }

    /// The VPN of a device (or of all of them) has just been stopped.
    fn forget_vpn(&mut self, serial: Option<&str>) {
        for device in self
            .status
            .iter_mut()
            .flat_map(|status| &mut status.devices)
        {
            if serial.is_none_or(|serial| serial == device.serial) {
                device.ok = false;
                device.vpn_active = None;
            }
        }
    }

    /// Something may have changed.
    pub fn on_activity(&mut self, now: Instant) {
        // after a failure, the relay server which is listening, if there is one, is not ours
        self.schedule_soon(now);
    }

    pub fn on_window_opened(&mut self, now: Instant) {
        self.window_open = true;
        self.on_menu_opened(now);
    }

    /// The guide is displayed, or not anymore.
    pub fn on_guide(&mut self, now: Instant, open: bool) {
        self.guide_open = open;
        if open {
            self.on_menu_opened(now);
        }
    }

    pub fn on_window_closed(&mut self) {
        self.window_open = false;
        self.guide_open = false;
        if !self.can_check() {
            self.next_check = None;
        }
    }

    /// The user looks at the status.
    pub fn on_menu_opened(&mut self, now: Instant) {
        let fresh = |last: Instant| now.duration_since(last) < FRESH;
        if !self.checking && self.can_check() && !self.last_check.is_some_and(fresh) {
            self.next_check = Some(now);
        }
    }

    pub fn on_error(&mut self, message: &str) {
        self.last_error = Some(shorten(message));
    }

    pub fn on_status(&mut self, now: Instant, status: Result<Status, String>) -> Vec<Action> {
        self.checking = false;
        self.last_check = Some(now);
        if !self.can_check() {
            return Vec::new();
        }
        if !self.is_working() {
            // only the content of the window is updated
            let status = status.ok();
            let changed = status != self.status;
            self.status = status;
            self.schedule_next(now, changed);
            return Vec::new();
        }
        let mut actions = Vec::new();
        let (state, transient) = match status {
            Ok(status) => {
                let description = describe(&status, &self.ignored);
                self.update_devices(now, &status);
                actions.extend(self.stop_again(now, &status));
                self.status = Some(status);
                description
            }
            Err(err) => (State::Problem(Reason::StatusError(err)), true),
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
        // a device may be connecting although another one is connected
        let connecting = |device: &DeviceView| device.link == Link::Connecting;
        let connecting = self.view().devices.iter().flatten().any(connecting);
        let changed = connecting || state == State::Starting || state != self.state;
        actions.extend(self.set_state(state));
        self.schedule_next(now, changed);
        actions
    }

    fn schedule_next(&mut self, now: Instant, changed: bool) {
        self.interval = if changed {
            MIN_INTERVAL
        } else {
            (self.interval * 2).min(MAX_INTERVAL)
        };
        if std::mem::take(&mut self.check_again) {
            self.schedule_soon(now);
        } else {
            let guiding = self.guide_open && self.guide() != Progress::Done;
            let interval = if guiding {
                GUIDE_INTERVAL
            } else {
                self.interval
            };
            self.next_check = Some(now + interval);
        }
    }

    /// Determine which devices are probably being connected.
    fn update_devices(&mut self, now: Instant, status: &Status) {
        // the value is kept after the delay, otherwise it would start again
        let previous = std::mem::take(&mut self.not_connected_since);
        for device in &status.devices {
            let transient = device.issue().is_some_and(|issue| issue.transient);
            if transient && !self.ignored.contains(&device.serial) {
                let since = previous.get(&device.serial).copied().unwrap_or(now);
                self.not_connected_since
                    .insert(device.serial.clone(), since);
            }
        }
    }

    /// Stop the devices which have been switched off while `gnirehtet` was starting them.
    fn stop_again(&mut self, now: Instant, status: &Status) -> Vec<Action> {
        self.switching_off.retain(|_, deadline| now < *deadline);
        status
            .devices
            .iter()
            .filter(|device| {
                device.vpn_active == Some(true) && self.switching_off.contains_key(&device.serial)
            })
            .map(|device| Action::StopDevice(device.serial.clone()))
            .collect()
    }

    /// `gnirehtet` stopped unexpectedly. The supervisor will terminate soon.
    pub fn on_failure(&mut self) -> Vec<Action> {
        if !matches!(self.phase, Phase::Running { .. }) {
            return Vec::new();
        }
        self.failed = true;
        self.next_check = None;
        let error = self.start_error.take().map(Reason::StartError);
        let error = error.or_else(|| self.last_error.clone().map(Reason::Cli));
        self.set_state(State::Problem(error.unwrap_or(Reason::UnexpectedStop)))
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
        self.next_check = None;
        self.switching_off.clear();
        self.forget_vpn(None);
        self.schedule_soon(now);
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
            _ if self.can_check()
                && !self.checking
                && self.next_check.is_some_and(|next| now >= next) =>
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
                self.not_connected_since.clear();
                self.next_check = None;
                self.schedule_soon(now);
                vec![Action::Start]
            }
            Phase::Idle => {
                if self.retry_at.take().is_some() {
                    // nothing was checked while waiting
                    self.schedule_soon(now);
                }
                self.state = State::Stopped;
                if self.quitting {
                    vec![Action::Exit]
                } else {
                    Vec::new()
                }
            }
            Phase::Running { .. } if !connect => self.stop(now),
            _ => Vec::new(),
        }
    }

    fn stop(&mut self, now: Instant) -> Vec<Action> {
        self.phase = Phase::Stopping {
            deadline: now + STOP_TIMEOUT,
        };
        self.state = State::Stopping;
        self.next_check = None;
        self.check_again = false;
        self.switching_off.clear();
        vec![Action::Stop]
    }

    fn schedule_soon(&mut self, now: Instant) {
        if !self.can_check() {
            return;
        }
        if self.checking {
            self.check_again = true;
        } else {
            self.interval = MIN_INTERVAL;
            let soon = now + SETTLE_DELAY;
            self.next_check = Some(self.next_check.map_or(soon, |next| next.min(soon)));
        }
    }

    fn set_state(&mut self, state: State) -> Vec<Action> {
        let mut actions = Vec::new();
        match &state {
            State::Problem(reason) if self.notified.as_ref() != Some(reason) => {
                self.notified = Some(reason.clone());
                actions.push(Action::Notify(reason.clone()));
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
        Self::new(BTreeSet::new())
    }
}

/// Remove the prefixes of an error of `gnirehtet`, which are useless for the user.
pub fn without_prefix(message: &str) -> &str {
    let mut message = message;
    for prefix in ["Execution error: ", "IO error: "] {
        message = message.strip_prefix(prefix).unwrap_or(message);
    }
    message
}

/// Make an error of `gnirehtet` fit in a tooltip.
fn shorten(message: &str) -> String {
    let message = without_prefix(message);
    if message.chars().count() <= MAX_ERROR_LENGTH {
        return message.to_string();
    }
    let start: String = message.chars().take(MAX_ERROR_LENGTH - 1).collect();
    format!("{}…", start.trim_end())
}

/// Return the state corresponding to a report, and whether it may be only temporary because
/// `gnirehtet` has just been started or because a device has just been plugged.
fn describe(status: &Status, ignored: &BTreeSet<String>) -> (State, bool) {
    let problem = |reason, transient| (State::Problem(reason), transient);
    if !status.adb_found {
        return problem(Reason::AdbNotFound, false);
    }
    if status.adb_error.is_some() {
        return problem(Reason::AdbError, true);
    }
    if !status.relay_listening {
        return problem(Reason::RelayNotListening, true);
    }
    if status.devices.is_empty() {
        return (State::NoDevice, false);
    }
    let devices: Vec<_> = status
        .devices
        .iter()
        .filter(|device| !ignored.contains(&device.serial))
        .collect();
    if devices.is_empty() {
        return (State::AllDevicesOff, false);
    }
    let count = devices.iter().filter(|device| device.ok).count();
    let issue = devices.iter().find_map(|device| {
        let mut issue = device.issue()?;
        if devices.len() > 1 {
            let label = status.label(device);
            issue.reason = Reason::OnDevice(label, Box::new(issue.reason));
        }
        Some(issue)
    });
    match issue {
        Some(issue) if count == 0 => (State::Problem(issue.reason), issue.transient),
        issue => {
            let issue = issue.map(|issue| issue.reason);
            (State::Connected { count, issue }, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::tests::{device, status};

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
        let mut machine = Machine::default();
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
            state: describe(&report, &BTreeSet::new()).0,
            connect: true,
            ..Machine::default().view()
        };
        assert_eq!(
            "Connected (2 devices). phone: accept the USB debugging request on the device",
            view.text()
        );
        report.relay_listening = false;
        assert!(matches!(
            describe(&report, &BTreeSet::new()),
            (State::Problem(Reason::RelayNotListening), true)
        ));
        report.adb_error = Some(Problem::default());
        assert!(matches!(
            describe(&report, &BTreeSet::new()),
            (State::Problem(Reason::AdbError), true)
        ));
        report.adb_found = false;
        assert!(matches!(
            describe(&report, &BTreeSet::new()),
            (State::Problem(Reason::AdbNotFound), false)
        ));
    }

    #[test]
    fn unknown_devices() {
        let now = Instant::now();
        let mut machine = started(now);
        assert!(!machine.view().devices_unknown);
        let mut report = status(vec![]);
        machine.on_status(now, Ok(report.clone()));
        assert!(!machine.view().devices_unknown);
        report.adb_error = Some(Problem::default());
        machine.on_status(now, Ok(report.clone()));
        assert!(machine.view().devices_unknown);
        report.adb_error = None;
        report.adb_found = false;
        machine.on_status(now, Ok(report));
        assert!(machine.view().devices_unknown);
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
    fn start_error() {
        let now = Instant::now();
        let mut machine = started(now);
        for expected in [1, 0] {
            // notified once, even if it fails again
            machine.on_start_error("denied".to_string());
            assert_eq!(expected, machine.on_supervisor_exit(now).len());
            let text = "Problem: could not start gnirehtet: denied";
            assert_eq!(text, machine.view().text());
            assert_eq!(vec![Action::Start], machine.on_tick(now + seconds(60)));
        }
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
        let mut machine = Machine::default();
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

    fn named(serial: &str, vpn_active: bool) -> Device {
        let problem = |id: &str| Problem {
            id: id.to_string(),
            message: format!("{} problem", id),
            hint: Some("solution".to_string()),
            ..Problem::default()
        };
        Device {
            name: Some(format!("Phone {}", serial)),
            ok: vpn_active,
            vpn_active: Some(vpn_active),
            problems: if vpn_active {
                Vec::new()
            } else {
                vec![problem("vpn")]
            },
            ..device(serial)
        }
    }

    fn links(machine: &Machine) -> Vec<Link> {
        let devices = machine.view().devices.unwrap();
        devices.iter().map(|device| device.link).collect()
    }

    fn ignored(serials: &[&str]) -> BTreeSet<String> {
        serials.iter().map(|serial| serial.to_string()).collect()
    }

    #[test]
    fn switch_a_device_off_and_on() {
        let mut now = Instant::now();
        let mut machine = started(now);
        let both = || Ok(status(vec![named("A", true), named("B", true)]));
        check(&mut machine, &mut now, both());
        assert_eq!([Link::Connected, Link::Connected], links(&machine)[..]);

        let expected = vec![
            // the device must be ignored before being stopped
            Action::SaveIgnored(ignored(&["B"])),
            Action::StopDevice("B".to_string()),
        ];
        assert_eq!(expected, machine.on_switch(now, "B", false));
        assert!(machine.on_switch(now, "B", false).is_empty());
        assert_eq!([Link::Connected, Link::Off], links(&machine)[..]);

        // gnirehtet was starting it at the same time
        now += seconds(2);
        assert_eq!(vec![Action::CheckStatus], machine.on_tick(now));
        assert_eq!(
            vec![Action::StopDevice("B".to_string())],
            machine.on_status(now, both())
        );
        assert_eq!([Link::Connected, Link::OffButActive], links(&machine)[..]);
        let only_a = || Ok(status(vec![named("A", true), named("B", false)]));
        check(&mut machine, &mut now, only_a());
        // it is not a problem
        assert_eq!("Connected (1 device)", machine.view().text());
        assert!(machine.view().problems.is_empty());

        // started by something else much later
        now += seconds(60);
        machine.on_activity(now);
        now += seconds(2);
        machine.on_tick(now);
        assert!(machine.on_status(now, both()).is_empty());

        let expected = vec![
            Action::SaveIgnored(ignored(&[])),
            Action::StartDevice("B".to_string()),
        ];
        check(&mut machine, &mut now, only_a());
        assert_eq!(expected, machine.on_switch(now, "B", true));
        assert_eq!([Link::Connected, Link::Connecting], links(&machine)[..]);
        check(&mut machine, &mut now, only_a());
        assert_eq!([Link::Connected, Link::Connecting], links(&machine)[..]);
        assert!(machine.view().problems.is_empty());
        for _ in 0..2 {
            // checked often enough to report the problem
            assert_eq!(seconds(10), check(&mut machine, &mut now, only_a()));
        }
        assert_eq!([Link::Connected, Link::NotConnected], links(&machine)[..]);
        let problems = machine.view().problems;
        assert_eq!(1, problems.len());
        assert_eq!(Some("Phone B"), problems[0].device.as_deref());
        assert_eq!(Some("solution"), problems[0].problem.hint.as_deref());
    }

    #[test]
    fn all_devices_off() {
        let mut now = Instant::now();
        // the choice is remembered
        let mut machine = Machine::new(ignored(&["A"]));
        machine.on_connect(now);
        check(&mut machine, &mut now, Ok(status(vec![named("A", false)])));
        assert_eq!(State::AllDevicesOff, machine.view().state);
        assert_eq!(Icon::Waiting, machine.view().icon());
        assert_eq!([Link::Off], links(&machine)[..]);
        // the other ones are connected
        let result = Ok(status(vec![named("A", false), named("B", true)]));
        check(&mut machine, &mut now, result);
        assert_eq!(connected(), machine.view().state);
    }

    #[test]
    fn switch_while_disconnected() {
        let now = Instant::now();
        let mut machine = Machine::default();
        // only remembered
        assert_eq!(
            vec![Action::SaveIgnored(ignored(&["A"]))],
            machine.on_switch(now, "A", false)
        );
        assert_eq!(
            vec![Action::SaveIgnored(ignored(&[]))],
            machine.on_switch(now, "A", true)
        );
        assert_eq!(None, machine.deadline());
        assert_eq!(State::Stopped, machine.view().state);
    }

    #[test]
    fn window_while_disconnected() {
        let mut now = Instant::now();
        let mut machine = Machine::default();
        machine.on_window_opened(now);
        assert_eq!(None, machine.view().devices);
        let mut report = status(vec![named("A", false), unauthorized()]);
        report.relay_listening = false;
        report.problems = vec![
            Problem {
                id: "relay".to_string(),
                message: "expected".to_string(),
                ..Problem::default()
            },
            Problem {
                id: "dns".to_string(),
                message: "unexpected".to_string(),
                ..Problem::default()
            },
        ];
        report.devices[1].problems = vec![Problem {
            id: "device_state".to_string(),
            message: "unauthorized".to_string(),
            ..Problem::default()
        }];
        assert_eq!(
            seconds(0),
            check(&mut machine, &mut now, Ok(report.clone()))
        );
        // the global state is not affected
        assert_eq!(State::Stopped, machine.view().state);
        assert_eq!([Link::Ready, Link::NotReady], links(&machine)[..]);
        // only what "Connect" does not fix
        let messages = |machine: &Machine| -> Vec<_> {
            let problems = machine.view().problems.into_iter();
            problems.map(|view| view.problem.message).collect()
        };
        assert_eq!(["unexpected", "unauthorized"], messages(&machine)[..]);

        // a device is plugged
        machine.on_activity(now);
        assert_eq!(
            seconds(2),
            check(&mut machine, &mut now, Ok(report.clone()))
        );
        // the status is still checked, but less and less often
        assert!(machine.deadline().unwrap() > now + seconds(10));

        // connected during a check
        machine.on_activity(now);
        now += seconds(2);
        assert_eq!(vec![Action::CheckStatus], machine.on_tick(now));
        machine.on_connect(now);
        machine.on_status(now, Ok(report));
        assert_eq!(State::Starting, machine.view().state);
        let result = Ok(status(vec![named("A", true)]));
        assert_eq!(seconds(2), check(&mut machine, &mut now, result));
        assert_eq!([Link::Connected], links(&machine)[..]);

        machine.on_disconnect(now);
        machine.on_supervisor_exit(now);
        // without waiting for the next check
        assert_eq!([Link::Ready], links(&machine)[..]);
        assert_eq!(Some(now + seconds(2)), machine.deadline());
        machine.on_window_closed();
        assert_eq!(None, machine.deadline());
        machine.on_activity(now);
        assert_eq!(None, machine.deadline());
    }

    /// The guide must advance soon after the user did something on the phone.
    #[test]
    fn guide_checks_often() {
        let mut now = Instant::now();
        let mut machine = Machine::default();
        machine.on_window_opened(now);
        machine.on_guide(now, true);
        assert_eq!(Progress::Checking, machine.view().guide);
        let empty = || Ok(status(Vec::new()));
        check(&mut machine, &mut now, empty());
        for _ in 0..5 {
            assert_eq!(GUIDE_INTERVAL, check(&mut machine, &mut now, empty()));
        }
        // as usual once it is closed
        machine.on_guide(now, false);
        check(&mut machine, &mut now, empty());
        assert!(check(&mut machine, &mut now, empty()) > GUIDE_INTERVAL);

        // or once it is finished
        machine.on_guide(now, true);
        machine.on_connect(now);
        let phone = || Ok(status(vec![device("phone")]));
        check(&mut machine, &mut now, phone());
        assert_eq!(Progress::Done, machine.view().guide);
        for expected in [10, 20, 40] {
            let delay = check(&mut machine, &mut now, phone());
            assert_eq!(seconds(expected), delay);
        }
    }

    /// The user refused the VPN, then wants to be asked again.
    #[test]
    fn ask_again() {
        let mut now = Instant::now();
        let mut machine = started(now);
        machine.on_error("refused");
        let refused = || Ok(status(vec![without_vpn(), device("other"), unauthorized()]));
        for _ in 0..3 {
            check(&mut machine, &mut now, refused());
        }
        assert!(!machine.view().is_connecting());
        // only the device which is usable but not connected
        let expected = vec![Action::StartDevice("phone".to_string())];
        assert_eq!(expected, machine.on_retry(now));
        assert!(machine.view().is_connecting());
        assert_eq!(None, machine.view().last_error);
        check(&mut machine, &mut now, refused());
        assert!(machine.view().is_connecting());

        // there is nothing to start again
        assert!(Machine::default().on_retry(now).is_empty());
    }

    #[test]
    fn reconnect() {
        let now = Instant::now();
        let mut machine = started(now);
        assert_eq!(vec![Action::Stop], machine.on_reconnect(now));
        assert_eq!(State::Stopping, machine.view().state);
        // already requested
        assert!(machine.on_reconnect(now).is_empty());
        assert_eq!(vec![Action::Start], machine.on_supervisor_exit(now));
        assert_eq!(State::Starting, machine.view().state);

        // the user changes his mind in the meantime
        machine.on_reconnect(now);
        assert_eq!(vec![Action::Save(false)], machine.on_disconnect(now));
        assert!(machine.on_supervisor_exit(now).is_empty());
        assert!(machine.on_reconnect(now).is_empty());
    }

    #[test]
    fn window_while_waiting_for_a_retry() {
        let now = Instant::now();
        let mut machine = started(now);
        machine.on_window_opened(now);
        machine.on_error("cannot listen");
        machine.on_supervisor_exit(now);
        machine.on_activity(now);
        // the devices are connected to another relay server
        assert_eq!(Some(now + seconds(5)), machine.deadline());
        assert_eq!(vec![Action::Start], machine.on_tick(now + seconds(5)));
    }

    #[test]
    fn disconnect_while_waiting_for_a_retry() {
        let now = Instant::now();
        let mut machine = started(now);
        machine.on_window_opened(now);
        machine.on_supervisor_exit(now);
        assert_eq!(vec![Action::Save(false)], machine.on_disconnect(now));
        assert_eq!(State::Stopped, machine.view().state);
        // the window still displays the devices
        assert_eq!(Some(now + SETTLE_DELAY), machine.deadline());
    }
}
