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

import java.nio.file.Paths;
import java.util.Arrays;

@SuppressWarnings("checkstyle:MagicNumber")
public class StatusReportTest {

    // the path is printed without any change, whatever the platform is
    private static final String ADB_PATH = "C:\\Android Sdk\\adb.exe";

    private static StatusReport.Device createPhone() {
        StatusReport.Device device = new StatusReport.Device("R58M00000AB", "device");
        device.dumpsysPackage = TestData.read("adb/package-phone.txt");
        device.reverseList = TestData.read("adb/reverse-phone.txt");
        device.ipAddr = TestData.read("adb/ip-addr-phone.txt");
        device.dumpsysConnectivity = TestData.read("adb/connectivity-phone.txt");
        return device;
    }

    private static StatusReport.Device createEmulator() {
        StatusReport.Device device = new StatusReport.Device("emulator-5554", "device");
        device.dumpsysPackage = TestData.read("adb/package-emulator.txt");
        device.reverseList = TestData.read("adb/reverse-emulator.txt");
        device.ipAddr = TestData.read("adb/ip-addr-emulator-ipv6.txt");
        device.dumpsysConnectivity = TestData.read("adb/connectivity-emulator-ipv6.txt");
        return device;
    }

    private static StatusReport createReport(StatusReport.Device... devices) {
        StatusReport report = new StatusReport();
        report.requiredVersionCode = 15;
        report.adb = new AdbFinder.Adb(Paths.get(ADB_PATH), AdbFinder.Source.PATH);
        report.adbVersion = Status.parseAdbVersion(TestData.read("adb/version.txt"));
        report.relayPort = 31416;
        report.relayListening = true;
        report.dnsSource = "detected";
        report.dnsServers.put("192.168.0.1", true);
        report.devices.addAll(Arrays.asList(devices));
        return report;
    }

    private static void assertJson(String name, StatusReport report) {
        Assert.assertEquals(TestData.read("status/" + name), report.toJson() + "\n");
    }

    @Test
    public void testSeveralDevices() {
        assertJson("ok-java.json", createReport(createPhone(), createEmulator()));
    }

    @Test
    public void testProblems() {
        StatusReport.Device notInstalled = new StatusReport.Device("not-installed", "device");
        notInstalled.dumpsysPackage = "Unable to find package: com.genymobile.gnirehtet\n";
        notInstalled.reverseList = "\r\n";
        notInstalled.ipAddr = TestData.read("adb/ip-addr-emulator-no-vpn.txt");
        StatusReport report = createReport(notInstalled, new StatusReport.Device("disconnected", "device"),
                new StatusReport.Device("R58M00000AB", "unauthorized"), new StatusReport.Device("emulator-5554", "offline"),
                new StatusReport.Device("missing", "not_found"));
        report.relayListening = false;
        report.dnsSource = "default";
        report.dnsServers.clear();
        assertJson("problems-java.json", report);
    }

    @Test
    public void testAdbNotFound() {
        StatusReport report = createReport();
        report.adb = null;
        report.adbVersion = null;
        report.adbError = "adb not found: conexi\u00f3n \"\t\ud83d\ude00";
        assertJson("no-adb-java.json", report);
    }

    @Test
    public void testGlobalResult() {
        Assert.assertTrue(createReport(createPhone(), createEmulator()).isOk());
        Assert.assertFalse(createReport().isOk());
        Assert.assertFalse(createReport(createPhone(), new StatusReport.Device("other", "unauthorized")).isOk());

        StatusReport report = createReport(createPhone());
        report.relayListening = false;
        Assert.assertFalse(report.isOk());
        // the tunnel does not target the relay server
        report = createReport(createPhone());
        report.relayPort = 31417;
        Assert.assertFalse(report.isOk());
        report = createReport(createPhone());
        report.requiredVersionCode = 16;
        Assert.assertFalse(report.isOk());
    }
}
