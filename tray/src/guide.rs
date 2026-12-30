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

//! The steps of the first installation, from what `gnirehtet status` reports.
//!
//! A step is never validated by the user: it is done if its condition is met, so the guide advances (or
//! goes back) by itself.

use crate::status::{Device, Problem, Status};
use std::collections::BTreeSet;

/// In the order in which they must be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Adb,
    Device,
    Authorize,
    Install,
    Vpn,
    Connect,
}

pub const STEPS: [Step; 6] = [
    Step::Adb,
    Step::Device,
    Step::Authorize,
    Step::Install,
    Step::Vpn,
    Step::Connect,
];

/// Where the user is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// The status is not known yet.
    Checking,
    /// What must be done now. All the previous steps are done.
    At {
        step: Step,
        /// More details, depending on the step.
        detail: Option<Detail>,
    },
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail {
    AdbError(Problem),
    /// The user switched off all the devices which are connected.
    AllDevicesOff,
    /// The state of the device according to adb, if it does not only have to be authorized.
    DeviceState(String),
}

/// `connected` indicates whether the whole chain works.
pub fn progress(status: Option<&Status>, ignored: &BTreeSet<String>, connected: bool) -> Progress {
    let at = |step, detail| Progress::At { step, detail };
    if connected {
        return Progress::Done;
    }
    let Some(status) = status else {
        return Progress::Checking;
    };
    if !status.adb_found {
        return at(Step::Adb, None);
    }
    if let Some(err) = &status.adb_error {
        return at(Step::Adb, Some(Detail::AdbError(err.clone())));
    }
    // several devices may be connected: guide the user with the most advanced one
    let best = status
        .devices
        .iter()
        .filter(|device| !ignored.contains(&device.serial))
        .map(|device| (step_of(device), device))
        // the first one, if several are at the same step
        .rev()
        .max_by_key(|(step, _)| *step);
    let Some((step, device)) = best else {
        let detail = (!status.devices.is_empty()).then_some(Detail::AllDevicesOff);
        return at(Step::Device, detail);
    };
    let detail = (step == Step::Authorize && device.state != "unauthorized")
        .then(|| Detail::DeviceState(device.state.clone()));
    at(step, detail)
}

fn step_of(device: &Device) -> Step {
    if !device.is_usable() {
        Step::Authorize
    } else if device.installed != Some(true) || device.compatible != Some(true) {
        Step::Install
    } else if device.vpn_active != Some(true) {
        Step::Vpn
    } else {
        Step::Connect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(serial: &str, state: &str, installed: bool, vpn_active: bool) -> Device {
        let known = |value| (state == "device").then_some(value);
        Device {
            serial: serial.to_string(),
            name: None,
            state: state.to_string(),
            ok: false,
            installed: known(installed),
            compatible: known(installed),
            tunnel: None,
            vpn_active: known(vpn_active),
            problems: Vec::new(),
        }
    }

    fn status(devices: Vec<Device>) -> Status {
        Status {
            adb_found: true,
            adb_error: None,
            relay_port: 31416,
            relay_listening: false,
            ipv6: None,
            ipv6_error: None,
            devices,
            problems: Vec::new(),
        }
    }

    fn check(status: &Status) -> Progress {
        progress(Some(status), &BTreeSet::new(), false)
    }

    fn at(step: Step) -> Progress {
        Progress::At { step, detail: None }
    }

    #[test]
    fn from_nothing_to_connected() {
        assert_eq!(Progress::Checking, progress(None, &BTreeSet::new(), false));
        let mut report = status(Vec::new());
        report.adb_found = false;
        assert_eq!(at(Step::Adb), check(&report));
        report.adb_found = true;
        let error = Problem {
            message: "error".to_string(),
            ..Problem::default()
        };
        report.adb_error = Some(error.clone());
        assert_eq!(
            Progress::At {
                step: Step::Adb,
                detail: Some(Detail::AdbError(error))
            },
            check(&report)
        );
        report.adb_error = None;
        assert_eq!(at(Step::Device), check(&report));
        for (state, installed, vpn, step) in [
            ("unauthorized", false, false, Step::Authorize),
            ("device", false, false, Step::Install),
            ("device", true, false, Step::Vpn),
            ("device", true, true, Step::Connect),
        ] {
            let report = status(vec![device("A", state, installed, vpn)]);
            assert_eq!(at(step), check(&report));
        }
        let connected = progress(Some(&report), &BTreeSet::new(), true);
        assert_eq!(Progress::Done, connected);
    }

    /// Another version of the application must be replaced.
    #[test]
    fn other_version() {
        let mut phone = device("A", "device", true, false);
        phone.compatible = Some(false);
        assert_eq!(at(Step::Install), check(&status(vec![phone.clone()])));
        // it did not answer
        (phone.installed, phone.compatible) = (None, None);
        assert_eq!(at(Step::Install), check(&status(vec![phone])));
    }

    #[test]
    fn follow_the_most_advanced_device() {
        let mut report = status(vec![
            device("A", "offline", false, false),
            device("B", "device", true, false),
        ]);
        assert_eq!(at(Step::Vpn), check(&report));
        // unless the user switched it off
        let ignored = |serials: &[&str]| serials.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            Progress::At {
                step: Step::Authorize,
                detail: Some(Detail::DeviceState("offline".to_string()))
            },
            progress(Some(&report), &ignored(&["B"]), false)
        );
        let all_off = Progress::At {
            step: Step::Device,
            detail: Some(Detail::AllDevicesOff),
        };
        assert_eq!(
            all_off,
            progress(Some(&report), &ignored(&["A", "B"]), false)
        );
        report.devices.clear();
        assert_eq!(
            at(Step::Device),
            progress(Some(&report), &ignored(&["A"]), false)
        );
    }
}
