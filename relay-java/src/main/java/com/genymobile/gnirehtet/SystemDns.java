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

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Detect the DNS servers used by this computer.
 * <p>
 * The DNS requests of the device are sent from this computer, so its own DNS servers are the ones which are the most likely to be reachable
 * (a public DNS server may be blocked on some networks).
 */
public final class SystemDns {

    private static final int MAX_SERVERS = 3;

    // On systems using systemd-resolved, /etc/resolv.conf only contains a local stub resolver (127.0.0.53), the actual servers are listed
    // in a separate file.
    private static final String[] RESOLV_CONF_FILES = {"/etc/resolv.conf", "/run/systemd/resolve/resolv.conf"};

    // Reliable, but it takes several seconds: only used if the output of ipconfig could not be parsed.
    // Only consider the network interfaces which are up and have a default gateway.
    private static final String POWERSHELL_SCRIPT = "Get-NetIPConfiguration | "
            + "Where-Object { $_.IPv4DefaultGateway -ne $null -and $_.NetAdapter.Status -eq 'Up' } | "
            + "ForEach-Object { $_.DNSServer } | "
            + "Where-Object { $_.AddressFamily -eq 2 } | "
            + "ForEach-Object { $_.ServerAddresses }";

    private SystemDns() {
        // not instantiable
    }

    /**
     * Return the IPv4 DNS servers of this computer usable by the device (possibly none).
     *
     * @return the DNS servers
     */
    public static List<Inet4Address> getServers() {
        List<Inet4Address> servers = new ArrayList<>();
        for (Inet4Address server : readServers()) {
            if (isUsable(server) && !servers.contains(server)) {
                servers.add(server);
                if (servers.size() == MAX_SERVERS) {
                    break;
                }
            }
        }
        return servers;
    }

    /**
     * Join the addresses in the format expected by the client.
     *
     * @param addresses the addresses
     * @return the addresses separated by commas
     */
    public static String join(List<Inet4Address> addresses) {
        StringBuilder builder = new StringBuilder();
        for (Inet4Address address : addresses) {
            if (builder.length() > 0) {
                builder.append(',');
            }
            builder.append(address.getHostAddress());
        }
        return builder.toString();
    }

    // A loopback address would designate the device itself, not this computer.
    static boolean isUsable(Inet4Address server) {
        return !server.isLoopbackAddress() && !server.isAnyLocalAddress() && !"255.255.255.255".equals(server.getHostAddress());
    }

    /**
     * Parse an IPv4 address in dotted-decimal notation (without any name resolution).
     *
     * @param value the string to parse
     * @return the address, or {@code null} if the string is not an IPv4 address
     */
    @SuppressWarnings("checkstyle:MagicNumber")
    public static Inet4Address parseIpv4(String value) {
        String[] parts = value.split("\\.", -1);
        if (parts.length != 4) {
            return null;
        }
        byte[] raw = new byte[4];
        for (int i = 0; i < 4; ++i) {
            // no leading zero: the other programs do not all agree on its meaning (it may be an octal number)
            if (!parts[i].matches("0|[1-9]\\d{0,2}")) {
                return null;
            }
            int part = Integer.parseInt(parts[i]);
            if (part > 255) {
                return null;
            }
            raw[i] = (byte) part;
        }
        try {
            return (Inet4Address) InetAddress.getByAddress(raw);
        } catch (UnknownHostException e) {
            return null;
        }
    }

    // Parse the IPv4 addresses of the "nameserver" lines of a resolv.conf file.
    static List<Inet4Address> parseResolvConf(String content) {
        List<Inet4Address> servers = new ArrayList<>();
        for (String line : content.split("\\r?\\n")) {
            String[] tokens = line.trim().split("\\s+");
            if (tokens.length >= 2 && "nameserver".equals(tokens[0])) {
                Inet4Address server = parseIpv4(tokens[1]);
                if (server != null) {
                    servers.add(server);
                }
            }
        }
        return servers;
    }

