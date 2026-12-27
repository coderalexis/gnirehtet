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

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Helpers for the {@code status} command.
 */
@SuppressWarnings("checkstyle:MagicNumber")
public final class Status {

    private static final int TIMEOUT_MS = 2000;
    private static final int DNS_PORT = 53;
    private static final int QUERY_ID = 0x6772;

    private static final Pattern VERSION_CODE_PATTERN = Pattern.compile("^    versionCode=(\\p{Digit}+)", Pattern.MULTILINE);
    private static final Pattern REVERSE_PORT_PATTERN = Pattern.compile("\\slocalabstract:gnirehtet\\s+tcp:(\\p{Digit}+)\\s*$",
            Pattern.MULTILINE);

    // state of a device which is usable via adb
    public static final String DEVICE_READY = "device";
    private static final String DEVICE_NO_PERMISSIONS = "no permissions";

    private static final Pattern ADB_VERSION_PATTERN = Pattern.compile("^Android Debug Bridge version (\\S+)", Pattern.MULTILINE);
    private static final Pattern PLATFORM_TOOLS_VERSION_PATTERN = Pattern.compile("^Version (\\S+)", Pattern.MULTILINE);

    /**
     * A device listed by adb.
     *
     * @param serial the serial
     * @param state  {@code device}, {@code unauthorized}, {@code offline}, {@code no permissions}...
     */
    public record Device(String serial, String state) {
    }

    /**
     * Version of adb.
     *
     * @param version       like {@code 1.0.41}
     * @param platformTools like {@code 36.0.2-14143358}, or {@code null} (it is not printed by the old versions)
     */
    public record AdbVersion(String version, String platformTools) {
    }

    /**
     * The VPN started by the client.
     *
     * @param interfaceName the network interface
     * @param ipv6          {@code true} if IPv6 is enabled
     */
    public record Vpn(String interfaceName, boolean ipv6) {
    }

    private Status() {
        // not instantiable
    }

    // Build a DNS query for the "A" records of "example.com".
    static byte[] buildDnsQuery() {
        byte[] query = new byte[29];
        query[0] = (byte) (QUERY_ID >> 8);
        query[1] = (byte) QUERY_ID;
        query[2] = 0x01; // flags: recursion desired
        query[5] = 1; // 1 question, no other records
        int i = 12;
        for (String label : new String[] {"example", "com"}) {
            byte[] raw = label.getBytes(StandardCharsets.US_ASCII);
            query[i++] = (byte) raw.length;
            System.arraycopy(raw, 0, query, i, raw.length);
            i += raw.length;
        }
        i++; // end of the name (0)
        query[i + 1] = 1; // type A
        query[i + 3] = 1; // class IN
        return query;
    }

    // Indicate whether the datagram is a response to our query (whatever its result is).
    static boolean isDnsResponse(byte[] datagram, int length) {
        return length >= 12
                && datagram[0] == (byte) (QUERY_ID >> 8)
                && datagram[1] == (byte) QUERY_ID
                && (datagram[2] & 0x80) != 0; // QR bit
    }

    /**
     * Send a DNS query to the server, and return whether it answered.
     *
     * @param server the DNS server
     * @return {@code true} if the server answered
     */
    public static boolean dnsServerAnswers(Inet4Address server) {
        try (DatagramSocket socket = new DatagramSocket()) {
            socket.setSoTimeout(TIMEOUT_MS);
            byte[] query = buildDnsQuery();
            socket.send(new DatagramPacket(query, query.length, server, DNS_PORT));
            byte[] buffer = new byte[512];
            DatagramPacket response = new DatagramPacket(buffer, buffer.length);
            socket.receive(response);
            return isDnsResponse(buffer, response.getLength());
        } catch (SocketTimeoutException e) {
            return false;
        } catch (IOException e) {
            return false;
        }
    }

    /**
     * Indicate whether something (supposedly the relay server) listens on the local port.
     *
     * @param port the local port
     * @return {@code true} if a connection to the port is accepted
     */
    public static boolean isListening(int port) {
        try (Socket socket = new Socket()) {
            socket.connect(new InetSocketAddress(InetAddress.getLoopbackAddress(), port), TIMEOUT_MS);
            return true;
        } catch (IOException e) {
            return false;
        }
    }

    /**
     * Find the local TCP port of the "adb reverse" tunnel in the output of {@code adb reverse --list}.
     *
     * @param reverseList the output of {@code adb reverse --list}
     * @return the port, or {@code -1} if the tunnel is not set up
     */
    public static int parseReversePort(String reverseList) {
        Matcher matcher = REVERSE_PORT_PATTERN.matcher(reverseList);
        if (matcher.find()) {
            try {
                return Integer.parseInt(matcher.group(1));
            } catch (NumberFormatException e) {
                return -1;
            }
        }
        return -1;
    }

