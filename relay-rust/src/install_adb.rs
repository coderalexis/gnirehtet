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
use crate::output;
use crate::zip::ZipArchive;
use std::env;
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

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

/// Limits of a download.
struct Limits {
    size: u64,
    duration: Duration,
}

/// The archives contain less than 20 MB.
const LIMITS: Limits = Limits {
    size: 100 * 1024 * 1024,
    duration: Duration::from_secs(30 * 60),
};
const MAX_REDIRECTIONS: usize = 5;

/// Set on Ctrl+C: the temporary directory must be deleted before exiting.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Download and install adb. If `yes` is set, do not ask for a confirmation.
pub fn install(yes: bool) -> Result<(), String> {
    let archive = archive_name()?;
    let program_directory = adb::program_directory()
        .ok_or_else(|| String::from("the directory of gnirehtet is unknown"))?;
    let (base_url, official) = match test_url(env::var(TEST_URL_VARIABLE).ok()) {
        Some(url) => (url, false),
        None => (BASE_URL.to_string(), true),
    };
    let url = format!("{}/{}", base_url, archive);
    let destination = program_directory.join(PLATFORM_TOOLS);

    let current = adb::find().ok();
    print!("{}", describe(&url, &destination, current, official));
    if !yes && !confirm(&mut io::stdin().lock()).map_err(|err| err.to_string())? {
        return Err(String::from("cancelled, nothing has been installed"));
    }

    // do not stop in the middle of the installation
    output::ignore_closed();
    // Not before the confirmation, which must be interrupted immediately. The tools which download the
    // file also receive the signal.
    let _ = ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::Relaxed));
    TempDirectory::delete_stale(&program_directory);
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
    // only the test server may use HTTP
    download(&url, &file, official, &LIMITS)?;
    let data = fs::read(&file).map_err(|err| format!("cannot read {}: {}", file.display(), err))?;
    if INTERRUPTED.load(Ordering::Relaxed) {
        return Err(String::from("interrupted"));
    }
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
fn describe(url: &str, destination: &Path, current: Option<&Adb>, official: bool) -> String {
    let mut text = if official {
        String::from(
            "This command downloads adb, from the Android SDK Platform-Tools published by Google.\n",
        )
    } else {
        format!(
            "WARNING: {} is set, so adb is NOT downloaded from the official server of Google.\n\
             Unset this variable, unless you are testing gnirehtet itself.\n",
            TEST_URL_VARIABLE
        )
    };
    text.push_str(&format!(
        "  URL:         {}\n  \
         Destination: {}\n  \
         Files:       {} (the other ones are not extracted)\n\
         By continuing, you accept the terms of the Android SDK License Agreement:\n  \
         {}\n",
        url,
        destination.display(),
        FILES.join(", "),
        LICENSE_URL
    ));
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
    output::flush();
    let mut answer = String::new();
    if input.read_line(&mut answer)? == 0 {
        // end of file, for example if it is executed by a script: use --yes in that case
        println!();
    }
    Ok(["y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}

#[derive(Debug)]
enum DownloadError {
    ToolNotFound,
    Failed(String),
}

impl From<String> for DownloadError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// Download with the first tool which exists.
fn download(url: &str, file: &Path, https_only: bool, limits: &Limits) -> Result<(), String> {
    let mut result = download_with_curl(url, file, https_only, limits);
    if !cfg!(windows) && matches!(result, Err(DownloadError::ToolNotFound)) {
        result = download_with_wget(url, file, https_only, limits);
    }
    result.map_err(|err| match err {
        DownloadError::ToolNotFound => format!(
            "curl is necessary to download a file. Install it, or download adb manually: {}",
            PLATFORM_TOOLS_PAGE
        ),
        DownloadError::Failed(message) => format!("the download failed: {}", message),
    })
}

fn download_with_curl(
    url: &str,
    file: &Path,
    https_only: bool,
    limits: &Limits,
) -> Result<(), DownloadError> {
    let protocols = if https_only { "=https" } else { "=http,https" };
    let mut command = Command::new("curl");
    command
        // it must be the first argument: ignore the configuration of the user
        .arg("--disable")
        .args(["--fail", "--location", "--progress-bar", "--show-error"])
        .args(["--connect-timeout", "30"])
        // do not wait for a server which does not send anything
        .args(["--speed-limit", "1", "--speed-time", "30"])
        .args(["--max-redirs", &MAX_REDIRECTIONS.to_string()])
        .args(["--proto", protocols, "--proto-redir", protocols])
        .arg("--output")
        .arg(file)
        .arg(url);
    let status = execute(&mut command, file, limits)?;
    if !status.success() {
        return Err(DownloadError::Failed(format!("curl, {}", status)));
    }
    Ok(())
}

/// The option `--https-only` of `wget` is only applied to recursive downloads: it does not prevent it
/// from being redirected to HTTP. Therefore, handle the redirections here.
fn download_with_wget(
    url: &str,
    file: &Path,
    https_only: bool,
    limits: &Limits,
) -> Result<(), DownloadError> {
    const SERVER_ERROR: i32 = 8;
    let log = file.with_extension("log");
    let error = |err: io::Error| format!("cannot access {}: {}", log.display(), err);
    let mut url = url.to_string();
    for _ in 0..=MAX_REDIRECTIONS {
        check_protocol(&url, https_only)?;
        let mut command = Command::new("wget");
        command
            // ignore the configuration of the user
            .arg("--no-config")
            .args(["--no-verbose", "--server-response", "--max-redirect=0"])
            .args(["--timeout=30", "--tries=3"])
            .arg("--output-document")
            .arg(file)
            .arg(&url)
            .stderr(fs::File::create(&log).map_err(error)?);
        let status = execute(&mut command, file, limits)?;
        if status.success() {
            return Ok(());
        }
        let output = String::from_utf8_lossy(&fs::read(&log).map_err(error)?).into_owned();
        let location = if status.code() == Some(SERVER_ERROR) {
            find_redirection(&output)
        } else {
            None
        };
        match location {
            Some(location) => url = location.to_string(),
            None => {
                eprint!("{}", output);
                return Err(DownloadError::Failed(format!("wget, {}", status)));
            }
        }
    }
    Err(DownloadError::Failed(String::from("too many redirections")))
}

fn check_protocol(url: &str, https_only: bool) -> Result<(), String> {
    let has_protocol = |protocol: &str| {
        url.get(..protocol.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(protocol))
    };
    if has_protocol("https://") || !https_only && has_protocol("http://") {
        Ok(())
    } else {
        Err(format!("{} does not use HTTPS", url))
    }
}

/// Find the destination of a redirection in the headers printed by `wget --server-response`.
fn find_redirection(output: &str) -> Option<&str> {
    const HEADER: &str = "location:";
    output.lines().rev().find_map(|line| {
        let line = line.trim();
        let name = line.get(..HEADER.len())?;
        name.eq_ignore_ascii_case(HEADER)
            .then(|| line[HEADER.len()..].trim())
    })
}

/// Execute a command which writes a file, and stop it if a limit is exceeded or on Ctrl+C.
///
/// The options of the tools are not sufficient: `wget` has no equivalent, and the old versions of
/// `curl` ignore the maximum size if the server does not announce the actual one.
fn execute(
    command: &mut Command,
    file: &Path,
    limits: &Limits,
) -> Result<ExitStatus, DownloadError> {
    let mut child = match command.stdin(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(DownloadError::ToolNotFound)
        }
        Err(err) => return Err(DownloadError::Failed(err.to_string())),
    };
    let result = wait(&mut child, file, limits);
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok(result?)
}

fn wait(child: &mut Child, file: &Path, limits: &Limits) -> Result<ExitStatus, String> {
    const POLL_INTERVAL: Duration = Duration::from_millis(50);
    let start = Instant::now();
    loop {
        let status = child.try_wait().map_err(|err| err.to_string())?;
        if INTERRUPTED.load(Ordering::Relaxed) {
            return Err(String::from("interrupted"));
        }
        if file.metadata().is_ok_and(|file| file.len() > limits.size) {
            return Err(format!("the file is bigger than {} bytes", limits.size));
        }
        if let Some(status) = status {
            return Ok(status);
        }
        if start.elapsed() > limits.duration {
            return Err(format!(
                "it is not complete after {} seconds",
                limits.duration.as_secs()
            ));
        }
        thread::sleep(POLL_INTERVAL);
    }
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
    const PREFIX: &'static str = "platform-tools.tmp";

    /// Delete the directories left by the previous executions which were killed. Several simultaneous
    /// installations are not supported.
    fn delete_stale(parent: &Path) {
        for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let is_stale = name
                .to_str()
                .and_then(|name| name.strip_prefix(Self::PREFIX))
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()));
            // a symbolic link is not a directory here
            if is_stale && entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    fn create(parent: &Path) -> io::Result<Self> {
        let path = parent.join(format!("{}{}", Self::PREFIX, process::id()));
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
    use std::io::Write;
    use std::io::{BufReader, Read};
    use std::net::TcpListener;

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
        serve_with_headers(status, &format!("Content-Length: {}\r\n", body.len()), body)
    }

    fn serve_with_headers(status: &str, headers: &str, body: &'static [u8]) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/file.zip", listener.local_addr().unwrap());
        let headers = format!(
            "HTTP/1.1 {}\r\n{}Connection: close\r\n\r\n",
            status, headers
        );
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            // read all the headers
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            stream.write_all(headers.as_bytes()).unwrap();
            // the client may close the connection before the end
            let _ = stream.write_all(body);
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
            // which one is the actual one?
            create_archive(&[(&name, b"adb"), (&name, b"adb")]),
            corrupted,
        ] {
            let extracted = TempDirectory::create(temp.path()).unwrap();
            let err = install_archive(&data, &extracted.0, &destination).unwrap_err();
            assert!(err.starts_with("invalid download"), "{}", err);
            assert!(!destination.exists());
        }
    }

    /// Check a function which downloads a file.
    fn check_download<F, E>(name: &str, download: F)
    where
        F: Fn(&str, &Path, bool, &Limits) -> Result<(), E>,
        E: std::fmt::Debug,
    {
        let temp = TempDir::new(name);
        let file = temp.path().join("file.zip");
        let assert_fails = |url: &str, https_only: bool, limits: &Limits, expected: &str| {
            let err = format!(
                "{:?}",
                download(url, &file, https_only, limits).unwrap_err()
            );
            assert!(err.contains(expected), "{}", err);
        };
        let redirect = |url: &str| {
            // without the length, some versions of curl wait for the end of the connection
            let headers = format!("Location: {}\r\nContent-Length: 0\r\n", url);
            serve_with_headers("302 Found", &headers, b"")
        };

        download(&serve("200 OK", ARCHIVE), &file, false, &LIMITS).unwrap();
        assert_eq!(ARCHIVE, fs::read(&file).unwrap());
        fs::remove_file(&file).unwrap();
        // with a redirection
        let url = redirect(&serve("200 OK", ARCHIVE));
        download(&url, &file, false, &LIMITS).unwrap();
        assert_eq!(ARCHIVE, fs::read(&file).unwrap());

        assert_fails(&serve("404 Not Found", b"error"), false, &LIMITS, "exit");
        // the option for tests is necessary to use HTTP
        fs::remove_file(&file).ok();
        assert_fails(&serve("200 OK", ARCHIVE), true, &LIMITS, "");
        assert!(!file.exists());
        assert_fails(&redirect("ftp://127.0.0.1/file.zip"), false, &LIMITS, "");

        // whether the server announces the size or not
        let limits = Limits {
            size: ARCHIVE.len() as u64 - 1,
            duration: LIMITS.duration,
        };
        for url in [
            serve("200 OK", ARCHIVE),
            serve_with_headers("200 OK", "", ARCHIVE),
        ] {
            assert_fails(&url, false, &limits, "bigger than");
        }

        // the server does not send the end of the file
        let headers = format!("Content-Length: {}\r\n", ARCHIVE.len() + 1);
        let limits = Limits {
            size: LIMITS.size,
            duration: Duration::from_millis(500),
        };
        let url = serve_with_headers("200 OK", &headers, ARCHIVE);
        assert_fails(&url, false, &limits, "not complete");
    }

    #[test]
    fn download_files() {
        check_download("download", download);
    }

    #[test]
    fn download_with_curl_only() {
        check_download("curl", download_with_curl);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn download_with_wget_only() {
        check_download("wget", download_with_wget);
    }

    #[test]
    fn redirections() {
        let output = "  HTTP/1.1 302 Found\n  Server: test\n  Location: http://example.com/a\n  \
                      Content-Length: 0\n0 redirections exceeded.\n";
        let location = find_redirection(output);
        assert_eq!(Some("http://example.com/a"), location);
        assert_eq!(None, find_redirection("  HTTP/1.1 404 Not Found\n"));

        assert!(check_protocol("https://example.com/a", true).is_ok());
        assert!(check_protocol("HTTPS://example.com/a", true).is_ok());
        assert!(check_protocol("http://example.com/a", false).is_ok());
        for url in [location.unwrap(), "/a", "", "--option", "file:///a"] {
            assert!(check_protocol(url, true).is_err(), "{}", url);
        }
    }

    #[test]
    fn delete_stale_directories() {
        let temp = TempDir::new("install-stale");
        let names = [
            "platform-tools",
            "platform-tools.tmp",
            "platform-tools.tmp12",
            "platform-tools.tmp18446744073709551615",
            "platform-tools.tmp1a",
        ];
        for name in names {
            fs::create_dir(temp.path().join(name)).unwrap();
            fs::write(temp.path().join(name).join("file"), "content").unwrap();
        }
        fs::write(temp.path().join("platform-tools.tmp3"), "not a directory").unwrap();
        TempDirectory::delete_stale(temp.path());
        let expected = [
            "platform-tools",
            "platform-tools.tmp",
            "platform-tools.tmp1a",
            "platform-tools.tmp3",
        ];
        assert_eq!(expected.to_vec(), list(temp.path()));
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
        let text = describe(url, temp.path(), None, true);
        let destination = temp.path().display().to_string();
        for expected in [url, destination.as_str(), LICENSE_URL, FILES[0]] {
            assert!(text.contains(expected), "{} not in {}", expected, text);
        }
        assert!(!text.contains("already"));
        assert!(!text.contains("WARNING"));
        assert!(text.contains("published by Google"));

        let text = describe(url, temp.path(), None, false);
        assert!(text.starts_with("WARNING: GNIREHTET_TEST_ADB_URL is set"));
        assert!(!text.contains("published by Google"));

        let current = Adb {
            path: PathBuf::from("/current/adb"),
            source: Source::Path,
        };
        fs::write(temp.path().join(FILES[0]), "old").unwrap();
        let text = describe(url, temp.path(), Some(&current), true);
        assert!(text.contains("already available: /current/adb"));
        assert!(text.contains("will be replaced"));
    }
}
