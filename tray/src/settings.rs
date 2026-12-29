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

//! The settings, in a text file containing lines like `connect=true`.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Use another directory for the settings, mainly for the tests.
const ENVIRONMENT_VARIABLE: &str = "GNIREHTET_TRAY_DIR";
const FILE_NAME: &str = "settings.txt";
const CONNECT: &str = "connect";

/// Return the directory containing the files of this program, or `None` if it is unknown.
pub fn directory() -> Option<PathBuf> {
    directory_from(env::consts::OS, |name| env::var_os(name))
}

fn directory_from<F: Fn(&str) -> Option<OsString>>(os: &str, get_var: F) -> Option<PathBuf> {
    let base = |name| {
        get_var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(directory) = base(ENVIRONMENT_VARIABLE) {
        return Some(directory);
    }
    match os {
        "windows" => Some(base("LOCALAPPDATA")?.join("gnirehtet").join("tray")),
        "macos" => Some(
            base("HOME")?
                .join("Library")
                .join("Application Support")
                .join("gnirehtet-tray"),
        ),
        _ => {
            let config = base("XDG_CONFIG_HOME").or_else(|| Some(base("HOME")?.join(".config")))?;
            Some(config.join("gnirehtet-tray"))
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The user left it connected.
    pub connect: bool,
    // the lines written by a more recent version
    other_lines: Vec<String>,
}

impl Settings {
    /// Return `None` if the settings have never been saved.
    pub fn load(directory: &Path) -> io::Result<Option<Self>> {
        match fs::read(directory.join(FILE_NAME)) {
            Ok(content) => Ok(Some(Self::parse(&String::from_utf8_lossy(&content)))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        fs::create_dir_all(directory)?;
        // never leave a truncated file
        let temporary = directory.join(format!("{}.tmp", FILE_NAME));
        fs::write(&temporary, self.to_text())?;
        fs::rename(temporary, directory.join(FILE_NAME))
    }

    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            match line.split_once('=') {
                Some((key, value)) if key.trim() == CONNECT => {
                    settings.connect = value.trim() == "true"
                }
                _ => settings.other_lines.push(line.to_string()),
            }
        }
        settings
    }

    fn to_text(&self) -> String {
        let mut text = format!("{}={}\n", CONNECT, self.connect);
        for line in &self.other_lines {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_text() {
        assert!(!Settings::parse("").connect);
        assert!(!Settings::parse("connect=false").connect);
        assert!(!Settings::parse("connect=maybe\nother").connect);
        let settings = Settings::parse("# comment\r\n connect = true \r\nport=1234\r\n");
        assert!(settings.connect);
        assert_eq!("connect=true\n# comment\nport=1234\n", settings.to_text());
    }

    #[test]
    fn save_and_load() {
        let directory = env::temp_dir().join(format!("gnirehtet-settings-{}", std::process::id()));
        assert_eq!(None, Settings::load(&directory).unwrap());
        for connect in [true, false] {
            let settings = Settings {
                connect,
                ..Settings::default()
            };
            settings.save(&directory).unwrap();
            assert_eq!(Some(settings), Settings::load(&directory).unwrap());
        }
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn choose_directory() {
        let get = |name: &str| (name != ENVIRONMENT_VARIABLE).then(|| OsString::from("base"));
        let expected = Path::new("base").join("gnirehtet").join("tray");
        assert_eq!(Some(expected), directory_from("windows", get));
        assert!(directory_from("linux", get).is_some());
        assert_eq!(None, directory_from("windows", |_| None));
        assert_eq!(None, directory_from("linux", |_| Some(OsString::new())));
        let only_variable =
            |name: &str| (name == ENVIRONMENT_VARIABLE).then(|| OsString::from("here"));
        assert_eq!(
            Some("here".into()),
            directory_from("windows", only_variable)
        );
    }
}
