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

package com.genymobile.gnirehtet;

import com.genymobile.gnirehtet.relay.Log;

import java.util.HashMap;
import java.util.Map;
import java.util.function.BooleanSupplier;

/**
 * The devices on which a client is being started.
 * <p>
 * It guarantees that a client is never started several times simultaneously on the same device: the adb server may report a device as a new
 * one while its client is being started, which may take a long time (until the end of its boot, or until the user unlocks it).
 */
final class StartingDevices {

    private static final String TAG = StartingDevices.class.getSimpleName();

    // The devices being started. The value indicates whether they have been detected again since the beginning.
    private final Map<String, Boolean> devices = new HashMap<>();

    /**
     * Execute {@code start}, which returns whether it succeeded, unless it is already being executed for this device.
     * <p>
     * In that case, it is executed once again by the other thread when it has finished, however many times the device has been detected in
     * the meantime: the connection used by the first execution may have been lost, so its tunnel too. Starting a client which is already
     * started is harmless.
     *
     * @param serial the serial of the device
     * @param start  start the client
     * @return the last result, or {@code false} if it has not been executed by this thread
     */
    boolean run(String serial, BooleanSupplier start) {
        if (!begin(serial)) {
            Log.d(TAG, "The client of device " + serial + " is already being started");
            return false;
        }
        boolean released = false;
        try {
            boolean result;
            do {
                result = start.getAsBoolean();
                released = end(serial);
            } while (!released);
            return result;
        } finally {
            if (!released) {
                release(serial);
            }
        }
    }

    // Return false if the device is already being started.
    private synchronized boolean begin(String serial) {
        if (devices.containsKey(serial)) {
            devices.put(serial, true);
            return false;
        }
        devices.put(serial, false);
        return true;
    }

    // Return false if the device must be started again.
    private synchronized boolean end(String serial) {
        if (devices.get(serial)) {
            devices.put(serial, false);
            return false;
        }
        devices.remove(serial);
        return true;
    }

    private synchronized void release(String serial) {
        devices.remove(serial);
    }
}
