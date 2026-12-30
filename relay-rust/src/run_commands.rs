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

//! Commands which wait for the devices: `run`, `autorun` and `autostart`.

use crate::adb_commands::adb_output;
use crate::adb_monitor::AdbMonitor;
use crate::client_commands::{
    check_vpn, cmd_start, cmd_stop, cmd_tunnel, is_ipv6_requested, StartOptions,
};
use crate::execution_error::CommandExecutionError;
use crate::ignored_devices;
use crate::journal_command::{
    is_journal_requested, record_error, start_journal, stop_journal_on_ctrlc,
};
use crate::output;
use crate::relay_command::{check_port_available, cmd_relay, start_live_stats};
use crate::starting_devices::StartingDevices;
use crate::status::{self, Device};
use crate::TAG;
use relaylib::journal::{self, ErrorCategory, StopReason};
use std::path::Path;
use std::process::exit;
use std::thread;
use std::time::{Duration, Instant};

pub fn cmd_run(serial: Option<&str>, options: &StartOptions) -> Result<(), CommandExecutionError> {
    check_port_available(options.port)?;

    // another device may be connected later: always use the same one until the end
    let serial = match serial {
        Some(serial) => Some(serial.to_string()),
        None => get_default_serial()?,
    };
    let serial = serial.as_deref();

    if is_journal_requested(options.journal) {
        start_journal(journal::Command::Run, Some(is_ipv6_requested(options)));
    }

    start_live_stats(options.live_stats)?;

    // start in parallel so that the relay server is ready when the client connects
    async_start(serial, options);
    async_keep_tunnel(serial, options.port);

    let ctrlc_serial = serial.map(String::from);
    ctrlc::set_handler(move || {
        // Ctrl+C also terminates the program which reads the output, if any
        output::ignore_closed();
        info!(target: TAG, "Interrupted");
        // stopping the client may take some time, or fail
        journal::stop(StopReason::Interrupted);

        let serial = ctrlc_serial.as_ref().map(String::as_ref);
        if let Err(err) = cmd_stop(serial) {
            error!(target: TAG, "Cannot stop client: {}", err);
        }

        exit(0);
    })
    .expect("Error setting Ctrl-C handler");

    cmd_relay(options.port)
}

pub fn cmd_autorun(options: &StartOptions) -> Result<(), CommandExecutionError> {
    check_port_available(options.port)?;

    if is_journal_requested(options.journal) {
        start_journal(journal::Command::Autorun, Some(is_ipv6_requested(options)));
        stop_journal_on_ctrlc();
    }
    start_live_stats(options.live_stats)?;

    {
        let options = options.clone();
        thread::spawn(move || {
            if let Err(err) = cmd_autostart(&options) {
                error!(target: TAG, "Cannot auto start clients: {}", err);
            }
        });
    }

    cmd_relay(options.port)
}

pub fn cmd_autostart(options: &StartOptions) -> Result<(), CommandExecutionError> {
    let options = options.clone();
    let starting_devices = StartingDevices::default();
    let mut adb_monitor = AdbMonitor::new(Box::new(move |serial: &str| {
        if is_ignored(&options, serial) {
            info!(target: TAG, "Ignoring device {}", serial);
            return;
        }
        let serial = serial.to_string();
        let options = options.clone();
        let starting_devices = starting_devices.clone();
        thread::spawn(move || {
            let start = || {
                wait_until_booted(&serial)
                    .and_then(|_| {
                        // this may have been changed while the device was starting
                        if is_ignored(&options, &serial) {
                            return Ok(());
                        }
                        cmd_start(Some(&serial), &options)
                    })
                    .inspect_err(|err| {
                        error!(target: TAG, "Cannot start client on device {}: {}", serial, err);
                        record_error(err, ErrorCategory::StartClient);
                    })
                    .is_ok()
            };
            if starting_devices.run(&serial, start) && !is_ignored(&options, &serial) {
                check_vpn(Some(&serial));
            }
        });
    }));
    adb_monitor.monitor();
    Ok(())
}

/// Indicate whether the user does not want to start the client on this device automatically.
fn is_ignored(options: &StartOptions, serial: &str) -> bool {
    let Some(ref path) = options.ignore_devices else {
        return false;
    };
    ignored_devices::contains(Path::new(path), serial).unwrap_or_else(|err| {
        error!(target: TAG, "Cannot read the ignored devices from {}: {}", path, err);
        false
    })
}

