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

//! Search the `adb` executable.

use log::*;
use std::env;
use std::ffi::OsString;
use std::fmt;
use std::path::{self, Path, PathBuf};
use std::sync::OnceLock;

const TAG: &str = "Adb";
pub const PLATFORM_TOOLS: &str = "platform-tools";
pub const PLATFORM_TOOLS_PAGE: &str = "https://developer.android.com/tools/releases/platform-tools";

/// What indicated the location of adb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    AdbVariable,
    ProgramDirectory,
    Path,
    AndroidHome,
    AndroidSdkRoot,
    DefaultSdk,
}

impl Source {
    /// Identifier used by `status --json`: it must not change.
    pub fn id(self) -> &'static str {
        match self {
            Source::AdbVariable => "adb_variable",
            Source::ProgramDirectory => "program_directory",
            Source::Path => "path",
            Source::AndroidHome => "android_home",
            Source::AndroidSdkRoot => "android_sdk_root",
            Source::DefaultSdk => "default_sdk",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adb {
    pub path: PathBuf,
    pub source: Source,
}

/// Describe where adb has been searched, and how to get it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdbNotFound {
    /// `ADB` is defined, but it is not an executable: the other locations are not searched, because
    /// using another adb than the requested one would be confusing.
    InvalidVariable(String),
    NotFound(Vec<String>),
}

impl fmt::Display for AdbNotFound {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            AdbNotFound::InvalidVariable(value) => write!(
                f,
                "adb not found: the environment variable ADB is set to \"{}\", which is not an \
                 executable file. Fix it, or unset it to search adb in the usual locations.",
                value
            ),
            AdbNotFound::NotFound(locations) => {
                write!(f, "adb not found. It has been searched in:")?;
                for location in locations {
                    write!(f, "\n  - {}", location)?;
                }
                write!(
                    f,
                    "\nTo download it, execute 'gnirehtet install-adb', or see {}",
                    PLATFORM_TOOLS_PAGE
                )
            }
        }
    }
}

/// The locations where adb is searched, in this order.
#[derive(Default)]
struct SearchLocations {
    adb_variable: Option<OsString>,
    program_directory: Option<PathBuf>,
    path: Vec<PathBuf>,
    android_home: Option<PathBuf>,
    android_sdk_root: Option<PathBuf>,
    default_sdks: Vec<PathBuf>,
}

impl SearchLocations {
    fn from_environment() -> Self {
        // an empty variable is considered as not defined
        let variable = |name| env::var_os(name).filter(|value| !value.is_empty());
        let mut default_sdks = Vec::new();
        if cfg!(windows) {
            if let Some(local_app_data) = variable("LOCALAPPDATA") {
                default_sdks.push(PathBuf::from(local_app_data).join("Android").join("Sdk"));
            }
        } else if let Some(home) = variable("HOME").map(PathBuf::from) {
            default_sdks.push(if cfg!(target_os = "macos") {
                home.join("Library").join("Android").join("sdk")
            } else {
                home.join("Android").join("Sdk")
            });
        }
        Self {
            adb_variable: variable("ADB"),
            program_directory: program_directory(),
            path: variable("PATH")
                .map(|path| env::split_paths(&path).collect())
                .unwrap_or_default(),
            android_home: variable("ANDROID_HOME").map(PathBuf::from),
            android_sdk_root: variable("ANDROID_SDK_ROOT").map(PathBuf::from),
            default_sdks,
        }
    }

    /// The returned path is always absolute: a relative one would be ambiguous, because depending on
    /// the platform, a simple name is searched in `PATH` when it is executed.
    fn find(&self) -> Result<Adb, AdbNotFound> {
        if let Some(ref value) = self.adb_variable {
            return match self.find_adb_variable(Path::new(value)) {
                Some(path) => Ok(Adb {
                    path,
                    source: Source::AdbVariable,
                }),
                None => Err(AdbNotFound::InvalidVariable(
                    value.to_string_lossy().into_owned(),
                )),
            };
        }

        let mut candidates = Vec::new();
        if let Some(ref directory) = self.program_directory {
            candidates.push((directory.clone(), Source::ProgramDirectory));
            // where "install-adb" installs it
            candidates.push((directory.join(PLATFORM_TOOLS), Source::ProgramDirectory));
        }
        for directory in self.search_path() {
            candidates.push((directory.clone(), Source::Path));
        }
        for (sdk, source) in self.sdks() {
            candidates.push((sdk.join(PLATFORM_TOOLS), source));
        }
        candidates
            .into_iter()
            .find_map(|(directory, source)| {
                executable(&directory.join("adb")).map(|path| Adb { path, source })
            })
            .ok_or_else(|| AdbNotFound::NotFound(self.describe()))
    }

