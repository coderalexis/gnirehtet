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

//! The devices that the user switched off.
//!
//! They are written to a file which is read by `gnirehtet autorun --ignore-devices` whenever a device
//! is detected, so `autorun` does not have to be started again.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "ignored-devices.txt";

pub fn path(directory: &Path) -> PathBuf {
    directory.join(FILE_NAME)
}

pub fn load(directory: &Path) -> io::Result<BTreeSet<String>> {
    match fs::read(path(directory)) {
        Ok(content) => Ok(String::from_utf8_lossy(&content)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(String::from)
            .collect()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(err) => Err(err),
    }
}

pub fn save(directory: &Path, serials: &BTreeSet<String>) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let content: String = serials
        .iter()
        .map(|serial| format!("{}\n", serial))
        .collect();
    // never let gnirehtet read a truncated file
    let temporary = directory.join(format!("{}.tmp", FILE_NAME));
    fs::write(&temporary, content)?;
    fs::rename(temporary, path(directory))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn save_and_load() {
        let directory = env::temp_dir().join(format!("gnirehtet-ignored-{}", std::process::id()));
        assert!(load(&directory).unwrap().is_empty());
        for serials in [&["B", "A"][..], &[]] {
            let serials = serials.iter().map(|serial| serial.to_string()).collect();
            save(&directory, &serials).unwrap();
            assert_eq!(serials, load(&directory).unwrap());
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
