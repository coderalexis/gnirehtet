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

public class RoutesTest {

    private static void assertInvalid(String routes, String expectedMessage) {
        try {
            Routes.check(routes);
        } catch (IllegalArgumentException e) {
            Assert.assertTrue(e.getMessage(), e.getMessage().contains(expectedMessage));
            return;
        }
        Assert.fail("These routes are invalid: \"" + routes + "\"");
    }

    @Test
    public void testValidRoutes() {
        Routes.check("0.0.0.0/0");
        Routes.check("10.0.0.0/8");
        Routes.check("1.2.3.4");
        Routes.check("10.0.0.0/08");
        Routes.check("1.2.3.4/32,1.2.3.4/31,128.0.0.0/1,192.168.128.0/17,255.255.255.255");
    }

    @Test
    public void testInvalidAddresses() {
        for (String routes : new String[] {"", "/0", "abc", "example.com", "10.0.0/8", "10.0.0.0.0/8", "10.0.0.256", "0.0.0.0/0,",
            "0.0.0.0/0, 10.0.0.0/8", "010.0.0.0/8", "10.00.0.0/8", "0.0.0.00/0", "1.2.3.04", "0x0a.0.0.0/8", "10.0.0.\u0660/8"}) {
            assertInvalid(routes, "Invalid address in route");
        }
    }

    @Test
    public void testInvalidPrefixLengths() {
        for (String routes : new String[] {"0.0.0.0/33", "0.0.0.0/", "0.0.0.0/-1", "0.0.0.0/a", "0.0.0.0/255.0.0.0", "10.0.0.0/\u0668",
            "1.2.3.4,0.0.0.0/0/0"}) {
            assertInvalid(routes, "Invalid prefix length in route");
        }
    }

    @Test
    public void testRoutesWithHostBits() {
        assertInvalid("10.0.0.1/8", "expected 10.0.0.0/8");
        assertInvalid("1.2.3.4/0", "expected 0.0.0.0/0");
        assertInvalid("0.0.0.0/0,1.2.3.5/31", "expected 1.2.3.4/31");
        assertInvalid("192.168.255.0/17", "expected 192.168.128.0/17");
    }

    @Test
    public void testLoopbackRoutes() {
        assertInvalid("127.0.0.0/8", "loopback");
        assertInvalid("127.0.0.1", "loopback");
    }
}