    /// As in a shell, a simple name is only searched in `PATH`, anything else is the path of a file.
    fn find_adb_variable(&self, value: &Path) -> Option<PathBuf> {
        if value.components().count() == 1 && value.file_name() == Some(value.as_os_str()) {
            self.search_path()
                .find_map(|directory| executable(&directory.join(value)))
        } else {
            executable(value)
        }
    }

    /// An empty item of `PATH` designates the current directory: ignore it, as executing a file found
    /// there would be surprising. A relative one is explicit, so it is honored, as in a shell.
    fn search_path(&self) -> impl Iterator<Item = &PathBuf> {
        self.path
            .iter()
            .filter(|directory| !directory.as_os_str().is_empty())
    }

    fn sdks(&self) -> Vec<(&Path, Source)> {
        let mut sdks = Vec::new();
        if let Some(ref sdk) = self.android_home {
            sdks.push((sdk.as_path(), Source::AndroidHome));
        }
        if let Some(ref sdk) = self.android_sdk_root {
            sdks.push((sdk.as_path(), Source::AndroidSdkRoot));
        }
        for sdk in &self.default_sdks {
            sdks.push((sdk.as_path(), Source::DefaultSdk));
        }
        sdks
    }

    fn describe(&self) -> Vec<String> {
        let mut locations = Vec::new();
        locations.push(String::from("the environment variable ADB (not set)"));
        if let Some(ref directory) = self.program_directory {
            locations.push(format!(
                "the directory of gnirehtet ({})",
                directory.display()
            ));
        }
        locations.push(String::from("the directories of PATH"));
        let mut describe_variable = |name: &str, sdk: &Option<PathBuf>| {
            locations.push(match sdk {
                Some(sdk) => format!("{} ({})", name, sdk.join(PLATFORM_TOOLS).display()),
                None => format!("{} (not set)", name),
            });
        };
        describe_variable("ANDROID_HOME", &self.android_home);
        describe_variable("ANDROID_SDK_ROOT", &self.android_sdk_root);
        for sdk in &self.default_sdks {
            locations.push(sdk.join(PLATFORM_TOOLS).display().to_string());
        }
        locations
    }
}

