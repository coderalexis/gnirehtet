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

import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Report of the command {@code status --json}.
 * <p>
 * The format is documented in {@code DEVELOP.md}. It is the same for the Rust version, so they must be changed together. If a field is
 * removed, or if its meaning changes, then {@code SCHEMA} must be incremented (but not if a field is added).
 */
@SuppressWarnings("checkstyle:VisibilityModifier")
final class StatusReport {

    private static final int SCHEMA = 1;

    int requiredVersionCode;

    // adb: the fields are null if it is not found
    AdbFinder.Adb adb;
    Status.AdbVersion adbVersion;
    String adbError;

    int relayPort;
    boolean relayListening;

    String dnsSource;
    // indicate for each DNS server whether it answers
    final Map<String, Boolean> dnsServers = new LinkedHashMap<>();

    final List<Device> devices = new ArrayList<>();

    static final class Device {
        private final String serial;
        private final String state;

        // outputs of the commands executed on the device: null if they failed, or if the state does not allow to execute them
        String dumpsysPackage;
        String reverseList;
        String ipAddr;
        String dumpsysConnectivity;

        Device(String serial, String state) {
            this.serial = serial;
            this.state = state;
        }

        private Integer getVersionCode() {
            String versionCode = dumpsysPackage == null ? null : Status.parseVersionCode(dumpsysPackage);
            try {
                return versionCode == null ? null : Integer.valueOf(versionCode);
            } catch (NumberFormatException e) {
                return null;
            }
        }

        private Integer getTunnelPort() {
            int port = reverseList == null ? -1 : Status.parseReversePort(reverseList);
            return port == -1 ? null : port;
        }

        private Status.Vpn getVpn() {
            return ipAddr == null ? null : Status.parseVpn(ipAddr);
        }
    }

    // Indicate whether every link of the chain works for a device, except the relay server.
    private boolean isDeviceOk(Device device) {
        Integer versionCode = device.getVersionCode();
        Integer tunnelPort = device.getTunnelPort();
        return versionCode != null && versionCode == requiredVersionCode && tunnelPort != null && tunnelPort == relayPort
                && device.getVpn() != null;
    }

    boolean isOk() {
        return relayListening && !devices.isEmpty() && devices.stream().allMatch(this::isDeviceOk);
    }

    String toJson() {
        Map<String, Object> root = new LinkedHashMap<>();
        root.put("schema", SCHEMA);
        root.put("relay_type", "java");
        root.put("ok", isOk());

        Map<String, Object> adbObject = new LinkedHashMap<>();
        adbObject.put("found", adb != null);
        adbObject.put("path", adb == null ? null : adb.path().toString());
        adbObject.put("source", adb == null ? null : adb.source().getId());
        adbObject.put("version", adbVersion == null ? null : adbVersion.version());
        adbObject.put("platform_tools_version", adbVersion == null ? null : adbVersion.platformTools());
        adbObject.put("error", adbError);
        root.put("adb", adbObject);

        Map<String, Object> relay = new LinkedHashMap<>();
        relay.put("port", relayPort);
        relay.put("listening", relayListening);
        root.put("relay", relay);

        root.put("required_apk_version_code", requiredVersionCode);

        List<Object> servers = new ArrayList<>();
        for (Map.Entry<String, Boolean> entry : dnsServers.entrySet()) {
            Map<String, Object> server = new LinkedHashMap<>();
            server.put("address", entry.getKey());
            server.put("answers", entry.getValue());
            servers.add(server);
        }
        Map<String, Object> dns = new LinkedHashMap<>();
        dns.put("source", dnsSource);
        dns.put("servers", servers);
        root.put("dns", dns);

        Map<String, Object> ipv6 = new LinkedHashMap<>();
        ipv6.put("supported", false);
        ipv6.put("connectivity", null);
        ipv6.put("error", "IPv6 requires the Rust relay");
        root.put("ipv6", ipv6);

        List<Object> deviceObjects = new ArrayList<>();
        for (Device device : devices) {
            deviceObjects.add(toObject(device));
        }
        root.put("devices", deviceObjects);
        return Json.write(root);
    }

    private Map<String, Object> toObject(Device device) {
        Map<String, Object> apk = null;
        if (device.dumpsysPackage != null) {
            Integer versionCode = device.getVersionCode();
            apk = new LinkedHashMap<>();
            apk.put("installed", versionCode != null);
            apk.put("version_code", versionCode);
            apk.put("compatible", versionCode != null && versionCode == requiredVersionCode);
        }

        Map<String, Object> tunnel = null;
        if (device.reverseList != null) {
            Integer port = device.getTunnelPort();
            tunnel = new LinkedHashMap<>();
            tunnel.put("present", port != null);
            tunnel.put("port", port);
        }

        Map<String, Object> vpnObject = null;
        if (device.ipAddr != null) {
            Status.Vpn vpn = device.getVpn();
            List<String> families = vpn == null ? Collections.emptyList() : vpn.ipv6() ? List.of("ipv4", "ipv6") : List.of("ipv4");
            vpnObject = new LinkedHashMap<>();
            vpnObject.put("active", vpn != null);
            vpnObject.put("families", families);
            vpnObject.put("dns", vpn == null || device.dumpsysConnectivity == null ? null
                    : Status.parseDnsServers(device.dumpsysConnectivity, vpn.interfaceName()));
        }

        Map<String, Object> object = new LinkedHashMap<>();
        object.put("serial", device.serial);
        object.put("state", device.state);
        object.put("ok", isDeviceOk(device));
        object.put("apk", apk);
        object.put("tunnel", tunnel);
        object.put("vpn", vpnObject);
        return object;
    }
}
