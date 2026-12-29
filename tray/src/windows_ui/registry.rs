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

//! Start this program with the session of the user (it does not require any administrator right), and
//! read the theme.

use super::wide;
use std::io;
use std::mem;
use std::path::Path;
use std::ptr;
use traylib::autostart;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ,
};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "gnirehtet-tray";

pub fn is_autostart_enabled(program: &Path) -> bool {
    autostart::is_enabled(read(KEY, VALUE).as_deref(), program)
}

pub fn set_autostart(program: &Path, enabled: bool) -> io::Result<()> {
    if enabled {
        write(KEY, VALUE, &autostart::command(program))
    } else {
        delete(KEY, VALUE)
    }
}

/// Indicate whether the user chose the dark mode for the applications.
pub fn is_dark_theme() -> bool {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let mut light = 1u32;
    let mut size = mem::size_of_val(&light) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    result == ERROR_SUCCESS && light == 0
}

/// Return `None` if the value does not exist or could not be read.
fn read(key: &str, name: &str) -> Option<String> {
    // more than the maximum length of a path
    let mut buffer = vec![0u16; 0x8010];
    let mut size = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let end = buffer.iter().position(|&unit| unit == 0)?;
    Some(String::from_utf16_lossy(&buffer[..end]))
}

fn write(key: &str, name: &str, value: &str) -> io::Result<()> {
    let value = wide(value);
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    to_result(result)
}

fn delete(key: &str, name: &str) -> io::Result<()> {
    let result =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    to_result(result)
}

fn to_result(error: u32) -> io::Result<()> {
    if error == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    /// It does not use the real key, which would register the test.
    #[test]
    fn write_read_and_delete() {
        let key = format!("Software\\gnirehtet-tray-test-{}", std::process::id());
        let command = autostart::command(Path::new(r"C:\Program Files\é\gnirehtet-tray.exe"));
        assert_eq!(None, read(&key, VALUE));
        write(&key, VALUE, &command).unwrap();
        assert_eq!(Some(command), read(&key, VALUE));
        delete(&key, VALUE).unwrap();
        assert_eq!(None, read(&key, VALUE));
        // not an error
        delete(&key, VALUE).unwrap();
        let result = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        assert_eq!(ERROR_SUCCESS, result);
    }
}
