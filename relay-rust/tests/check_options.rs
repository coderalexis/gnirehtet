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

//! Tests of `autorun --check-options`, used by the programs which let the user write the options.

use std::process::{Command, Output, Stdio};

fn check(options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gnirehtet"))
        .args(["autorun", "--check-options"])
        .args(options)
        // nothing must be executed
        .env("ADB", "missing")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn valid_options() {
    for options in [
        &[][..],
        &["-d", "1.1.1.1,2606:4700::1111", "-p", "31500", "-6"],
        &["-r", "192.168.0.0/16,2001:db8::/32", "--journal"],
    ] {
        let output = check(options);
        assert_eq!(Some(0), output.status.code(), "{:?}", options);
        // it exits immediately, without any log
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }
}

#[test]
fn invalid_options() {
    for (options, value) in [
        (["-d", "1.1.1"], "1.1.1"),
        (["-d", ""], ""),
        (["-p", "65536"], "65536"),
        (["-r", "10.0.0.0/33"], "10.0.0.0/33"),
    ] {
        let output = check(&options);
        assert_eq!(Some(2), output.status.code(), "{:?}", options);
        let error = String::from_utf8(output.stderr).unwrap();
        let line = error.lines().next().unwrap();
        assert!(
            line.contains(" ERROR Main: ") && line.contains(value),
            "{}",
            line
        );
    }
}
