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

//! The devices that `autorun` and `autostart` must not start.
//!
//! They are listed in a file, one serial per line, which is read again whenever a device is detected:
//! so it may be changed at any time by the user or by another program.

use std::fs;
use std::io;
use std::path::Path;

/// Indicate whether a device is listed in the file. If the file does not exist, then no device is.
pub fn contains(path: &Path, serial: &str) -> io::Result<bool> {
    match fs::read(path) {
        Ok(content) => Ok(String::from_utf8_lossy(&content)
            .lines()
            .any(|line| line.trim() == serial)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::process;

    #[test]
    fn read_file() {
        let path = env::temp_dir().join(format!("gnirehtet-ignored-{}", process::id()));
        assert!(!contains(&path, "A").unwrap());
        // changed while the program is running
        fs::write(&path, "# comment\r\nA1\r\n emulator-5554 \n\n").unwrap();
        assert!(contains(&path, "A1").unwrap());
        assert!(contains(&path, "emulator-5554").unwrap());
        assert!(!contains(&path, "A").unwrap());
        assert!(!contains(&path, "A12").unwrap());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(contains(&path, "A").is_err());
        fs::remove_dir(&path).unwrap();
    }
}