    /**
     * Find the version code of the client in the output of {@code dumpsys package}.
     *
     * @param dumpsys the output of {@code dumpsys package}
     * @return the version code, or {@code null} if the client is not installed
     */
    public static String parseVersionCode(String dumpsys) {
        Matcher matcher = VERSION_CODE_PATTERN.matcher(dumpsys);
        return matcher.find() ? matcher.group(1) : null;
    }

    /**
     * Parse the output of {@code adb devices}, or the list of devices sent by the adb server.
     * <p>
     * Each line contains the serial and the state, separated by a tab. Any other line is ignored.
     *
     * @param output the list of devices
     * @return the devices
     */
    public static List<Device> parseDevices(String output) {
        List<Device> devices = new ArrayList<>();
        for (String line : output.split("\n")) {
            int tab = line.indexOf('\t');
            if (tab != -1) {
                String state = line.substring(tab + 1).trim();
                if (state.startsWith(DEVICE_NO_PERMISSIONS)) {
                    // it is followed by an explanation
                    state = DEVICE_NO_PERMISSIONS;
                }
                devices.add(new Device(line.substring(0, tab).trim(), state));
            }
        }
        return devices;
    }

    /**
     * Indicate whether the device has not been unlocked since its boot.
     *
     * @param state the output of {@code am get-started-user-state}
     * @return {@code true} if no application can be started yet
     */
    public static boolean isUserLocked(String state) {
        return List.of("BOOTING", "RUNNING_LOCKED", "RUNNING_UNLOCKING").contains(state.trim());
    }

    /**
     * Parse the output of {@code adb version}.
     *
     * @param output the output
     * @return the version, or {@code null} if it is not found
     */
    public static AdbVersion parseAdbVersion(String output) {
        Matcher version = ADB_VERSION_PATTERN.matcher(output);
        if (!version.find()) {
            return null;
        }
        Matcher platformTools = PLATFORM_TOOLS_VERSION_PATTERN.matcher(output);
        return new AdbVersion(version.group(1), platformTools.find() ? platformTools.group(1) : null);
    }

    /**
     * Find the interface of the VPN in the output of {@code ip addr}.
     *
     * @param ipAddr the output of {@code ip addr}
     * @return the VPN, or {@code null} if it is not active
     */
    public static Vpn parseVpn(String ipAddr) {
        String current = "";
        Vpn vpn = null;
        for (String line : ipAddr.split("\\r?\\n")) {
            if (line.isEmpty()) {
                continue;
            }
            if (!Character.isWhitespace(line.charAt(0))) {
                // "20: tun0: <POINTOPOINT,UP,LOWER_UP> mtu 16384 ..."
                String[] parts = line.split(":", 3);
                current = parts.length > 1 ? parts[1].trim() : "";
                continue;
            }
            String[] tokens = line.trim().split("\\s+");
            if (tokens.length < 2) {
                continue;
            }
            if ("inet".equals(tokens[0]) && "10.0.0.2/32".equals(tokens[1]) && current.startsWith("tun")) {
                vpn = new Vpn(current, false);
            } else if ("inet6".equals(tokens[0]) && "fd00::2/128".equals(tokens[1]) && vpn != null && vpn.interfaceName().equals(current)) {
                vpn = new Vpn(current, true);
            }
        }
        return vpn;
    }

    /**
     * Find the DNS servers of an interface in the output of {@code dumpsys connectivity}.
     * <p>
     * This output is not intended to be parsed, so they may not be found on some versions of Android.
     *
     * @param dumpsys       the output of {@code dumpsys connectivity}
     * @param interfaceName the name of the interface
     * @return the DNS servers, or {@code null} if they are not found
     */
    public static List<String> parseDnsServers(String dumpsys, String interfaceName) {
        Pattern pattern = Pattern.compile("InterfaceName: " + Pattern.quote(interfaceName)
                + "\\s(?:(?!InterfaceName: ).)*?DnsAddresses: \\[([^\\]\\n]*)\\]");
        Matcher matcher = pattern.matcher(dumpsys);
        if (!matcher.find()) {
            return null;
        }
        List<String> servers = new ArrayList<>();
        for (String address : matcher.group(1).split("[,\\s]+")) {
            // an address is written "/8.8.8.8" by most of the versions
            String server = address.startsWith("/") ? address.substring(1) : address;
            if (SystemDns.parseIpv4(server) != null || SystemDns.isIpv6(server)) {
                servers.add(server);
            }
        }
        return servers;
    }
}
