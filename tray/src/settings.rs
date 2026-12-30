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

//! The settings, in a text file containing lines like `connect=true` (documented in `DEVELOP.md`).

use crate::texts::Language;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Use another directory for the settings, mainly for the tests.
const ENVIRONMENT_VARIABLE: &str = "GNIREHTET_TRAY_DIR";
const FILE_NAME: &str = "settings.txt";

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

/// The language chosen by the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LanguageChoice {
    /// The one of the system.
    #[default]
    System,
    English,
    Spanish,
}

impl LanguageChoice {
    pub fn resolve(self, system: Language) -> Language {
        match self {
            LanguageChoice::System => system,
            LanguageChoice::English => Language::English,
            LanguageChoice::Spanish => Language::Spanish,
        }
    }

    fn name(self) -> &'static str {
        match self {
            LanguageChoice::System => "auto",
            LanguageChoice::English => "en",
            LanguageChoice::Spanish => "es",
        }
    }

    fn parse(name: &str) -> Self {
        [LanguageChoice::English, LanguageChoice::Spanish]
            .into_iter()
            .find(|choice| choice.name() == name)
            .unwrap_or_default()
    }
}

/// Write a file of the directory of the settings, which never contains a part of the content only.
pub fn write_file(directory: &Path, name: &str, content: &str) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!("{}.tmp", name));
    fs::write(&temporary, content)?;
    fs::rename(temporary, directory.join(name))
}

/// The options of a connection, as the user wrote them: only `gnirehtet` knows whether they are valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// `None` to use the ones of this computer.
    pub dns: Option<String>,
    /// `None` to use the default one.
    pub port: Option<String>,
    /// `None` to redirect everything.
    pub routes: Option<String>,
    pub ipv6: bool,
    pub journal: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            dns: None,
            port: None,
            routes: None,
            ipv6: false,
            journal: true,
        }
    }
}

impl Options {
    fn add_dns_and_port(&self, args: &mut Vec<String>) {
        for (name, value) in [("-d", &self.dns), ("-p", &self.port)] {
            if let Some(value) = value {
                args.extend([name.to_string(), value.clone()]);
            }
        }
    }

    /// The arguments of `gnirehtet status`.
    pub fn status_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        self.add_dns_and_port(&mut args);
        args
    }

    /// The arguments of `gnirehtet start`, and the ones of `gnirehtet autorun` about the devices.
    pub fn start_args(&self) -> Vec<String> {
        let mut args = self.status_args();
        if let Some(routes) = &self.routes {
            args.extend(["-r".to_string(), routes.clone()]);
        }
        if self.ipv6 {
            args.push("-6".to_string());
        }
        args
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The user left it connected.
    pub connect: bool,
    /// Connect at start if the user left it connected.
    pub reconnect: bool,
    /// It has already worked once, so the guide is not displayed automatically anymore.
    pub guide_done: bool,
    pub language: LanguageChoice,
    pub options: Options,
    // the lines written by a more recent version
    other_lines: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            connect: false,
            reconnect: true,
            guide_done: false,
            language: LanguageChoice::default(),
            options: Options::default(),
            other_lines: Vec::new(),
        }
    }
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
        write_file(directory, FILE_NAME, &self.to_text())
    }

    /// The first version only wrote `connect`: the missing values are the ones which do not change its
    /// behavior.
    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        let mut guide_done = None;
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let (key, value) = line.split_once('=').unwrap_or((line, ""));
            let (key, value) = (key.trim(), value.trim());
            let is_true = value == "true";
            let options = &mut settings.options;
            match key {
                "connect" => settings.connect = is_true,
                "reconnect" => settings.reconnect = is_true,
                "guide-done" => guide_done = Some(is_true),
                "language" => settings.language = LanguageChoice::parse(value),
                "dns" => options.dns = Some(value.to_string()),
                "port" => options.port = Some(value.to_string()),
                "routes" => options.routes = Some(value.to_string()),
                "ipv6" => options.ipv6 = is_true,
                "journal" => options.journal = is_true,
                _ => settings.other_lines.push(line.to_string()),
            }
        }
        // the first version did not have any guide, but it was working if it was left connected
        settings.guide_done = guide_done.unwrap_or(settings.connect);
        settings
    }

    fn to_text(&self) -> String {
        let options = &self.options;
        let mut text = String::new();
        for (key, value) in [
            ("connect", self.connect),
            ("reconnect", self.reconnect),
            ("guide-done", self.guide_done),
            ("ipv6", options.ipv6),
            ("journal", options.journal),
        ] {
            text.push_str(&format!("{}={}\n", key, value));
        }
        text.push_str(&format!("language={}\n", self.language.name()));
        for (key, value) in [
            ("dns", &options.dns),
            ("port", &options.port),
            ("routes", &options.routes),
        ] {
            if let Some(value) = value {
                text.push_str(&format!("{}={}\n", key, value));
            }
        }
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
        let settings = Settings::parse("# comment\r\n connect = true \r\nlater=1234\r\n");
        assert!(settings.connect);
        assert!(settings.to_text().ends_with("# comment\nlater=1234\n"));
    }

    /// Nothing changes for the users of the first version, which only wrote this line.
    #[test]
    fn migrate_first_version() {
        for connect in [true, false] {
            let settings = Settings::parse(&format!("connect={}\n", connect));
            let expected = Settings {
                connect,
                reconnect: true,
                // if it was not connected, then nothing proves that it has already worked
                guide_done: connect,
                ..Settings::default()
            };
            assert_eq!(expected, settings);
            assert!(settings.options.journal);
            assert!(settings.options.start_args().is_empty());
        }
        // from now on, the value is explicit
        assert!(!Settings::parse("connect=true\nguide-done=false").guide_done);
    }

    #[test]
    fn arguments() {
        let options = Options {
            dns: Some("1.1.1.1".to_string()),
            port: Some("31500".to_string()),
            routes: Some("10.0.0.0/8".to_string()),
            ipv6: true,
            journal: false,
        };
        assert_eq!(["-d", "1.1.1.1", "-p", "31500"], options.status_args()[..]);
        assert_eq!(
            ["-d", "1.1.1.1", "-p", "31500", "-r", "10.0.0.0/8", "-6"],
            options.start_args()[..]
        );
    }

    #[test]
    fn save_and_load() {
        let directory = env::temp_dir().join(format!("gnirehtet-settings-{}", std::process::id()));
        assert_eq!(None, Settings::load(&directory).unwrap());
        for connect in [true, false] {
            let settings = Settings {
                connect,
                reconnect: false,
                guide_done: !connect,
                language: LanguageChoice::Spanish,
                options: Options {
                    // an invalid value is refused by gnirehtet, it must not be changed here
                    dns: Some(String::new()),
                    port: connect.then(|| "31500".to_string()),
                    routes: Some("10.0.0.0/8,::/0".to_string()),
                    ipv6: true,
                    journal: false,
                },
                other_lines: vec!["later=1".to_string()],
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
