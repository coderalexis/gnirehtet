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

//! Command `install-adb`: download adb from the official website, if the user accepts.
//!
//! The download is delegated to `curl` (provided by Windows and macOS), or to `wget` on the Linux
//! distributions which do not install `curl` by default: an HTTPS client written in Rust would
//! multiply the size of the executable, only for this command.

use crate::adb::{self, Adb, PLATFORM_TOOLS, PLATFORM_TOOLS_PAGE};
use crate::zip::ZipArchive;
use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};

const BASE_URL: &str = "https://dl.google.com/android/repository";
/// Only for tests: download from another server (possibly by HTTP).
const TEST_URL_VARIABLE: &str = "GNIREHTET_TEST_ADB_URL";
const LICENSE_URL: &str = "https://developer.android.com/studio/terms";

/// The files to extract, starting with adb itself.
const FILES: &[&str] = if cfg!(windows) {
    &["adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll", "NOTICE.txt"]
} else {
    &["adb", "NOTICE.txt"]
};
/// This file contains the licenses, adb works without it.
const OPTIONAL_FILE: &str = "NOTICE.txt";

/// Download and install adb. If `yes` is set, do not ask for a confirmation.
pub fn install(yes: bool) -> Result<(), String> {
    let archive = archive_name()?;
    let program_directory = adb::program_directory()
        .ok_or_else(|| String::from("the directory of gnirehtet is unknown"))?;
    let (base_url, https_only) = match test_url(env::var(TEST_URL_VARIABLE).ok()) {
        Some(url) => (url, false),
        None => (BASE_URL.to_string(), true),
    };
    let url = format!("{}/{}", base_url, archive);
    let destination = program_directory.join(PLATFORM_TOOLS);

    let current = adb::find().ok();
    print!("{}", describe(&url, &destination, current));
    if !yes && !confirm(&mut io::stdin().lock()).map_err(|err| err.to_string())? {
        return Err(String::from("cancelled, nothing has been installed"));
    }

    let temp = TempDirectory::create(&program_directory).map_err(|err| {
        format!(
            "cannot write to {}: {}. Download adb manually: {}",
            program_directory.display(),
            err,
            PLATFORM_TOOLS_PAGE
        )
    })?;
    let file = temp.0.join(archive);
    println!("Downloading {}...", url);
    download(&url, &file, https_only)?;
    let data = fs::read(&file).map_err(|err| format!("cannot read {}: {}", file.display(), err))?;
    install_archive(&data, &temp.0, &destination)?;

    let path = destination.join(FILES[0]);
    println!("adb is installed: {}", path.display());
    if env::var_os("ADB").is_some_and(|value| !value.is_empty()) {
        println!(
            "However, the environment variable ADB is set, so gnirehtet uses it instead. Unset it to \
             use the installed one."
        );
    } else {
        println!("gnirehtet will find it there, there is nothing to configure.");
    }
    Ok(())
}

/// An empty variable is considered as not defined.
fn test_url(variable: Option<String>) -> Option<String> {
    variable.filter(|url| !url.is_empty())
}

/// The name of the archive for this platform.
fn archive_name() -> Result<&'static str, String> {
    if cfg!(windows) {
        Ok("platform-tools-latest-windows.zip")
    } else if cfg!(target_os = "macos") {
        Ok("platform-tools-latest-darwin.zip")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Ok("platform-tools-latest-linux.zip")
    } else {
        Err(format!(
            "Google does not provide adb for this platform ({} {}): install it from the packages of \
             your system (for example android-tools-adb or android-tools)",
            env::consts::OS,
            env::consts::ARCH
        ))
    }
}

/// Describe what will be done, before asking for a confirmation.
fn describe(url: &str, destination: &Path, current: Option<&Adb>) -> String {
    let mut text = format!(
        "This command downloads adb, from the Android SDK Platform-Tools published by Google.\n  \
         URL:         {}\n  \
         Destination: {}\n  \
         Files:       {} (the other ones are not extracted)\n\
         By continuing, you accept the terms of the Android SDK License Agreement:\n  \
         {}\n",
        url,
        destination.display(),
        FILES.join(", "),
        LICENSE_URL
    );
    if let Some(adb) = current {
        text.push_str(&format!(
            "Note that adb is already available: {}\n",
            adb.path.display()
        ));
    }
    if FILES.iter().any(|file| destination.join(file).exists()) {
        text.push_str(
            "WARNING: the files which already exist in the destination will be replaced.\n",
        );
    }
    text
}

