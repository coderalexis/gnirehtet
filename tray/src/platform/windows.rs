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

use std::io;
use std::mem;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, GetStdHandle, CTRL_BREAK_EVENT,
    STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
};
use windows_sys::Win32::System::Threading::{
    SetProcessShutdownParameters, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
};

pub const EXECUTABLE_SUFFIX: &str = ".exe";

/// The programs are started with a console which has no window. Their own children (adb) use the same
/// one, so they do not open any window either.
pub fn hide_console(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Initialize the process which supervises the command line.
pub fn prepare_supervisor() {
    unsafe {
        // The adb server may be started by a child, and is never stopped: it must not keep the pipes
        // of this process open.
        for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let handle = GetStdHandle(id);
            if !handle.is_null() {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
        // At the end of the session, terminate this process after the other ones (the default level is
        // 0x280, and the highest ones are the first), so that it has some time to stop the clients.
        SetProcessShutdownParameters(0x100, 0);
    }
}

/// Start a program which is killed by the system if this process terminates for any reason.
///
/// Its own children are not killed: it may have started the adb server, used by other programs.
///
/// It is alone in a new process group, so that it can be interrupted.
pub fn spawn_supervised(command: &mut Command) -> io::Result<Child> {
    let job = supervised_job()?;
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let err = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    Ok(child)
}

/// The job is never closed explicitly: the system does it at the end of this process.
fn supervised_job() -> io::Result<&'static OwnedHandle> {
    static JOB: OnceLock<OwnedHandle> = OnceLock::new();
    if let Some(job) = JOB.get() {
        return Ok(job);
    }
    let job = unsafe {
        let handle = CreateJobObjectW(ptr::null(), ptr::null());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(handle);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        let result = SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            mem::size_of_val(&limits) as u32,
        );
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        job
    };
    Ok(JOB.get_or_init(|| job))
}

/// Ask a program started by `spawn_supervised()` to stop, as Ctrl+C does.
///
/// Ctrl+C cannot be sent to a single process group, contrary to Ctrl+Break. The command line handles
/// both of them in the same way. This process must be temporarily attached to the console of the
/// program, but does not receive the event, because it is not in its group.
pub fn interrupt(child: &Child) -> io::Result<()> {
    unsafe {
        FreeConsole();
        if AttachConsole(child.id()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = if GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
        FreeConsole();
        result
    }
}
