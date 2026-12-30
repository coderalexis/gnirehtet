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

//! Replace `adb` in the tests of the command `status`: a device is connected, and everything works.
//!
//!  - `FAKE_ADB_HANG`: the commands containing one of these texts (separated by commas) never
//!    terminate;
//!  - `FAKE_ADB_RUNNING`: file written again and again by these commands;
//!  - `FAKE_ADB_TUN`: the name of the interface of the VPN (`tun0` by default).

use std::env;
use std::fs;
use std::process::exit;
use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let args = args.join(" ");
    let hanging = env::var("FAKE_ADB_HANG").unwrap_or_default();
    if hanging
        .split(',')
        .any(|text| !text.is_empty() && args.contains(text))
    {
        // do not remain forever if the test fails
        for _ in 0..1200 {
            if let Some(file) = env::var_os("FAKE_ADB_RUNNING") {
                let _ = fs::write(file, "");
            }
            thread::sleep(Duration::from_millis(50));
        }
        exit(1);
    }

    match args.strip_prefix("-s phone ").unwrap_or(&args) {
        "version" => print!("{}", include_str!("../../testdata/adb/version.txt")),
        "devices" => println!("List of devices attached\nphone\tdevice\n"),
        "get-state" => println!("device"),
        "shell dumpsys package com.genymobile.gnirehtet" => {
            println!("    versionCode=15 minSdk=21 targetSdk=35")
        }
        "reverse --list" => println!("UsbFfs localabstract:gnirehtet tcp:31416"),
        // like "ip", the interface may be selected
        command if command.starts_with("shell ip addr") => {
            let tun = env::var("FAKE_ADB_TUN").unwrap_or("tun0".to_string());
            println!("1: lo: <LOOPBACK,UP,LOWER_UP> mtu 65536\n    inet 127.0.0.1/8 scope host lo");
            match command.strip_prefix("shell ip addr show ") {
                Some(name) if name != tun => exit(1),
                _ => println!(
                    "2: {0}: <POINTOPOINT,UP,LOWER_UP> mtu 16384\n    inet 10.0.0.2/32 scope global {0}",
                    tun
                ),
            }
        }
        "shell dumpsys connectivity" => {}
        command if command.starts_with("shell getprop ") => println!("google\nPhone"),
        _ => exit(1),
    }
}