fn confirm<R: BufRead>(input: &mut R) -> io::Result<bool> {
    print!("Continue? [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    if input.read_line(&mut answer)? == 0 {
        // end of file, for example if it is executed by a script: use --yes in that case
        println!();
    }
    Ok(["y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}

/// Download with the first tool which exists.
fn download(url: &str, file: &Path, https_only: bool) -> Result<(), String> {
    let mut tools = vec![curl(url, file, https_only)];
    if !cfg!(windows) {
        tools.push(wget(url, file, https_only));
    }
    for mut tool in tools {
        match tool.stdin(Stdio::null()).status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => return Err(format!("the download failed ({})", status)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("the download failed: {}", err)),
        }
    }
    Err(format!(
        "curl is necessary to download a file. Install it, or download adb manually: {}",
        PLATFORM_TOOLS_PAGE
    ))
}

fn curl(url: &str, file: &Path, https_only: bool) -> Command {
    let protocols = if https_only { "=https" } else { "=http,https" };
    let mut command = Command::new("curl");
    command
        // it must be the first argument: ignore the configuration of the user
        .arg("--disable")
        .args(["--fail", "--location", "--progress-bar", "--show-error"])
        .args(["--connect-timeout", "30"])
        .args(["--proto", protocols, "--proto-redir", protocols])
        .arg("--output")
        .arg(file)
        .arg(url);
    command
}

fn wget(url: &str, file: &Path, https_only: bool) -> Command {
    let mut command = Command::new("wget");
    if https_only {
        command.arg("--https-only");
    }
    command
        .args(["--no-verbose", "--timeout=30", "--tries=3"])
        .arg("--output-document")
        .arg(file)
        .arg(url);
    command
}

/// Extract the necessary files to `temp`, then move them to the destination.
fn install_archive(data: &[u8], temp: &Path, destination: &Path) -> Result<(), String> {
    let archive = ZipArchive::parse(data).map_err(|err| format!("invalid download: {}", err))?;
    // Extract everything before changing anything in the destination
    let mut files = Vec::new();
    for &name in FILES {
        // the paths are the expected ones: they are never read from the archive
        let content = match archive.read(&format!("{}/{}", PLATFORM_TOOLS, name)) {
            Some(content) => content.map_err(|err| format!("invalid download: {}", err))?,
            None if name == OPTIONAL_FILE => continue,
            None => {
                return Err(format!(
                    "invalid download: it does not contain {}/{}",
                    PLATFORM_TOOLS, name
                ))
            }
        };
        let extracted = temp.join(name);
        write_file(&extracted, &content, name != OPTIONAL_FILE)
            .map_err(|err| format!("cannot write {}: {}", extracted.display(), err))?;
        files.push((extracted, destination.join(name)));
    }

    fs::create_dir_all(destination)
        .map_err(|err| format!("cannot create {}: {}", destination.display(), err))?;
    // adb is the first one: if it cannot be replaced, then nothing has been changed
    for (extracted, target) in files {
        fs::rename(&extracted, &target).map_err(|err| {
            format!(
                "cannot write {}: {} (if this adb is running, stop it with 'adb kill-server')",
                target.display(),
                err
            )
        })?;
    }
    Ok(())
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn write_file(path: &Path, content: &[u8], executable: bool) -> io::Result<()> {
    fs::write(path, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

/// A temporary directory next to the destination (the files must be on the same file system to be
/// moved), deleted when it is dropped.
struct TempDirectory(PathBuf);

impl TempDirectory {
    fn create(parent: &Path) -> io::Result<Self> {
        let path = parent.join(format!("{}.tmp{}", PLATFORM_TOOLS, process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::Source;
    use crate::test_utils::TempDir;
    use crate::zip::tests::create_archive;
    use std::io::{BufReader, Read};
    use std::net::TcpListener;
    use std::thread;

    const ARCHIVE: &[u8] = include_bytes!("../../testdata/platform-tools.zip");

    fn list(directory: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Start an HTTP server which answers to one request, and return its URL.
    fn serve(status: &'static str, body: &'static [u8]) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/file.zip", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            // read all the headers
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let headers = format!(
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                status,
                body.len()
            );
            stream.write_all(headers.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
            // wait for the client
            let _ = stream.read(&mut [0u8; 1]);
        });
        url
    }

    #[test]
    fn test_url_variable() {
        assert_eq!(None, test_url(None));
        assert_eq!(None, test_url(Some(String::new())));
        let url = String::from("http://localhost");
        assert_eq!(Some(url.clone()), test_url(Some(url)));
    }

    #[test]
    fn install_files() {
        let temp = TempDir::new("install");
        let destination = temp.path().join("dest");
        let extracted = TempDirectory::create(temp.path()).unwrap();
        install_archive(ARCHIVE, &extracted.0, &destination).unwrap();
        drop(extracted);

        let mut expected: Vec<_> = FILES.iter().map(|name| name.to_string()).collect();
        expected.sort();
        assert_eq!(expected, list(&destination));
        assert_eq!(vec!["dest"], list(temp.path()));
        let content = fs::read_to_string(destination.join(FILES[0])).unwrap();
        assert!(content.starts_with("fake adb for the tests\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let metadata = destination.join("adb").metadata().unwrap();
            assert_eq!(0o755, metadata.permissions().mode() & 0o777);
        }

        // the existing files are replaced, the other ones are kept
        fs::write(destination.join(FILES[0]), "old").unwrap();
        fs::write(destination.join("other"), "other").unwrap();
        let extracted = TempDirectory::create(temp.path()).unwrap();
        install_archive(ARCHIVE, &extracted.0, &destination).unwrap();
        let content = fs::read_to_string(destination.join(FILES[0])).unwrap();
        assert!(content.starts_with("fake adb for the tests\n"));
        assert!(destination.join("other").exists());
    }

    #[test]
    fn invalid_downloads() {
        let temp = TempDir::new("install-invalid");
        let destination = temp.path().join("dest");
        // change the compressed data of adb, stored just after its name
        let name = format!("{}/{}", PLATFORM_TOOLS, FILES[0]);
        let position = ARCHIVE
            .windows(name.len())
            .position(|window| window == name.as_bytes())
            .unwrap();
        let mut corrupted = ARCHIVE.to_vec();
        corrupted[position + name.len() + 5] ^= 0xff;
        for data in [
            b"<html>Not found</html>".to_vec(),
            create_archive(&[("other/adb", b"adb")]),
            corrupted,
        ] {
            let extracted = TempDirectory::create(temp.path()).unwrap();
            let err = install_archive(&data, &extracted.0, &destination).unwrap_err();
            assert!(err.starts_with("invalid download"), "{}", err);
            assert!(!destination.exists());
        }
    }

    #[test]
    fn download_files() {
        let temp = TempDir::new("download");
        let file = temp.path().join("file.zip");
        download(&serve("200 OK", ARCHIVE), &file, false).unwrap();
        assert_eq!(ARCHIVE, fs::read(&file).unwrap());

        let file = temp.path().join("missing.zip");
        let err = download(&serve("404 Not Found", b"error"), &file, false).unwrap_err();
        assert!(err.contains("the download failed"), "{}", err);
        // the option for tests is necessary to use HTTP
        assert!(download("http://127.0.0.1:9/file.zip", &file, true).is_err());
        assert!(!file.exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn download_with_wget() {
        let temp = TempDir::new("wget");
        let file = temp.path().join("file.zip");
        let status = wget(&serve("200 OK", ARCHIVE), &file, false).status();
        assert!(status.unwrap().success());
        assert_eq!(ARCHIVE, fs::read(&file).unwrap());
    }

    #[test]
    fn confirmation() {
        for (answer, expected) in [
            ("y\n", true),
            ("YES\r\n", true),
            ("n\n", false),
            ("\n", false),
            ("", false),
            ("yep\n", false),
        ] {
            let result = confirm(&mut answer.as_bytes()).unwrap();
            assert_eq!(expected, result, "{:?}", answer);
        }
    }

    #[test]
    fn description() {
        let temp = TempDir::new("install-describe");
        let url = "https://example.com/file.zip";
        let text = describe(url, temp.path(), None);
        let destination = temp.path().display().to_string();
        for expected in [url, destination.as_str(), LICENSE_URL, FILES[0]] {
            assert!(text.contains(expected), "{} not in {}", expected, text);
        }
        assert!(!text.contains("already"));

        let current = Adb {
            path: PathBuf::from("/current/adb"),
            source: Source::Path,
        };
        fs::write(temp.path().join(FILES[0]), "old").unwrap();
        let text = describe(url, temp.path(), Some(&current));
        assert!(text.contains("already available: /current/adb"));
        assert!(text.contains("will be replaced"));
    }
}
