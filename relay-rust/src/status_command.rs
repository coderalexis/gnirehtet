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

//! Command `status`: execute the checks, and print the text or the JSON report.

use crate::adb;
use crate::adb_commands::query_adb;
use crate::checks::{self, Check};
use crate::ipv6;
use crate::logger;
use crate::status::{self, Device};
use crate::status_report::{AdbReport, DeviceDetails, DeviceReport, DnsServer, Report};
use crate::system_dns;
use crate::REQUIRED_APK_VERSION_CODE;
use std::net::{IpAddr, Ipv4Addr};
use std::thread;

fn print_check(check: &Check) {
    if check.ok {
        println!("[ OK ] {}", check.message);
    } else {
        println!("[FAIL] {}", check.message);
        if !check.hint.is_empty() {
            println!("       -> {}", check.hint);
        }
    }
}

pub fn cmd_status(serial: Option<&str>, dns_servers: Option<&str>, port: u16) {
    let mut timed_out = false;
    // Return `None` if adb does not answer: nothing is known, so the check must not be printed. This
    // problem is only printed once.
    let mut query = |serial: Option<&str>, args: &[&str]| match query_adb(serial, args) {
        Err(err) if err.is_timeout() => {
            if !timed_out {
                print_check(&checks::adb_timeout());
            }
            timed_out = true;
            None
        }
        result => Some(result.unwrap_or_default()),
    };

    let mut device_connected = false;
    if let Some(state) = query(serial, &["get-state"]) {
        device_connected = state.trim() == "device";
        print_check(&checks::device(device_connected));
    }

    if device_connected {
        if let Some(dumpsys) = query(
            serial,
            &["shell", "dumpsys", "package", "com.genymobile.gnirehtet"],
        ) {
            let version_code = status::parse_version_code(&dumpsys);
            print_check(&checks::client(version_code, REQUIRED_APK_VERSION_CODE));
        }

        if let Some(reverse_list) = query(serial, &["reverse", "--list"]) {
            let tunnel_port = status::parse_reverse_port(&reverse_list);
            print_check(&checks::tunnel(tunnel_port, port));
        }
    }

    print_check(&checks::relay(status::is_listening(port), port));

    if device_connected {
        if let Some(ip_addr) = query(serial, &["shell", "ip", "addr"]) {
            let vpn = status::parse_vpn(&ip_addr);
            let ipv6 = vpn.as_ref().is_some_and(|vpn| vpn.ipv6);
            print_check(&checks::vpn(vpn.is_some(), ipv6));
        }
    }

    let (servers, _) = get_dns_servers(dns_servers);
    for server in servers {
        let answers = status::dns_server_answers(server).unwrap_or(false);
        print_check(&checks::dns(server, answers));
    }

    // IPv6 is optional, so its absence is not a failure
    match ipv6::check_connectivity() {
        Ok(()) => println!("[INFO] This computer has IPv6 connectivity (see -6)"),
        Err(err) => println!(
            "[INFO] This computer has no IPv6 connectivity, so -6 cannot be used ({})",
            err
        ),
    }

    // Nothing more is printed for a single device which is available
    if let Err(err) = adb::find() {
        println!("[INFO] {}", err);
    } else if let Some(output) = query(None, &["devices"]) {
        print!(
            "{}",
            describe_devices(&status::parse_devices(&output), serial)
        );
    }
}

/// Describe the devices which are not usable, and indicate if there are several ones.
fn describe_devices(devices: &[Device], serial: Option<&str>) -> String {
    let mut text = String::new();
    for device in devices {
        if serial.is_some_and(|serial| serial != device.serial) {
            continue;
        }
        if device.state == status::DEVICE_READY {
            continue;
        }
        text.push_str(&format!(
            "[INFO] The state of the device {} is '{}'",
            device.serial, device.state
        ));
        let hint = checks::device_state_hint(&device.state);
        if !hint.is_empty() {
            text.push_str(&format!(" ({})", hint));
        }
        text.push('\n');
    }
    if serial.is_none() && devices.len() > 1 {
        text.push_str(&format!(
            "[INFO] {} devices are connected via adb: pass a serial, or use --json to check all of \
             them\n",
            devices.len()
        ));
    }
    text
}

/// Return the DNS servers to check and the identifier of their source, used by `status --json`.
fn get_dns_servers(dns_servers: Option<&str>) -> (Vec<IpAddr>, &'static str) {
    if let Some(dns_servers) = dns_servers {
        // already checked by the parser of the command line
        let servers = system_dns::parse_list(dns_servers).unwrap_or_default();
        return (servers, "option");
    }
    // the IPv6 servers are usable by the device only if they are reachable from this computer
    let detected = system_dns::servers(|_| ipv6::check_connectivity().is_ok());
    if detected.is_empty() {
        (vec![Ipv4Addr::new(8, 8, 8, 8).into()], "default")
    } else {
        (detected, "detected")
    }
}

