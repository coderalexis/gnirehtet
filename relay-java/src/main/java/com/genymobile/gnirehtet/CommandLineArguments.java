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
 * Simple specific command-line arguments parser.
 */
@SuppressWarnings("checkstyle:MagicNumber")
public class CommandLineArguments {

    public static final int PARAM_NONE = 0;
    public static final int PARAM_SERIAL = 1;
    public static final int PARAM_DNS_SERVER = 1 << 1;
    public static final int PARAM_ROUTES = 1 << 2;
    public static final int PARAM_PORT = 1 << 3;
    public static final int PARAM_JSON = 1 << 4;
    public static final int PARAM_YES = 1 << 5;

    public static final int DEFAULT_PORT = 31416;
    private static final String ERROR_DUPLICATE_DNS = "Duplicate option: -d";
    private static final String ERROR_DUPLICATE_ROUTES = "Duplicate option: -r";
    private static final String ERROR_DUPLICATE_PORT = "Duplicate option: -p";
    private static final String ERROR_DUPLICATE_SERIAL = "Duplicate option: -s";
    private static final String ERROR_IPV6 = "IPv6 requires the Rust relay, the Java relay only supports IPv4: ";

    private int port;
    private String serial;
    private String dnsServers;
    private String routes;
    private boolean json;
    private boolean yes;

    public static CommandLineArguments parse(int acceptedParameters, String... args) {
        CommandLineArguments arguments = new CommandLineArguments();
        for (int i = 0; i < args.length; ++i) {
            String arg = args[i];
            if ((acceptedParameters & PARAM_DNS_SERVER) != 0 && "-d".equals(arg)) {
                if (arguments.dnsServers != null) {
                    throw new IllegalArgumentException(ERROR_DUPLICATE_DNS);
                }
                if (i == args.length - 1) {
                    throw new IllegalArgumentException("Missing parameter for -d");
                }
                checkDnsServers(args[i + 1]);
                arguments.dnsServers = args[i + 1];
                ++i; // consume the -d parameter
            } else if ((acceptedParameters & PARAM_ROUTES) != 0 && "-r".equals(arg)) {
                if (arguments.routes != null) {
                    throw new IllegalArgumentException(ERROR_DUPLICATE_ROUTES);
                }
                if (i == args.length - 1) {
                    throw new IllegalArgumentException("Missing parameter for -r");
                }
                checkIPv4("-r " + args[i + 1], args[i + 1]);
                Routes.check(args[i + 1]);
                arguments.routes = args[i + 1];
                ++i; // consume the -r parameter
            } else if ((acceptedParameters & PARAM_PORT) != 0 && "-p".equals(arg)) {
                if (arguments.port != 0) {
                    throw new IllegalArgumentException(ERROR_DUPLICATE_PORT);
                }
                if (i == args.length - 1) {
                    throw new IllegalArgumentException("Missing parameter for -p");
                }
                try {
                    arguments.port = Integer.parseInt(args[i + 1]);
                } catch (NumberFormatException e) {
                    throw new IllegalArgumentException("Invalid port: " + args[i + 1], e);
                }
                if (arguments.port <= 0 || arguments.port >= 65536) {
                    throw new IllegalArgumentException("Invalid port: " + arguments.port);
                }
                ++i;
            } else if ((acceptedParameters & PARAM_ROUTES) != 0 && ("-6".equals(arg) || "--ipv6".equals(arg))) {
                // this option only exists in the Rust relay, do not silently ignore it
                throw new IllegalArgumentException(ERROR_IPV6 + arg);
            } else if ((acceptedParameters & PARAM_JSON) != 0 && "--json".equals(arg)) {
                arguments.json = true;
            } else if ((acceptedParameters & PARAM_YES) != 0 && ("-y".equals(arg) || "--yes".equals(arg))) {
                arguments.yes = true;
            } else if ((acceptedParameters & PARAM_SERIAL) != 0 && "-s".equals(arg)) {
                // same as passing the serial without "-s", but with the same syntax as adb
                if (arguments.serial != null) {
                    throw new IllegalArgumentException(ERROR_DUPLICATE_SERIAL);
                }
                if (i == args.length - 1) {
                    throw new IllegalArgumentException("Missing parameter for -s");
                }
                arguments.serial = args[i + 1];
                ++i; // consume the -s parameter
            } else if (arg.startsWith("-")) {
                // do not consider it as a serial
                throw new IllegalArgumentException("Unexpected option: \"" + arg + "\"");
            } else if ((acceptedParameters & PARAM_SERIAL) != 0 && arguments.serial == null) {
                arguments.serial = arg;
            } else {
                throw new IllegalArgumentException("Unexpected argument: \"" + arg + "\"");
            }
        }
        if (arguments.port == 0) {
            arguments.port = DEFAULT_PORT;
        }
        return arguments;
    }

    // Reject the options containing an IPv6 address: the application would send IPv6 packets, which are not supported.
    private static void checkIPv4(String option, String addresses) {
        if (addresses.indexOf(':') != -1) {
            throw new IllegalArgumentException(ERROR_IPV6 + option);
        }
    }

    // Everything that Android would refuse is an error, because it would not be reported on this computer: the client would just not start.
    private static void checkDnsServers(String dnsServers) {
        for (String dnsServer : dnsServers.split(",", -1)) {
            if (SystemDns.isIpv6(dnsServer)) {
                throw new IllegalArgumentException(ERROR_IPV6 + "-d " + dnsServers);
            }
            Inet4Address address = SystemDns.parseIpv4(dnsServer);
            if (address == null) {
                throw new IllegalArgumentException("Invalid DNS server: \"" + dnsServer + "\" (expected an IP address)");
            }
            if (address.isLoopbackAddress() || address.isAnyLocalAddress()) {
                throw new IllegalArgumentException("Invalid DNS server: \"" + dnsServer
                        + "\" (it would designate the device itself, use 10.0.2.2 for this computer)");
            }
        }
    }

    public String getSerial() {
        return serial;
    }

    public String getDnsServers() {
        return dnsServers;
    }

    public String getRoutes() {
        return routes;
    }

    public int getPort() {
        return port;
    }

    public boolean isJson() {
        return json;
    }

    public boolean isYes() {
        return yes;
    }
}
