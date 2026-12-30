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

//! Decide how to add the icon to the notification area.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Add,
    Modify,
}

/// Display the icon, whether it already exists or not. `send` sends a request to the taskbar, and
/// returns whether it succeeded. Return `false` if it must be tried again later.
///
/// Windows also announces a new taskbar while the icon still exists, for example if the scale of the
/// screen changes: adding it again would always fail. The taskbar may also have added it even if it
/// answered too late, which is reported as a failure.
pub fn show(mut send: impl FnMut(Request) -> bool) -> bool {
    send(Request::Modify) || send(Request::Add)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like the taskbar: an icon can only be added once, and only modified if it exists.
    #[derive(Default)]
    struct Taskbar {
        ready: bool,
        icon: bool,
        /// The icon is added, but this is reported as a failure.
        late: bool,
        requests: Vec<Request>,
    }

    impl Taskbar {
        fn send(&mut self, request: Request) -> bool {
            self.requests.push(request);
            let success = self.ready && self.icon == (request == Request::Modify);
            self.icon |= success;
            success && !self.late
        }

        fn show(&mut self) -> bool {
            show(|request| self.send(request))
        }
    }

    #[test]
    fn new_taskbar() {
        let mut taskbar = Taskbar::default();
        assert!(!taskbar.show());
        taskbar.ready = true;
        assert!(taskbar.show());
        assert!(taskbar.icon);
    }

    #[test]
    fn existing_icon() {
        let mut taskbar = Taskbar {
            ready: true,
            icon: true,
            ..Taskbar::default()
        };
        assert!(taskbar.show());
        assert_eq!([Request::Modify], taskbar.requests[..]);
    }

    #[test]
    fn late_answer() {
        let mut taskbar = Taskbar {
            ready: true,
            late: true,
            ..Taskbar::default()
        };
        assert!(!taskbar.show());
        taskbar.late = false;
        assert!(taskbar.show());
    }
}
