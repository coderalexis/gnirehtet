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

import android.util.Log;

import java.io.IOException;
import java.io.InterruptedIOException;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Forwarding in one direction, expected to run until it is explicitly stopped.
 * <p>
 * If it ends for any other reason, nothing would be forwarded anymore while the VPN would still be active, so the device would have no
 * network at all: this must be reported.
 */
abstract class ForwardingTask implements Runnable {

    private static final String TAG = ForwardingTask.class.getSimpleName();

    private final String name;
    private final AtomicBoolean stopped;
    private final Runnable failureListener;

    /**
     * Create a task.
     *
     * @param name            the name to use in logs
     * @param stopped         whether the end of the task is expected
     * @param failureListener called (from the thread executing the task) if the task ends unexpectedly
     */
    ForwardingTask(String name, AtomicBoolean stopped, Runnable failureListener) {
        this.name = name;
        this.stopped = stopped;
        this.failureListener = failureListener;
    }

    /**
     * Forward the packets, until the end of the stream or an error.
     *
     * @throws IOException if an I/O error occurs
     */
    protected abstract void forward() throws IOException;

    @Override
    public void run() {
        Log.d(TAG, name + " forwarding started");
        try {
            forward();
            Log.d(TAG, name + " forwarding stopped");
        } catch (InterruptedIOException e) {
            Log.d(TAG, name + " interrupted");
        } catch (IOException | RuntimeException e) {
            Log.e(TAG, name + " exception", e);
        } finally {
            if (!stopped.get()) {
                Log.e(TAG, name + " forwarding ended unexpectedly");
                failureListener.run();
            }
        }
    }
}