pub fn cmd_status_json(serial: Option<&str>, dns_servers: Option<&str>, port: u16) {
    logger::use_only_stderr();
    let (adb, devices) = report_adb(serial);
    let (dns_servers, dns_source) = get_dns_servers(dns_servers);
    let report = Report {
        required_version_code: REQUIRED_APK_VERSION_CODE
            .parse()
            .expect("invalid version code"),
        adb,
        relay_port: port,
        relay_listening: status::is_listening(port),
        dns_source,
        dns_servers: dns_servers
            .into_iter()
            .map(|server| DnsServer {
                address: server,
                answers: status::dns_server_answers(server).unwrap_or(false),
            })
            .collect(),
        ipv6_connectivity: ipv6::check_connectivity().map_err(|err| err.to_string()),
        devices,
    };
    println!("{}", report.to_json());
}

/// Check adb and the devices (only one if `serial` is defined).
fn report_adb(serial: Option<&str>) -> (AdbReport, Vec<DeviceReport>) {
    let mut report = AdbReport::default();
    match adb::find() {
        Ok(adb) => {
            report.location = Some((adb.path.display().to_string(), adb.source.id()));
        }
        Err(err) => report.error = Some(checks::adb_error(&err.into())),
    }
    let mut devices = Vec::new();
    if report.location.is_some() {
        // at the same time, so that the delays are not added if adb does not answer
        let (version, list) = thread::scope(|scope| {
            let version = scope.spawn(|| query_adb(None, &["version"]));
            let list = query_adb(None, &["devices"]);
            (version.join().expect("cannot execute adb"), list)
        });
        match version {
            Ok(output) => report.version = status::parse_adb_version(&output),
            Err(err) if err.is_timeout() => report.error = Some(checks::adb_error(&err)),
            // the other command fails too if adb is not usable
            Err(_) => {}
        }
        match list {
            Ok(output) => devices = status::parse_devices(&output),
            Err(err) => report.error = Some(checks::adb_error(&err)),
        }
    }
    if let Some(serial) = serial {
        devices.retain(|device| device.serial == serial);
        if devices.is_empty() {
            devices.push(Device {
                serial: serial.to_string(),
                state: "not_found".to_string(),
            });
        }
    }
    let devices = thread::scope(|scope| {
        let threads: Vec<_> = devices
            .into_iter()
            .map(|device| scope.spawn(|| report_device(device)))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("cannot check the device"))
            .collect()
    });
    (report, devices)
}

fn report_device(device: Device) -> DeviceReport {
    const COMMANDS: [&[&str]; 5] = [
        &["shell", "dumpsys", "package", "com.genymobile.gnirehtet"],
        &["reverse", "--list"],
        &["shell", "ip", "addr"],
        &["shell", "dumpsys", "connectivity"],
        &[
            "shell",
            "getprop ro.product.manufacturer; getprop ro.product.model",
        ],
    ];
    let details = (device.state == status::DEVICE_READY).then(|| {
        let serial = Some(device.serial.as_str());
        // at the same time, so that the delays are not added if the device does not answer
        let results = thread::scope(|scope| {
            COMMANDS
                .map(|args| scope.spawn(move || query_adb(serial, args)))
                .map(|thread| thread.join().expect("cannot execute adb"))
        });
        let timed_out = results
            .iter()
            .any(|result| matches!(result, Err(err) if err.is_timeout()));
        let [package, reverse, ip_addr, connectivity, properties] = results.map(Result::ok);
        DeviceDetails::parse(
            package.as_deref(),
            reverse.as_deref(),
            ip_addr.as_deref(),
            connectivity.as_deref(),
            properties.as_deref(),
            timed_out,
        )
    });
    DeviceReport {
        serial: device.serial,
        state: device.state,
        details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_description() {
        let devices = status::parse_devices(status::testdata!("adb/devices-mixed.txt"));
        let all = describe_devices(&devices, None);
        let expected =
            "[INFO] The state of the device R58M00000AB is 'unauthorized' (accept the USB \
                        debugging request on the device)\n";
        assert!(all.starts_with(expected));
        assert!(!all.contains("emulator-5554"));
        assert!(all.contains("4 devices are connected"));
        assert_eq!(expected, describe_devices(&devices, Some("R58M00000AB")));

        // the output must not change if everything is fine
        assert_eq!("", describe_devices(&devices, Some("emulator-5554")));
        assert_eq!("", describe_devices(&devices[1..2], None));
        assert_eq!("", describe_devices(&[], None));
    }
}
