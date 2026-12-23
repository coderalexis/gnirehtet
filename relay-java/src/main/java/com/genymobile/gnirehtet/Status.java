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
}