/// Wait until the application can be started: a device is available via adb several seconds before
/// the end of its boot.
///
/// In addition, if it is protected (by a PIN code for example), then no application can be started
/// before the user unlocks it for the first time.
fn wait_until_booted(serial: &str) -> Result<(), CommandExecutionError> {
    const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
    const BOOT_INTERVAL: Duration = Duration::from_secs(1);
    const LOCKED_INTERVAL: Duration = Duration::from_secs(3);

    let deadline = Instant::now() + BOOT_TIMEOUT;
    let mut waiting = false;
    // if the device is disconnected, then this is an error: it will be detected again
    while adb_output(Some(serial), vec!["shell", "getprop", "sys.boot_completed"])?.trim() != "1" {
        if !waiting {
            info!(target: TAG, "Device {} is starting, waiting...", serial);
            waiting = true;
        }
        if Instant::now() > deadline {
            warn!(target: TAG, "Device {} is still starting, trying anyway", serial);
            return Ok(());
        }
        thread::sleep(BOOT_INTERVAL);
    }

    let mut waiting = false;
    // this command does not exist before Android 7, neither does this kind of protection
    while adb_output(
        Some(serial),
        vec!["shell", "am", "get-started-user-state", "0"],
    )
    .is_ok_and(|state| status::is_user_locked(&state))
    {
        if !waiting {
            info!(
                target: TAG,
                "Device {} has been restarted: unlock it to start the client", serial
            );
            waiting = true;
        }
        thread::sleep(LOCKED_INTERVAL);
    }
    Ok(())
}

/// Return the serial of the device used by adb by default, or `None` if there is no device yet.
///
/// If there are several ones, this is an error.
fn get_default_serial() -> Result<Option<String>, CommandExecutionError> {
    if let Ok(output) = adb_output(None, vec!["get-serialno"]) {
        let serial = output.trim();
        if !serial.is_empty() && serial != "unknown" {
            return Ok(Some(serial.to_string()));
        }
    }
    let output = adb_output(None, vec!["devices"]).unwrap_or_default();
    check_single_device(&status::parse_devices(&output))?;
    Ok(None)
}

fn check_single_device(devices: &[Device]) -> Result<(), CommandExecutionError> {
    if devices.len() > 1 {
        let serials: Vec<_> = devices
            .iter()
            .map(|device| device.serial.as_str())
            .collect();
        return Err(CommandExecutionError::Other(format!(
            "several devices are connected via adb, pass the serial of one of them: {}",
            serials.join(", ")
        )));
    }
    Ok(())
}

/// Set up the "adb reverse" tunnel again whenever the device is detected.
///
/// The tunnel is lost when the device is unplugged. The client keeps trying to connect to the
/// relay server, so restoring the tunnel is sufficient to get the connection back.
///
/// If `serial` is `None`, then the device is selected by adb, which fails if there are several ones:
/// the tunnel of another device must never be changed.
fn async_keep_tunnel(serial: Option<&str>, port: u16) {
    let expected_serial = serial.map(String::from);
    thread::spawn(move || {
        let mut adb_monitor = AdbMonitor::new(Box::new(move |serial: &str| {
            if expected_serial
                .as_ref()
                .is_some_and(|expected| expected != serial)
            {
                // not the device we are reverse tethering
                return;
            }
            debug!(target: TAG, "Device {} detected, setting up the tunnel", serial);
            if let Err(err) = cmd_tunnel(expected_serial.as_deref(), port) {
                warn!(target: TAG, "Cannot set up the tunnel: {}", err);
                record_error(&err, ErrorCategory::Tunnel);
            }
        }));
        adb_monitor.monitor();
    });
}

fn async_start(serial: Option<&str>, options: &StartOptions) {
    let start_serial = serial.map(String::from);
    let options = options.clone();
    thread::spawn(move || match cmd_start(start_serial.as_deref(), &options) {
        Ok(()) => check_vpn(start_serial.as_deref()),
        Err(err) => {
            error!(target: TAG, "Cannot start client: {}", err);
            record_error(&err, ErrorCategory::StartClient);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_device() {
        let devices = status::parse_devices(status::testdata!("adb/devices.txt"));
        let err = check_single_device(&devices).unwrap_err().to_string();
        assert!(err.ends_with("one of them: R58M00000AB, emulator-5554"));
        assert!(check_single_device(&devices[..1]).is_ok());
        assert!(check_single_device(&[]).is_ok());
    }
}
