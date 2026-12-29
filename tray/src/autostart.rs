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

//! What must be registered to start this program with the session of the user.

use std::path::Path;

/// Return the command which starts this program.
pub fn command(program: &Path) -> String {
    // a path cannot contain any quote on Windows
    format!("\"{}\"", program.display())
}

/// Indicate whether the registered command starts this program. If it has been moved, then the
/// command is obsolete, so the user must be able to enable it again.
pub fn is_enabled(registered: Option<&str>, program: &Path) -> bool {
    // the paths are not case-sensitive on Windows
    registered.is_some_and(|registered| {
        registered.trim().to_lowercase() == command(program).to_lowercase()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_registered_command() {
        let program = Path::new(r"C:\Program Files\gnirehtet\gnirehtet-tray.exe");
        assert_eq!(
            r#""C:\Program Files\gnirehtet\gnirehtet-tray.exe""#,
            command(program)
        );
        assert!(is_enabled(Some(&command(program)), program));
        assert!(is_enabled(
            Some(r#""c:\program files\gnirehtet\GNIREHTET-TRAY.EXE" "#),
            program
        ));
        assert!(!is_enabled(None, program));
        assert!(!is_enabled(Some(""), program));
        assert!(!is_enabled(Some(r#""C:\old\gnirehtet-tray.exe""#), program));
    }
}
