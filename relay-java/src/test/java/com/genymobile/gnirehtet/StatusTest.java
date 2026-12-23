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

import java.nio.charset.StandardCharsets;
import java.util.Arrays;

@SuppressWarnings("checkstyle:MagicNumber")
public class StatusTest {

    @Test
    public void testDnsQuery() {
        byte[] query = Status.buildDnsQuery();
        Assert.assertEquals(29, query.length);
        // the name is encoded as length-prefixed labels
        byte[] expectedName = "\u0007example\u0003com\u0000".getBytes(StandardCharsets.US_ASCII);
        Assert.assertArrayEquals(expectedName, Arrays.copyOfRange(query, 12, 25));
        // type A, class IN
        Assert.assertArrayEquals(new byte[] {0, 1, 0, 1}, Arrays.copyOfRange(query, 25, 29));
        // a query is not a response
        Assert.assertFalse(Status.isDnsResponse(query, query.length));
    }

    @Test
    public void testDnsResponse() {
        byte[] response = Status.buildDnsQuery();
        response[2] |= (byte) 0x80;
        Assert.assertTrue(Status.isDnsResponse(response, response.length));
        // too short
        Assert.assertFalse(Status.isDnsResponse(response, 3));
        // unexpected id
        response[0] ^= (byte) 0xff;
        Assert.assertFalse(Status.isDnsResponse(response, response.length));
    }

    @Test
    public void testReversePort() {
        String list = "UsbFfs tcp:5000 tcp:5001\nemulator-5554 localabstract:gnirehtet tcp:31416\n";
        Assert.assertEquals(31416, Status.parseReversePort(list));
        Assert.assertEquals(31416, Status.parseReversePort(list.replace("\n", "\r\n")));
        Assert.assertEquals(-1, Status.parseReversePort("UsbFfs tcp:5000 tcp:5001\n"));
        Assert.assertEquals(-1, Status.parseReversePort(""));
    }

    @Test
    public void testVersionCode() {
        String dumpsys = "Packages:\n  Package [com.genymobile.gnirehtet] (1234):\n"
                + "    versionCode=13 minSdk=21 targetSdk=34\n    versionName=2.6.2\n";
        Assert.assertEquals("13", Status.parseVersionCode(dumpsys));
        Assert.assertNull(Status.parseVersionCode("Unable to find package"));
    }
}
