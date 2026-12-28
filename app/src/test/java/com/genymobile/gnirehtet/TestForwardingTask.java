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

import org.junit.Assert;
import org.junit.Test;

import java.io.IOException;
import java.io.InterruptedIOException;
import java.util.concurrent.atomic.AtomicBoolean;

public class TestForwardingTask {

    private final AtomicBoolean stopped = new AtomicBoolean();
    private int failures;

    private void run(final Exception exception) {
        new ForwardingTask("Test", stopped, new Runnable() {
            @Override
            public void run() {
                ++failures;
            }
        }) {
            @Override
            protected void forward() throws IOException {
                if (exception instanceof IOException) {
                    throw (IOException) exception;
                }
                if (exception != null) {
                    throw (RuntimeException) exception;
                }
            }
        }.run();
    }

    @Test
    public void testUnexpectedEndIsReported() {
        // typically, the VPN interface cannot be read or written anymore
        run(new IOException("expected by the test"));
        Assert.assertEquals(1, failures);
        run(new IllegalStateException("expected by the test"));
        Assert.assertEquals(2, failures);
        // end of stream
        run(null);
        Assert.assertEquals(3, failures);
        run(new InterruptedIOException("expected by the test"));
        Assert.assertEquals(4, failures);
    }

    @Test
    public void testExpectedEndIsNotReported() {
        stopped.set(true);
        run(new InterruptedIOException("expected by the test"));
        run(new IOException("expected by the test"));
        run(null);
        Assert.assertEquals(0, failures);
    }
}
