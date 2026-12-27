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

public class CommandLineArgumentsTest {

    private static final int ACCEPT_ALL = CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_DNS_SERVER
            | CommandLineArguments.PARAM_ROUTES | CommandLineArguments.PARAM_PORT;

    @Test
    public void testNoArgs() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL);
        Assert.assertNull(args.getSerial());
        Assert.assertNull(args.getDnsServers());
    }

    @Test
    public void testSerialOnly() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "myserial");
        Assert.assertEquals("myserial", args.getSerial());
        Assert.assertNull(args.getDnsServers());
    }

    @Test(expected = IllegalArgumentException.class)
    public void testInvalidParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "myserial", "other");
    }

    @Test
    public void testDnsServersOnly() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "-d", "8.8.8.8");
        Assert.assertNull(args.getSerial());
        Assert.assertEquals("8.8.8.8", args.getDnsServers());
    }

    @Test
    public void testSerialAndDnsServers() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "myserial", "-d", "8.8.8.8");
        Assert.assertEquals("myserial", args.getSerial());
        Assert.assertEquals("8.8.8.8", args.getDnsServers());
    }

    @Test
    public void testDnsServersAndSerial() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "-d", "8.8.8.8", "myserial");
        Assert.assertEquals("myserial", args.getSerial());
        Assert.assertEquals("8.8.8.8", args.getDnsServers());
    }

    @Test(expected = IllegalArgumentException.class)
    public void testSerialWithNoDnsServersParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "myserial", "-d");
    }

    @Test(expected = IllegalArgumentException.class)
    public void testNoDnsServersParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-d");
    }

    @Test
    public void testRoutesParameter() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "-r", "1.2.3.0/24");
        Assert.assertEquals("1.2.3.0/24", args.getRoutes());
    }

    @Test(expected = IllegalArgumentException.class)
    public void testInvalidRoutesParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-r", "0.0.0.0/0,10.0.0.1/8");
    }

    @Test(expected = IllegalArgumentException.class)
    public void testNoRoutesParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-r");
    }

    @Test
    public void testPortParameter() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "-p", "1234");
        Assert.assertEquals(1234, args.getPort());
    }

    @Test
    public void testDefaultPort() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "myserial");
        Assert.assertEquals(CommandLineArguments.DEFAULT_PORT, args.getPort());
    }

    @Test(expected = IllegalArgumentException.class)
    public void testNoPortParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-p");
    }

    @Test(expected = IllegalArgumentException.class)
    public void testInvalidPortStringParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-p", "abc");
    }

    @Test(expected = IllegalArgumentException.class)
    public void testInvalidPortZeroParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-p", "0");
    }

    @Test(expected = IllegalArgumentException.class)
    public void testInvalidPortTooLargeParameter() {
        CommandLineArguments.parse(ACCEPT_ALL, "-p", "65536");
    }

    private static void assertIPv6Rejected(String... args) {
        try {
            CommandLineArguments.parse(ACCEPT_ALL, args);
            Assert.fail("IPv6 is not supported, so it must be rejected");
        } catch (IllegalArgumentException e) {
            Assert.assertTrue(e.getMessage(), e.getMessage().contains("IPv6 requires the Rust relay"));
        }
    }

    @Test
    public void testIPv6IsRejected() {
        assertIPv6Rejected("-6");
        assertIPv6Rejected("--ipv6");
        assertIPv6Rejected("myserial", "-6");
        assertIPv6Rejected("-6", "myserial");
        assertIPv6Rejected("-r", "::/0");
        assertIPv6Rejected("-r", "0.0.0.0/0,fd00::/64");
        assertIPv6Rejected("-d", "2001:db8::53");
        assertIPv6Rejected("-d", "8.8.8.8,2001:db8::53");
    }

    @Test
    public void testIPv4IsNotRejected() {
        CommandLineArguments args = CommandLineArguments.parse(ACCEPT_ALL, "-r", "10.0.0.0/8,1.2.3.4", "-d", "8.8.8.8,1.1.1.1");
        Assert.assertEquals("10.0.0.0/8,1.2.3.4", args.getRoutes());
        Assert.assertEquals("8.8.8.8,1.1.1.1", args.getDnsServers());
    }

    @Test
    public void testInvalidDnsServersAreRejected() {
        String[] invalid = {"", "dns.google", "8.8.8.8,foo", "8.8.8.8, 1.1.1.1", " 8.8.8.8", "8.8.8.8,", ",8.8.8.8", "8.8.8.8,,1.1.1.1",
                "8.8.8", "8.8.8.256", "08.8.8.8", "8.8.8.8:53", "8.8.8.8/32"};
        for (String dnsServers : invalid) {
            assertInvalidValue(ACCEPT_ALL, "expected an IP address", "-d", dnsServers);
        }
        // the service of the client would refuse them
        assertInvalidValue(ACCEPT_ALL, "the device itself", "-d", "127.0.0.1");
        assertInvalidValue(ACCEPT_ALL, "the device itself", "-d", "8.8.8.8,0.0.0.0");
    }

    private static void assertInvalidValue(int acceptedParameters, String expectedMessage, String option, String value) {
        try {
            CommandLineArguments.parse(acceptedParameters, option, value);
        } catch (IllegalArgumentException e) {
            Assert.assertTrue(e.getMessage(), e.getMessage().contains(expectedMessage));
            return;
        }
        Assert.fail("Accepted: " + option + " \"" + value + "\"");
    }

    private static void assertRejected(int acceptedParameters, String... args) {
        try {
            CommandLineArguments.parse(acceptedParameters, args);
        } catch (IllegalArgumentException e) {
            return;
        }
        Assert.fail("Accepted: " + String.join(" ", args));
    }

    @Test
    public void testSerialOption() {
        int parameters = CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_PORT;
        CommandLineArguments args = CommandLineArguments.parse(parameters, "-s", "emulator-5554", "-p", "1234");
        Assert.assertEquals("emulator-5554", args.getSerial());
        Assert.assertEquals(1234, args.getPort());

        assertRejected(parameters, "-s");
        assertRejected(parameters, "-s", "a", "-s", "b");
        assertRejected(parameters, "a", "-s", "b");
        assertRejected(parameters, "-s", "a", "b");
        assertRejected(CommandLineArguments.PARAM_PORT, "-s", "a");
    }

    @Test
    public void testUnknownOptionIsNotASerial() {
        for (String option : new String[] {"--jsn", "-6", "--json", "--yes"}) {
            assertRejected(CommandLineArguments.PARAM_SERIAL, option);
        }
    }

    @Test
    public void testJsonAndYesOptions() {
        CommandLineArguments args = CommandLineArguments.parse(CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_JSON,
                "--json", "a");
        Assert.assertTrue(args.isJson());
        Assert.assertFalse(args.isYes());
        Assert.assertEquals("a", args.getSerial());
        Assert.assertTrue(CommandLineArguments.parse(CommandLineArguments.PARAM_YES, "-y").isYes());
        Assert.assertTrue(CommandLineArguments.parse(CommandLineArguments.PARAM_YES, "--yes").isYes());
        Assert.assertFalse(CommandLineArguments.parse(CommandLineArguments.PARAM_JSON).isJson());
    }
}
