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
//! What this program reads from the system.

use super::wide;
use std::ptr;
use traylib::journal::Time;
use traylib::texts::Language;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The language of Windows for this user (not the format of the numbers and dates).
pub fn language() -> Language {
    const PRIMARY_LANGUAGE: u16 = 0x3ff;
    const LANG_SPANISH: u16 = 0xa;
    if unsafe { GetUserDefaultUILanguage() } & PRIMARY_LANGUAGE == LANG_SPANISH {
        Language::Spanish
    } else {
        Language::English
    }
}

/// Convert a time from UTC, with the offset which was used at that date.
pub fn to_local_time(time: Time) -> Time {
    let utc = SYSTEMTIME {
        wYear: time.year,
        wMonth: time.month,
        wDayOfWeek: 0,
        wDay: time.day,
        wHour: time.hour,
        wMinute: time.minute,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut local = utc;
    // on failure (the date is invalid), it is not changed
    unsafe { SystemTimeToTzSpecificLocalTime(ptr::null(), &utc, &mut local) };
    Time {
        year: local.wYear,
        month: local.wMonth,
        day: local.wDay,
        hour: local.wHour,
        minute: local.wMinute,
    }
}

/// Open a page in the browser of the user.
pub fn open_url(url: &str) {
    // anything else could execute a program
    if !url.starts_with("https://") {
        return;
    }
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
}
