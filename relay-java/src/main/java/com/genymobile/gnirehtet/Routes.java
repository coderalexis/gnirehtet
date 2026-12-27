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

import java.net.Inet4Address;

/**
 * Check the routes sent to the client.
 */
public final class Routes {

    private static final int MAX_PREFIX_LENGTH = 32;

    private Routes() {
        // not instantiable
    }

    /**
     * Check a list of IPv4 routes separated by commas: every route is an address, optionally followed by a prefix length.
     * <p>
     * Everything that Android would refuse is an error, because it would not be reported on this computer: the client would just not
     * start.
     *
     * @param routes the routes
     * @throws IllegalArgumentException if at least one route is invalid
     */
    public static void check(String routes) {
        for (String route : routes.split(",", -1)) {
            checkRoute(route);
        }
    }

    private static void checkRoute(String route) {
        int slashIndex = route.indexOf('/');
        Inet4Address address = SystemDns.parseIpv4(slashIndex == -1 ? route : route.substring(0, slashIndex));
        if (address == null) {
            throw new IllegalArgumentException("Invalid address in route: \"" + route + "\"");
        }
        int prefixLength = slashIndex == -1 ? MAX_PREFIX_LENGTH : parsePrefixLength(route.substring(slashIndex + 1));
        if (prefixLength == -1) {
            throw new IllegalArgumentException("Invalid prefix length in route: \"" + route + "\" (expected 0 to " + MAX_PREFIX_LENGTH + ")");
        }
        if (address.isLoopbackAddress()) {
            throw new IllegalArgumentException("Invalid route: \"" + route + "\" (the loopback interface cannot be redirected)");
        }
        String network = mask(address, prefixLength);
        if (!network.equals(address.getHostAddress())) {
            throw new IllegalArgumentException("Invalid route: \"" + route + "\" (expected " + network + "/" + prefixLength + ")");
        }
    }

    // Return -1 if the prefix length is invalid.
    private static int parsePrefixLength(String value) {
        if (!value.matches("\\+?\\d+")) {
            // parseInt() also accepts the digits of other alphabets
            return -1;
        }
        try {
            int prefixLength = Integer.parseInt(value);
            return prefixLength >= 0 && prefixLength <= MAX_PREFIX_LENGTH ? prefixLength : -1;
        } catch (NumberFormatException e) {
            return -1;
        }
    }

    // Return the address of the network containing the address.
    @SuppressWarnings("checkstyle:MagicNumber")
    private static String mask(Inet4Address address, int prefixLength) {
        byte[] raw = address.getAddress();
        int[] parts = new int[raw.length];
        for (int i = 0; i < raw.length; ++i) {
            int bits = Math.max(0, Math.min(8, prefixLength - 8 * i));
            parts[i] = raw[i] & 0xff & 0xff << 8 - bits;
        }
        return parts[0] + "." + parts[1] + "." + parts[2] + "." + parts[3];
    }
}