    /**
     * Parse the DNS servers from the output of {@code ipconfig /all} (Windows).
     * <p>
     * The labels are localized, but they always contain "DNS" ("DNS Servers", "Servidores DNS", "DNS-Server"...). A server is either on
     * the same line, after the colon, or alone on one of the following lines.
     */
    static List<Inet4Address> parseIpconfig(String content) {
        List<Inet4Address> servers = new ArrayList<>();
        boolean inDnsList = false;
        for (String line : content.split("\\r?\\n")) {
            // a field is written "Label . . . : value" (an IPv6 address also contains colons)
            int separator = line.indexOf(" :");
            if (separator != -1) {
                inDnsList = line.substring(0, separator).contains("DNS");
                if (inDnsList) {
                    Inet4Address server = parseIpv4(line.substring(separator + 2).trim());
                    if (server != null) {
                        servers.add(server);
                    }
                }
            } else if (inDnsList) {
                // a continuation line
                String value = line.trim();
                Inet4Address server = parseIpv4(value);
                if (server != null) {
                    servers.add(server);
                } else if (!isIpv6(value)) {
                    // not a server anymore
                    inDnsList = false;
                }
            }
        }
        return servers;
    }

    // Indicate whether the value looks like an IPv6 address (possibly with a zone, like fe80::1%12).
    static boolean isIpv6(String value) {
        return value.matches("[0-9a-fA-F:.]*:[0-9a-fA-F:.]*(%\\S+)?") && value.indexOf(':') != value.lastIndexOf(':');
    }

    // Parse a list of IPv4 addresses, one per line (ignore anything else).
    static List<Inet4Address> parseAddressLines(String content) {
        List<Inet4Address> servers = new ArrayList<>();
        for (String line : content.split("\\r?\\n")) {
            Inet4Address server = parseIpv4(line.trim());
            if (server != null) {
                servers.add(server);
            }
        }
        return servers;
    }

    private static boolean isWindows() {
        return System.getProperty("os.name", "").toLowerCase(Locale.ROOT).startsWith("windows");
    }

    private static List<Inet4Address> readServers() {
        if (isWindows()) {
            return readWindowsServers();
        }
        List<Inet4Address> servers = new ArrayList<>();
        for (String file : RESOLV_CONF_FILES) {
            try {
                Path path = Paths.get(file);
                if (Files.isReadable(path)) {
                    servers.addAll(parseResolvConf(new String(Files.readAllBytes(path), StandardCharsets.UTF_8)));
                }
            } catch (IOException | RuntimeException e) {
                // ignore this file
            }
        }
        return servers;
    }

    private static List<Inet4Address> readWindowsServers() {
        // ipconfig is fast, but its output is localized, so it is parsed with a heuristic
        List<Inet4Address> servers = parseIpconfig(execute("ipconfig", "/all"));
        for (Inet4Address server : servers) {
            if (isUsable(server)) {
                return servers;
            }
        }
        return parseAddressLines(execute("powershell", "-NoProfile", "-NonInteractive", "-Command", POWERSHELL_SCRIPT));
    }

    // Execute a command and return what it printed on its standard output (or an empty string on error).
    private static String execute(String... command) {
        try {
            ProcessBuilder processBuilder = new ProcessBuilder(command);
            processBuilder.redirectError(ProcessBuilder.Redirect.DISCARD);
            Process process = processBuilder.start();
            process.getOutputStream().close();
            String output = readAll(process.getInputStream());
            process.waitFor();
            return output;
        } catch (IOException e) {
            return "";
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return "";
        }
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    static String readAll(InputStream inputStream) throws IOException {
        ByteArrayOutputStream result = new ByteArrayOutputStream();
        byte[] buffer = new byte[4096];
        int r;
        while ((r = inputStream.read(buffer)) != -1) {
            result.write(buffer, 0, r);
        }
        return new String(result.toByteArray(), StandardCharsets.UTF_8);
    }
}
