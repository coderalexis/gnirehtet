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

//! The devices on which a client is being started.

use log::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

const TAG: &str = "StartingDevices";

/// Guarantee that a client is never started several times simultaneously on the same device.
///
/// The adb server may report a device as a new one while its client is being started, which may take
/// a long time: until the end of its boot, or until the user unlocks it.
#[derive(Clone, Default)]
pub struct StartingDevices {
    /// The devices being started. The value indicates whether they have been detected again since the
    /// beginning.
    devices: Arc<Mutex<HashMap<String, bool>>>,
}

impl StartingDevices {
    /// Execute `start`, which returns whether it succeeded, unless it is already being executed for
    /// this device.
    ///
    /// In that case, it is executed once again by the other thread when it has finished, however many
    /// times the device has been detected in the meantime: the connection used by the first execution
    /// may have been lost, so its tunnel too. Starting a client which is already started is harmless.
    ///
    /// Return the last result, or `false` if it has not been executed by this thread.
    pub fn run<F: Fn() -> bool>(&self, serial: &str, start: F) -> bool {
        if !self.begin(serial) {
            debug!(target: TAG, "The client of device {} is already being started", serial);
            return false;
        }
        let _guard = PanicGuard {
            devices: self,
            serial,
        };
        loop {
            let result = start();
            if self.end(serial) {
                return result;
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, bool>> {
        // the map is always consistent
        self.devices.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Return `false` if the device is already being started.
    fn begin(&self, serial: &str) -> bool {
        let mut devices = self.lock();
        if let Some(detected_again) = devices.get_mut(serial) {
            *detected_again = true;
            return false;
        }
        devices.insert(serial.to_string(), false);
        true
    }

    /// Return `false` if the device must be started again.
    fn end(&self, serial: &str) -> bool {
        let mut devices = self.lock();
        if devices.get(serial) == Some(&true) {
            devices.insert(serial.to_string(), false);
            return false;
        }
        devices.remove(serial);
        true
    }
}

/// Release the device if its thread panics.
struct PanicGuard<'a> {
    devices: &'a StartingDevices,
    serial: &'a str,
}

impl Drop for PanicGuard<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.devices.lock().remove(self.serial);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::panic::{self, AssertUnwindSafe};

    #[test]
    fn start_once() {
        let devices = StartingDevices::default();
        for expected in [true, false, true] {
            // released whatever the result is
            let count = Cell::new(0);
            let result = devices.run("A", || {
                count.set(count.get() + 1);
                expected
            });
            assert_eq!(expected, result);
            assert_eq!(1, count.get());
        }
    }

    #[test]
    fn skip_duplicates() {
        let devices = StartingDevices::default();
        let count = Cell::new(0);
        let other = Cell::new(0);
        let result = devices.run("A", || {
            count.set(count.get() + 1);
            if count.get() == 1 {
                // detected several times during the first execution
                for _ in 0..3 {
                    assert!(!devices.run("A", || panic!("Already being started")));
                }
                // the other devices are independent
                assert!(devices.run("B", || {
                    other.set(other.get() + 1);
                    true
                }));
            }
            count.get() == 2
        });
        assert!(result);
        assert_eq!(2, count.get());
        assert_eq!(1, other.get());
        assert!(devices.lock().is_empty());
    }

    #[test]
    fn release_on_panic() {
        let devices = StartingDevices::default();
        let start = || devices.run("A", || panic!("expected by the test"));
        assert!(panic::catch_unwind(AssertUnwindSafe(start)).is_err());
        assert!(devices.run("A", || true));
    }
}
