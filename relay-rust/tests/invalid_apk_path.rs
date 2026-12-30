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

use std::ffi::OsString;
use std::process::Command;

#[cfg(windows)]
fn invalid_string() -> OsString {
    std::os::windows::ffi::OsStringExt::from_wide(&[0xd800])
}

#[cfg(unix)]
fn invalid_string() -> OsString {
    std::os::unix::ffi::OsStringExt::from_vec(vec![0xff])
}

#[test]
fn invalid_apk_path_is_an_execution_error() {
    let output = Command::new(env!("CARGO_BIN_EXE_gnirehtet"))
        .arg("install")
        .env("GNIREHTET_APK", invalid_string())
        // it must not be executed
        .env("ADB", "missing")
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(Some(3), output.status.code(), "{}", error);
    assert!(error.contains("GNIREHTET_APK"), "{}", error);
}