/// Return the absolute path if it is an executable file, possibly after having added the extension
/// (`.exe`).
fn executable(path: &Path) -> Option<PathBuf> {
    let mut with_extension = path.as_os_str().to_os_string();
    with_extension.push(env::consts::EXE_SUFFIX);
    [PathBuf::from(with_extension), path.to_path_buf()]
        .into_iter()
        .find(|path| is_executable(path))
        .and_then(|path| path::absolute(path).ok())
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The directory containing the executable of gnirehtet.
pub fn program_directory() -> Option<PathBuf> {
    env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Search adb. The result is kept once it has been found.
pub fn find() -> Result<&'static Adb, AdbNotFound> {
    static ADB: OnceLock<Adb> = OnceLock::new();
    if let Some(adb) = ADB.get() {
        return Ok(adb);
    }
    let adb = SearchLocations::from_environment().find()?;
    debug!(target: TAG, "Using {} ({})", adb.path.display(), adb.source.id());
    Ok(ADB.get_or_init(|| adb))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::TempDir;
    use std::fs;

    fn create_executable(directory: &Path, name: &str) -> PathBuf {
        fs::create_dir_all(directory).unwrap();
        let path = directory.join(format!("{}{}", name, env::consts::EXE_SUFFIX));
        fs::write(&path, "fake").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn locations(root: &Path) -> SearchLocations {
        SearchLocations {
            adb_variable: None,
            program_directory: Some(root.join("program")),
            path: vec![PathBuf::new(), root.join("path1"), root.join("path2")],
            android_home: Some(root.join("home")),
            android_sdk_root: Some(root.join("root")),
            default_sdks: vec![root.join("default")],
        }
    }

    #[test]
    fn search_order() {
        let temp = TempDir::new("adb-order");
        let root = temp.path();
        let locations = locations(root);
        // from the last location to the first one: each one must take precedence over the previous ones
        let expected = [
            (
                root.join("default").join(PLATFORM_TOOLS),
                Source::DefaultSdk,
            ),
            (
                root.join("root").join(PLATFORM_TOOLS),
                Source::AndroidSdkRoot,
            ),
            (root.join("home").join(PLATFORM_TOOLS), Source::AndroidHome),
            (root.join("path2"), Source::Path),
            (root.join("path1"), Source::Path),
            (
                root.join("program").join(PLATFORM_TOOLS),
                Source::ProgramDirectory,
            ),
            (root.join("program"), Source::ProgramDirectory),
        ];
        assert!(locations.find().is_err());
        for (directory, source) in expected {
            let path = create_executable(&directory, "adb");
            assert_eq!(Ok(Adb { path, source }), locations.find());
        }

        let path = create_executable(&root.join("custom"), "my-adb");
        let locations = SearchLocations {
            adb_variable: Some(path.clone().into_os_string()),
            ..locations
        };
        let source = Source::AdbVariable;
        assert_eq!(Ok(Adb { path, source }), locations.find());
    }

    #[test]
    fn adb_variable() {
        let temp = TempDir::new("adb-variable");
        let root = temp.path();
        create_executable(&root.join("path1"), "adb");
        let path = create_executable(&root.join("path2"), "my-adb");
        let find = |value: PathBuf| {
            let locations = SearchLocations {
                adb_variable: Some(value.into_os_string()),
                ..locations(root)
            };
            locations.find().map(|adb| adb.path)
        };
        // the extension is optional
        assert_eq!(Ok(path.clone()), find(path.with_extension("")));
        // a name is searched in PATH
        assert_eq!(Ok(path), find("my-adb".into()));

        // do not use another adb if this one does not exist
        let missing = root.join("missing");
        let error = find(missing.clone()).unwrap_err();
        assert_eq!(
            AdbNotFound::InvalidVariable(missing.display().to_string()),
            error
        );
        assert!(error.to_string().contains("ADB is set to"));
        // a directory is not an executable
        assert!(find(root.join("path1")).is_err());
    }

    /// These tests do not change the current directory, which is shared by all the threads: this is the
    /// directory of the crate.
    #[test]
    fn relative_paths() {
        let current = env::current_dir().unwrap();
        let temp = TempDir::new_in(&current.join("target"), "adb-relative");
        let relative = temp.path().strip_prefix(&current).unwrap();
        let path = create_executable(temp.path(), "my-adb");
        let find = |adb_variable: &Path, path: Vec<PathBuf>| {
            let locations = SearchLocations {
                adb_variable: Some(adb_variable.as_os_str().to_os_string()),
                path,
                ..locations(&temp.path().join("missing"))
            };
            locations.find().map(|adb| adb.path)
        };
        assert_eq!(Ok(path.clone()), find(&relative.join("my-adb"), vec![]));
        // as in a shell, a relative directory of PATH is honored
        let name = Path::new("my-adb");
        assert_eq!(Ok(path), find(name, vec![relative.to_path_buf()]));

        // a simple name is never searched in the current directory
        let file = current.join(format!(
            "gnirehtet-test-{}{}",
            std::process::id(),
            env::consts::EXE_SUFFIX
        ));
        create_executable(&current, file.file_stem().unwrap().to_str().unwrap());
        let simple_name = find(Path::new(file.file_name().unwrap()), vec![PathBuf::new()]);
        let explicit = find(&Path::new(".").join(file.file_name().unwrap()), vec![]);
        fs::remove_file(&file).unwrap();
        assert!(simple_name.is_err());
        assert_eq!(Ok(file), explicit);
    }

    #[test]
    #[cfg(unix)]
    fn ignore_non_executable_file() {
        let temp = TempDir::new("adb-permissions");
        let root = temp.path();
        fs::create_dir_all(root.join("path1")).unwrap();
        fs::write(root.join("path1").join("adb"), "not executable").unwrap();
        let path = create_executable(&root.join("path2"), "adb");
        assert_eq!(path, locations(root).find().unwrap().path);
    }

    #[test]
    fn describe_locations() {
        let temp = TempDir::new("adb-describe");
        let root = temp.path();
        let locations = SearchLocations {
            android_sdk_root: None,
            ..locations(root)
        };
        let message = locations.find().unwrap_err().to_string();
        for expected in [
            root.join("program").display().to_string(),
            String::from("PATH"),
            root.join("home").join(PLATFORM_TOOLS).display().to_string(),
            String::from("ANDROID_SDK_ROOT (not set)"),
            root.join("default")
                .join(PLATFORM_TOOLS)
                .display()
                .to_string(),
            String::from("gnirehtet install-adb"),
            String::from(PLATFORM_TOOLS_PAGE),
        ] {
            assert!(
                message.contains(&expected),
                "{} not in {}",
                expected,
                message
            );
        }
    }

    #[test]
    fn environment() {
        // the result depends on this computer, but the usual location must always be known
        let locations = SearchLocations::from_environment();
        assert_eq!(1, locations.default_sdks.len());
        assert!(locations.program_directory.unwrap().is_dir());
    }
}
