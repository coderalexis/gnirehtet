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
import java.util.List;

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

    // The following tests use real outputs of adb

    private static List<Status.Device> parseDevices(String name) {
        return Status.parseDevices(TestData.read(name));
    }

    @Test
    public void testDevices() {
        Assert.assertEquals(List.of(new Status.Device("R58M00000AB", "device"), new Status.Device("emulator-5554", "device")),
                parseDevices("adb/devices.txt"));
        Assert.assertEquals(List.of(new Status.Device("emulator-5554", "offline")), parseDevices("adb/devices-offline.txt"));
        Assert.assertEquals(List.of(new Status.Device("R58M00000AB", "unauthorized"),
                new Status.Device("emulator-5554", "device"),
                new Status.Device("0123456789ABCDEF", "no permissions"),
                // the serial of a device connected by Wi-Fi may contain spaces
                new Status.Device("adb-R58M00000AB-x1y2z3 (2)._adb-tls-connect._tcp", "offline")), parseDevices("adb/devices-mixed.txt"));
        Assert.assertTrue(Status.parseDevices("List of devices attached\r\n\r\n").isEmpty());
        Assert.assertTrue(Status.parseDevices("* daemon not running; starting now at tcp:5037\n").isEmpty());
        Assert.assertTrue(Status.parseDevices("").isEmpty());
    }

    @Test
    public void testRealReverseList() {
        Assert.assertEquals(31416, Status.parseReversePort(TestData.read("adb/reverse-phone.txt")));
        Assert.assertEquals(31416, Status.parseReversePort(TestData.read("adb/reverse-emulator.txt")));
    }

    @Test
    public void testRealVersionCode() {
        Assert.assertEquals("15", Status.parseVersionCode(TestData.read("adb/package-phone.txt")));
        Assert.assertEquals("15", Status.parseVersionCode(TestData.read("adb/package-emulator.txt")));
    }

    @Test
    public void testUserLocked() {
        Assert.assertTrue(Status.isUserLocked("RUNNING_LOCKED\n"));
        Assert.assertTrue(Status.isUserLocked("RUNNING_UNLOCKING\n"));
        Assert.assertFalse(Status.isUserLocked("RUNNING_UNLOCKED\n"));
        Assert.assertFalse(Status.isUserLocked("Error: unknown command 'get-started-user-state'\n"));
        Assert.assertFalse(Status.isUserLocked(""));
    }

    @Test
    public void testAdbVersion() {
        Assert.assertEquals(new Status.AdbVersion("1.0.41", "36.0.2-14143358"), Status.parseAdbVersion(TestData.read("adb/version.txt")));
        // before 1.0.36, there was only one line
        Assert.assertEquals(new Status.AdbVersion("1.0.32", null), Status.parseAdbVersion("Android Debug Bridge version 1.0.32\n"));
        Assert.assertNull(Status.parseAdbVersion("unexpected"));
    }

    @Test
    public void testVpn() {
        Assert.assertEquals(new Status.Vpn("tun0", false), Status.parseVpn(TestData.read("adb/ip-addr-phone.txt")));
        String ipv6 = TestData.read("adb/ip-addr-emulator-ipv6.txt");
        Assert.assertEquals(new Status.Vpn("tun0", true), Status.parseVpn(ipv6));
        Assert.assertNull(Status.parseVpn(TestData.read("adb/ip-addr-emulator-no-vpn.txt")));
        // the same address on another type of interface, or a longer address
        Assert.assertNull(Status.parseVpn(ipv6.replace("tun0:", "eth1:")));
        Assert.assertNull(Status.parseVpn(ipv6.replace("10.0.0.2/", "10.0.0.20/")));
        Assert.assertNull(Status.parseVpn(""));
    }

    @Test
    public void testVpnDnsServers() {
        String phone = TestData.read("adb/connectivity-phone.txt");
        Assert.assertEquals(List.of("192.168.0.1"), Status.parseDnsServers(phone, "tun0"));
        String emulator = TestData.read("adb/connectivity-emulator-ipv6.txt");
        Assert.assertEquals(List.of("1.1.1.1", "8.8.8.8", "fd00::53"), Status.parseDnsServers(emulator, "tun0"));
        Assert.assertNull(Status.parseDnsServers(emulator, "tun1"));
        Assert.assertNull(Status.parseDnsServers("InterfaceName: tun0 other", "tun0"));
        Assert.assertNull(Status.parseDnsServers("", "tun0"));
        // format of the old versions of Android
        String old = "{InterfaceName: tun0 DnsAddresses: [8.8.8.8,8.8.4.4,] Domains: null}";
        Assert.assertEquals(List.of("8.8.8.8", "8.8.4.4"), Status.parseDnsServers(old, "tun0"));
    }
}
