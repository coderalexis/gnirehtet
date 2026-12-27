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

import java.util.ArrayList;
import java.util.List;

public class StartingDevicesTest {

    private final StartingDevices devices = new StartingDevices();
    private final List<String> started = new ArrayList<>();

    @Test
    public void testStartOnce() {
        // released whatever the result is
        for (boolean expected : new boolean[] {true, false, true}) {
            started.clear();
            boolean result = devices.run("A", () -> {
                started.add("A");
                return expected;
            });
            Assert.assertEquals(expected, result);
            Assert.assertEquals(List.of("A"), started);
        }
    }

    @Test
    public void testSkipDuplicates() {
        boolean result = devices.run("A", () -> {
            started.add("A");
            if (started.size() > 1) {
                return true;
            }
            // detected several times during the first execution
            for (int i = 0; i < 3; ++i) {
                Assert.assertFalse(devices.run("A", () -> {
                    throw new AssertionError("Already being started");
                }));
            }
            // the other devices are independent
            Assert.assertTrue(devices.run("B", () -> started.add("B")));
            return false;
        });
        Assert.assertTrue(result);
        Assert.assertEquals(List.of("A", "B", "A"), started);
    }

    @Test
    public void testReleaseOnException() {
        try {
            devices.run("A", () -> {
                throw new IllegalStateException("expected by the test");
            });
            Assert.fail("The exception must be thrown");
        } catch (IllegalStateException e) {
            // expected
        }
        Assert.assertTrue(devices.run("A", () -> true));
    }
}
