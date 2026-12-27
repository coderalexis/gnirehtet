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

import com.genymobile.gnirehtet.relay.CommandExecutionException;
import com.genymobile.gnirehtet.relay.Log;
import com.genymobile.gnirehtet.relay.Relay;

import java.io.IOException;
import java.net.Inet4Address;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.TimeUnit;

public final class Main {
    private static final String TAG = "Gnirehtet";
    private static final String NL = System.lineSeparator();
    private static final String REQUIRED_APK_VERSION_CODE = "15";

    // exit codes (same values as the Rust version)
    private static final int EXIT_UNKNOWN_COMMAND = 1;
    private static final int EXIT_INVALID_ARGUMENTS = 2;
    private static final int EXIT_EXECUTION_ERROR = 3;

    private static final int BOOT_TIMEOUT_MS = 180000;
    private static final int BOOT_POLL_INTERVAL_MS = 1000;
    private static final int LOCKED_POLL_INTERVAL_MS = 3000;
    // far more than the time necessary to start the VPN, once the user has accepted it
    private static final int VPN_CHECK_DELAY_MS = 10000;

    private Main() {
        // not instantiable
    }

    private static String getApkPath() {
        String apk = System.getenv("GNIREHTET_APK");
        return apk != null ? apk : "gnirehtet.apk";
    }

    enum Command {
        INSTALL("install", CommandLineArguments.PARAM_SERIAL) {
            @Override
            String getDescription() {
                return "Install the client on the Android device and exit.\n"
                        + "If several devices are connected via adb, then serial must be\n"
                        + "specified.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdInstall(args.getSerial());
            }
        },
        UNINSTALL("uninstall", CommandLineArguments.PARAM_SERIAL) {
            @Override
            String getDescription() {
                return "Uninstall the client from the Android device and exit.\n"
                        + "If several devices are connected via adb, then serial must be\n"
                        + "specified.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdUninstall(args.getSerial());
            }
        },
        REINSTALL("reinstall", CommandLineArguments.PARAM_SERIAL) {
            @Override
            String getDescription() {
                return "Uninstall then install.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdReinstall(args.getSerial());
            }
        },
        RUN("run", CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_DNS_SERVER | CommandLineArguments.PARAM_ROUTES
                | CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Enable reverse tethering for exactly one device:\n"
                        + "  - install the client if necessary;\n"
                        + "  - start the client;\n"
                        + "  - start the relay server;\n"
                        + "  - set up the tunnel again whenever the device is plugged back;\n"
                        + "  - on Ctrl+C, stop both the relay server and the client.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdRun(args.getSerial(), args.getDnsServers(), args.getRoutes(), args.getPort());
            }
        },
        AUTORUN("autorun", CommandLineArguments.PARAM_DNS_SERVER | CommandLineArguments.PARAM_ROUTES | CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Enable reverse tethering for all devices:\n"
                        + "  - monitor devices and start clients (autostart);\n"
                        + "  - start the relay server.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdAutorun(args.getDnsServers(), args.getRoutes(), args.getPort());
            }
        },
        START("start", CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_DNS_SERVER | CommandLineArguments.PARAM_ROUTES
                | CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Start a client on the Android device and exit.\n"
                        + "If several devices are connected via adb, then serial must be\n"
                        + "specified.\n"
                        + "If -d is given, then make the Android device use the specified\n"
                        + "DNS server(s). Otherwise, use the DNS servers of this computer\n"
                        + "(or 8.8.8.8, Google public DNS, if they cannot be detected).\n"
                        + "If -r is given, then only reverse tether the specified routes.\n"
                        + "If -p is given, then make the relay server listen on the specified\n"
                        + "port. Otherwise, use port 31416.\n"
                        + "Otherwise, use 0.0.0.0/0 (redirect the whole IPv4 traffic).\n"
                        + "If the client is already started, then do nothing, and ignore\n"
                        + "the other parameters.\n"
                        + "10.0.2.2 is mapped to the host 'localhost'.\n"
                        + "Only IPv4 is supported: IPv6 requires the Rust relay.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdStart(args.getSerial(), args.getDnsServers(), args.getRoutes(), args.getPort());
            }
        },
        AUTOSTART("autostart", CommandLineArguments.PARAM_DNS_SERVER | CommandLineArguments.PARAM_ROUTES | CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Listen for device connexions and start a client on every detected\n"
                        + "device.\n"
                        + "Accept the same parameters as the start command (excluding the\n"
                        + "serial, which will be taken from the detected device).";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdAutostart(args.getDnsServers(), args.getRoutes(), args.getPort());
            }
        },
        STOP("stop", CommandLineArguments.PARAM_SERIAL) {
            @Override
            String getDescription() {
                return "Stop the client on the Android device and exit.\n"
                        + "If several devices are connected via adb, then serial must be\n"
                        + "specified.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdStop(args.getSerial());
            }
        },
        RESTART("restart", CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_DNS_SERVER | CommandLineArguments.PARAM_ROUTES
                | CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Stop then start.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdRestart(args.getSerial(), args.getDnsServers(), args.getRoutes(), args.getPort());
            }
        },
        TUNNEL("tunnel", CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Set up the 'adb reverse' tunnel.\n"
                        + "If a device is unplugged then plugged back while gnirehtet is\n"
                        + "active, resetting the tunnel is sufficient to get the\n"
                        + "connection back.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdTunnel(args.getSerial(), args.getPort());
            }
        },
        RELAY("relay", CommandLineArguments.PARAM_PORT) {
            @Override
            String getDescription() {
                return "Start the relay server in the current terminal.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                cmdRelay(args.getPort());
            }
        },
        STATUS("status", CommandLineArguments.PARAM_SERIAL | CommandLineArguments.PARAM_DNS_SERVER | CommandLineArguments.PARAM_PORT
                | CommandLineArguments.PARAM_JSON) {
            @Override
            String getDescription() {
                return "Check every link of the chain (device, client, tunnel, relay\n"
                        + "server, VPN, DNS servers) and report what is wrong, then exit.\n"
                        + "If --json is given, then print a report intended to be parsed. It\n"
                        + "contains all the devices, unless the serial is specified.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                if (args.isJson()) {
                    cmdStatusJson(args.getSerial(), args.getDnsServers(), args.getPort());
                } else {
                    cmdStatus(args.getSerial(), args.getDnsServers(), args.getPort());
                }
            }
        },
        INSTALL_ADB("install-adb", CommandLineArguments.PARAM_YES) {
            @Override
            String getDescription() {
                return "Download adb from the official website (dl.google.com), and install\n"
                        + "it next to gnirehtet.\n"
                        + "This is never done automatically: the command describes what it\n"
                        + "will do and asks for a confirmation, unless -y (or --yes) is given.";
            }

            @Override
            void execute(CommandLineArguments args) throws Exception {
                AdbInstaller.install(args.isYes());
            }
        };

        private String command;
        private int acceptedParameters;

        Command(String command, int acceptedParameters) {
            this.command = command;
            this.acceptedParameters = acceptedParameters;
        }

        abstract String getDescription();

        abstract void execute(CommandLineArguments args) throws Exception;
    }

    private static void cmdInstall(String serial) throws InterruptedException, IOException, CommandExecutionException {
        Log.i(TAG, "Installing gnirehtet client...");
        execAdb(serial, "install", "-r", getApkPath());
    }

    private static void cmdUninstall(String serial) throws InterruptedException, IOException, CommandExecutionException {
        Log.i(TAG, "Uninstalling gnirehtet client...");
        execAdb(serial, "uninstall", "com.genymobile.gnirehtet");
    }

    private static void cmdReinstall(String serial) throws InterruptedException, IOException, CommandExecutionException {
        cmdUninstall(serial);
        cmdInstall(serial);
    }

    private static void cmdRun(String requestedSerial, String dnsServers, String routes, int port) throws IOException {
        // before registering the shutdown hook, which stops the client
        checkPortAvailable(port);

        // another device may be connected later: always use the same one until the end
        String serial = requestedSerial != null ? requestedSerial : getDefaultSerial();

        // start in parallel so that the relay server is ready when the client connects
        asyncStart(serial, dnsServers, routes, port);
        asyncKeepTunnel(serial, port);

        Runtime.getRuntime().addShutdownHook(new Thread(() -> {
            // executed on Ctrl+C
            try {
                cmdStop(serial);
            } catch (Exception e) {
                Log.e(TAG, "Cannot stop client", e);
            }
        }));

        cmdRelay(port);
    }

    private static void cmdAutorun(final String dnsServers, final String routes, int port) throws IOException {
        checkPortAvailable(port);

        new Thread(() -> {
            try {
                cmdAutostart(dnsServers, routes, port);
            } catch (Exception e) {
                Log.e(TAG, "Cannot auto start clients", e);
            }
        }).start();

        cmdRelay(port);
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    private static void cmdStart(String serial, String dnsServers, String routes, int port) throws InterruptedException, IOException,
            CommandExecutionException {
        if (mustInstallClient(serial)) {
            cmdInstall(serial);
            // wait a bit after the app is installed so that intent actions are correctly registered
            Thread.sleep(500); // ms
        }

        Log.i(TAG, "Starting client...");
        cmdTunnel(serial, port);

        if (dnsServers == null) {
            dnsServers = detectDnsServers();
        }

        List<String> cmd = new ArrayList<>();
        Collections.addAll(cmd, "shell", "am", "start", "-a", "com.genymobile.gnirehtet.START", "-n",
                "com.genymobile.gnirehtet/.GnirehtetActivity");
        if (dnsServers != null) {
            Collections.addAll(cmd, "--esa", "dnsServers", dnsServers);
        }
        if (routes != null) {
            Collections.addAll(cmd, "--esa", "routes", routes);
        }
        execAdb(serial, cmd);
    }

    private static void cmdAutostart(final String dnsServers, final String routes, int port) {
        StartingDevices startingDevices = new StartingDevices();
        AdbMonitor adbMonitor = new AdbMonitor((serial) -> {
            new Thread(() -> {
                boolean started = startingDevices.run(serial, () -> {
                    try {
                        waitUntilBooted(serial);
                        cmdStart(serial, dnsServers, routes, port);
                        return true;
                    } catch (Exception e) {
                        Log.e(TAG, "Cannot start client on device " + serial + ": " + e.getMessage());
                        return false;
                    }
                });
                if (started) {
                    checkVpn(serial);
                }
            }).start();
        });
        adbMonitor.monitor();
    }

    /**
     * Wait until the application can be started: a device is available via adb several seconds before the end of its boot.
     * <p>
     * In addition, if it is protected (by a PIN code for example), then no application can be started before the user unlocks it for the
     * first time.
     */
    private static void waitUntilBooted(String serial) throws InterruptedException, IOException, CommandExecutionException {
        long start = System.nanoTime();
        boolean waiting = false;
        // if the device is disconnected, then this is an error: it will be detected again
        while (!"1".equals(execOutput(createAdbCommand(serial, "shell", "getprop", "sys.boot_completed")).trim())) {
            if (!waiting) {
                Log.i(TAG, "Device " + serial + " is starting, waiting...");
                waiting = true;
            }
            if (System.nanoTime() - start > TimeUnit.MILLISECONDS.toNanos(BOOT_TIMEOUT_MS)) {
                Log.w(TAG, "Device " + serial + " is still starting, trying anyway");
                return;
            }
            Thread.sleep(BOOT_POLL_INTERVAL_MS);
        }

        waiting = false;
        // this command does not exist before Android 7, neither does this kind of protection
        while (Status.isUserLocked(adbOutput(serial, "shell", "am", "get-started-user-state", "0"))) {
            if (!waiting) {
                Log.i(TAG, "Device " + serial + " has been restarted: unlock it to start the client");
                waiting = true;
            }
            Thread.sleep(LOCKED_POLL_INTERVAL_MS);
        }
    }

    // Return the serial of the device used by adb by default, or null if there is no device yet. If there are several ones, this is an error.
    private static String getDefaultSerial() throws IOException {
        String output = adbOutput(null, "get-serialno").trim();
        if (!output.isEmpty() && !"unknown".equals(output)) {
            return output;
        }
        checkSingleDevice(Status.parseDevices(adbOutput(null, "devices")));
        return null;
    }

    static void checkSingleDevice(List<Status.Device> devices) throws IOException {
        if (devices.size() > 1) {
            throw new IOException("several devices are connected via adb, pass the serial of one of them: "
                    + String.join(", ", devices.stream().map(Status.Device::serial).toList()));
        }
    }

    // Fail before changing anything on the device if the relay server cannot be started.
    static void checkPortAvailable(int port) throws IOException {
        try (ServerSocket socket = new ServerSocket()) {
            socket.bind(new InetSocketAddress(Inet4Address.getLoopbackAddress(), port));
        } catch (IOException e) {
            throw new IOException("cannot listen on port " + port + " (is another relay server already started?): " + e.getMessage(), e);
        }
    }

    private static void cmdStop(String serial) throws InterruptedException, IOException, CommandExecutionException {
        Log.i(TAG, "Stopping client...");
        execAdb(serial, "shell", "am", "start", "-a", "com.genymobile.gnirehtet.STOP", "-n",
                "com.genymobile.gnirehtet/.GnirehtetActivity");
    }

    private static void cmdRestart(String serial, String dnsServers, String routes, int port) throws InterruptedException, IOException,
            CommandExecutionException {
        cmdStop(serial);
        cmdStart(serial, dnsServers, routes, port);
    }

    private static void cmdTunnel(String serial, int port) throws InterruptedException, IOException, CommandExecutionException {
        execAdb(serial, "reverse", "localabstract:gnirehtet", "tcp:" + port);
    }

    // Detect the DNS servers of this computer, in the format expected by the client.
    private static String detectDnsServers() {
        List<Inet4Address> servers = SystemDns.getServers();
        if (servers.isEmpty()) {
            Log.i(TAG, "Cannot detect the DNS servers of this computer, using 8.8.8.8 (use -d to set them)");
            return null;
        }
        String dnsServers = SystemDns.join(servers);
        Log.i(TAG, "Using the DNS servers of this computer: " + dnsServers + " (use -d to override)");
        return dnsServers;
    }

    /**
     * Set up the "adb reverse" tunnel again whenever the device is detected.
     * <p>
     * The tunnel is lost when the device is unplugged. The client keeps trying to connect to the relay server, so restoring the tunnel is
     * sufficient to get the connection back.
     * <p>
     * If the expected serial is {@code null}, then the device is selected by adb, which fails if there are several ones: the tunnel of
     * another device must never be changed.
     */
    private static void asyncKeepTunnel(String expectedSerial, int port) {
        Thread thread = new Thread(() -> {
            AdbMonitor adbMonitor = new AdbMonitor((serial) -> {
                if (expectedSerial != null && !expectedSerial.equals(serial)) {
                    // not the device we are reverse tethering
                    return;
                }
                Log.d(TAG, "Device " + serial + " detected, setting up the tunnel");
                try {
                    cmdTunnel(expectedSerial, port);
                } catch (Exception e) {
                    Log.w(TAG, "Cannot set up the tunnel: " + e.getMessage());
                }
            });
            adbMonitor.monitor();
        });
        thread.setDaemon(true);
        thread.start();
    }

    private static void printStatus(boolean ok, String message, String hint) {
        if (ok) {
            System.out.println("[ OK ] " + message);
        } else {
            System.out.println("[FAIL] " + message);
            if (hint != null) {
                System.out.println("       -> " + hint);
            }
        }
    }

    private static void cmdStatus(String serial, String dnsServers, int port) {
        // device
        boolean deviceConnected = "device".equals(adbOutput(serial, "get-state").trim());
        printStatus(deviceConnected, deviceConnected ? "The device is connected via adb" : "No device is available via adb",
                "check the USB cable and that adb debugging is enabled (see 'adb devices'); if several devices are connected, pass the "
                        + "serial");

        if (deviceConnected) {
            // client
            String versionCode = Status.parseVersionCode(adbOutput(serial, "shell", "dumpsys", "package", "com.genymobile.gnirehtet"));
            if (versionCode == null) {
                printStatus(false, "The client is not installed on the device", "run 'gnirehtet install'");
            } else if (!REQUIRED_APK_VERSION_CODE.equals(versionCode)) {
                printStatus(false, "The client installed on the device has version code " + versionCode + " (expected "
                        + REQUIRED_APK_VERSION_CODE + ")", "run 'gnirehtet install'");
            } else {
                printStatus(true, "The client is installed on the device", null);
            }

            // tunnel
            int reversePort = Status.parseReversePort(adbOutput(serial, "reverse", "--list"));
            if (reversePort == -1) {
                printStatus(false, "The tunnel is not set up (it is lost when the device is unplugged)", "run 'gnirehtet tunnel'");
            } else if (reversePort != port) {
                printStatus(false, "The tunnel targets port " + reversePort + " instead of port " + port,
                        "run 'gnirehtet tunnel' (with the same -p option as the relay server)");
            } else {
                printStatus(true, "The tunnel to port " + port + " is set up", null);
            }
        }

        // relay server
        boolean listening = Status.isListening(port);
        printStatus(listening, listening ? "The relay server listens on port " + port : "The relay server does not listen on port " + port,
                "run 'gnirehtet relay' (or 'gnirehtet run') and keep it open");

        if (deviceConnected) {
            // VPN
            boolean vpnActive = adbOutput(serial, "shell", "ip", "addr", "show", "tun0").contains("10.0.0.2");
            printStatus(vpnActive, vpnActive ? "The VPN is active on the device" : "The VPN is not active on the device",
                    "run 'gnirehtet start' and accept the connection request on the device");
        }

        // DNS servers
        for (Inet4Address server : selectDnsServers(dnsServers, SystemDns.getServers())) {
            boolean answers = Status.dnsServerAnswers(server);
            String address = server.getHostAddress();
            printStatus(answers, answers ? "The DNS server " + address + " answers from this computer"
                            : "The DNS server " + address + " does not answer from this computer",
                    "it may be blocked on this network: pass reachable DNS servers with -d");
        }

        // nothing more is printed for a single device which is available
        try {
            AdbFinder.getAdb();
            System.out.print(describeDevices(Status.parseDevices(adbOutput(null, "devices")), serial));
        } catch (AdbFinder.AdbNotFoundException e) {
            System.out.println("[INFO] " + e.getMessage());
        }
    }

    // Describe the devices which are not usable, and indicate if there are several ones.
    static String describeDevices(List<Status.Device> devices, String serial) {
        StringBuilder builder = new StringBuilder();
        for (Status.Device device : devices) {
            if (Status.DEVICE_READY.equals(device.state()) || serial != null && !serial.equals(device.serial())) {
                continue;
            }
            builder.append("[INFO] The state of the device ").append(device.serial()).append(" is '").append(device.state()).append('\'');
            if ("unauthorized".equals(device.state())) {
                builder.append(" (accept the USB debugging request on the device)");
            } else if ("offline".equals(device.state())) {
                builder.append(" (unplug it and plug it back)");
            }
            builder.append(NL);
        }
        if (serial == null && devices.size() > 1) {
            builder.append("[INFO] ").append(devices.size())
                    .append(" devices are connected via adb: pass a serial, or use --json to check all of them").append(NL);
        }
        return builder.toString();
    }

    // Return the DNS servers to check: the requested ones, or the detected ones.
    private static List<Inet4Address> selectDnsServers(String requested, List<Inet4Address> detected) {
        List<Inet4Address> servers = new ArrayList<>();
        if (requested != null) {
            for (String dnsServer : requested.split(",")) {
                // already checked by the parser of the command line
                Inet4Address server = SystemDns.parseIpv4(dnsServer);
                if (server != null) {
                    servers.add(server);
                }
            }
        } else {
            servers.addAll(detected);
            if (servers.isEmpty()) {
                servers.add(SystemDns.parseIpv4("8.8.8.8"));
            }
        }
        return servers;
    }

    private static void cmdStatusJson(String serial, String dnsServers, int port) throws InterruptedException {
        Log.useOnlyStderr();
        StatusReport report = new StatusReport();
        report.requiredVersionCode = Integer.parseInt(REQUIRED_APK_VERSION_CODE);
        reportAdb(report, serial);

        report.relayPort = port;
        report.relayListening = Status.isListening(port);

        List<Inet4Address> detected = SystemDns.getServers();
        report.dnsSource = dnsServers != null ? "option" : detected.isEmpty() ? "default" : "detected";
        for (Inet4Address server : selectDnsServers(dnsServers, detected)) {
            report.dnsServers.put(server.getHostAddress(), Status.dnsServerAnswers(server));
        }
        System.out.println(report.toJson());
    }

    // Check adb and the devices (only one if the serial is defined).
    private static void reportAdb(StatusReport report, String serial) throws InterruptedException {
        List<Status.Device> devices = new ArrayList<>();
        try {
            report.adb = AdbFinder.getAdb();
            report.adbVersion = Status.parseAdbVersion(adbOutput(null, "version"));
            devices.addAll(Status.parseDevices(execOutput(createAdbCommand(null, "devices"))));
        } catch (IOException | CommandExecutionException e) {
            report.adbError = e.getMessage();
        }
        if (serial != null) {
            devices.removeIf((device) -> !serial.equals(device.serial()));
            if (devices.isEmpty()) {
                devices.add(new Status.Device(serial, "not_found"));
            }
        }
        for (Status.Device device : devices) {
            StatusReport.Device deviceReport = new StatusReport.Device(device.serial(), device.state());
            if (Status.DEVICE_READY.equals(device.state())) {
                deviceReport.dumpsysPackage = adbOutputOrNull(device.serial(), "shell", "dumpsys", "package", "com.genymobile.gnirehtet");
                deviceReport.reverseList = adbOutputOrNull(device.serial(), "reverse", "--list");
                deviceReport.ipAddr = adbOutputOrNull(device.serial(), "shell", "ip", "addr");
                deviceReport.dumpsysConnectivity = adbOutputOrNull(device.serial(), "shell", "dumpsys", "connectivity");
            }
            report.devices.add(deviceReport);
        }
    }

    // Execute adb and return what it printed on its standard output (or null on error).
    private static String adbOutputOrNull(String serial, String... adbArgs) throws InterruptedException {
        try {
            return execOutput(createAdbCommand(serial, adbArgs));
        } catch (IOException | CommandExecutionException e) {
            return null;
        }
    }

    // Execute adb and return what it printed on its standard output (or an empty string on error).
    private static String adbOutput(String serial, String... adbArgs) {
        try {
            return execOutput(createAdbCommand(serial, adbArgs));
        } catch (IOException | CommandExecutionException e) {
            return "";
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return "";
        }
    }

    /**
     * Execute a command and return what it printed on its standard output.
     * <p>
     * The output is always read until the end, even if only the beginning is useful: otherwise, the command would block forever once the
     * pipe is full, so it would never terminate.
     */
    static String execOutput(List<String> command) throws InterruptedException, IOException, CommandExecutionException {
        Log.d(TAG, "Execute: " + command);
        ProcessBuilder processBuilder = new ProcessBuilder(command);
        processBuilder.redirectError(ProcessBuilder.Redirect.DISCARD);
        Process process = processBuilder.start();
        process.getOutputStream().close();
        String output = SystemDns.readAll(process.getInputStream());
        int exitCode = process.waitFor();
        if (exitCode != 0) {
            throw new CommandExecutionException(command, exitCode);
        }
        return output;
    }

    private static void cmdRelay(int port) throws IOException {
        Log.i(TAG, "Starting relay server on port " + port + "...");
        new Relay(port).run();
    }

    private static void asyncStart(String serial, String dnsServers, String routes, int port) {
        new Thread(() -> {
            try {
                cmdStart(serial, dnsServers, routes, port);
                checkVpn(serial);
            } catch (Exception e) {
                Log.e(TAG, "Cannot start client: " + e.getMessage());
            }
        }).start();
    }

    /**
     * Report that the client did not start the VPN: it only writes the reason to the logs of the device.
     * <p>
     * It blocks, so it must only be called from a background thread. For this reason, the command {@code start} does not call it.
     */
    private static void checkVpn(String serial) {
        String ipAddr;
        try {
            Thread.sleep(VPN_CHECK_DELAY_MS);
            // if the device has been disconnected in the meantime, then this is not a problem of the client
            ipAddr = adbOutputOrNull(serial, "shell", "ip", "addr");
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return;
        }
        if (ipAddr != null && Status.parseVpn(ipAddr) == null) {
            Log.w(TAG, "The VPN is not active on the device" + (serial == null ? "" : " " + serial) + ": accept the connection request if "
                    + "it is displayed, otherwise see 'gnirehtet status' and 'adb logcat -s GnirehtetActivity GnirehtetService'");
        }
    }

    private static void execAdb(String serial, String... adbArgs) throws InterruptedException, IOException, CommandExecutionException {
        execSync(createAdbCommand(serial, adbArgs));
    }

    private static List<String> createAdbCommand(String serial, String... adbArgs) throws AdbFinder.AdbNotFoundException {
        List<String> command = new ArrayList<>();
        command.add(AdbFinder.getAdb().path().toString());
        if (serial != null) {
            command.add("-s");
            command.add(serial);
        }
        Collections.addAll(command, adbArgs);
        return command;
    }

    private static void execAdb(String serial, List<String> adbArgList) throws InterruptedException, IOException, CommandExecutionException {
        String[] adbArgs = adbArgList.toArray(new String[adbArgList.size()]);
        execAdb(serial, adbArgs);
    }

    private static void execSync(List<String> command) throws InterruptedException, IOException, CommandExecutionException {
        Log.d(TAG, "Execute: " + command);
        ProcessBuilder processBuilder = new ProcessBuilder(command);
        processBuilder.redirectOutput(ProcessBuilder.Redirect.INHERIT).redirectError(ProcessBuilder.Redirect.INHERIT);
        Process process = processBuilder.start();
        int exitCode = process.waitFor();
        if (exitCode != 0) {
            throw new CommandExecutionException(command, exitCode);
        }
    }

    private static boolean mustInstallClient(String serial) throws InterruptedException, IOException, CommandExecutionException {
        Log.i(TAG, "Checking gnirehtet client...");
        String dumpsys = execOutput(createAdbCommand(serial, "shell", "dumpsys", "package", "com.genymobile.gnirehtet"));
        // read the versionCode of the installed package
        return !REQUIRED_APK_VERSION_CODE.equals(Status.parseVersionCode(dumpsys));
    }

    private static void printUsage() {
        StringBuilder builder = new StringBuilder("Syntax: gnirehtet (");
        Command[] commands = Command.values();
        for (int i = 0; i < commands.length; ++i) {
            if (i != 0) {
                builder.append('|');
            }
            builder.append(commands[i].command);
        }
        builder.append(") ...").append(NL);

        for (Command command : commands) {
            builder.append(NL);
            appendCommandUsage(builder, command);
        }

        builder.append(NL).append("Options accepted by every command:").append(NL);
        builder.append("  -v   print debug logs").append(NL);
        builder.append("  -vv  print debug and trace logs (very verbose)").append(NL);

        System.err.print(builder.toString());
    }

    private static void appendCommandUsage(StringBuilder builder, Command command) {
        builder.append("  gnirehtet ").append(command.command);
        if ((command.acceptedParameters & CommandLineArguments.PARAM_SERIAL) != 0) {
            builder.append(" [[-s] SERIAL]");
        }
        if ((command.acceptedParameters & CommandLineArguments.PARAM_DNS_SERVER) != 0) {
            builder.append(" [-d DNS[,DNS2,...]]");
        }
        if ((command.acceptedParameters & CommandLineArguments.PARAM_PORT) != 0) {
            builder.append(" [-p PORT]");
        }
        if ((command.acceptedParameters & CommandLineArguments.PARAM_ROUTES) != 0) {
            builder.append(" [-r ROUTE[,ROUTE2,...]]");
        }
        if ((command.acceptedParameters & CommandLineArguments.PARAM_JSON) != 0) {
            builder.append(" [--json]");
        }
        if ((command.acceptedParameters & CommandLineArguments.PARAM_YES) != 0) {
            builder.append(" [-y|--yes]");
        }
        builder.append(NL);
        String[] descLines = command.getDescription().split("\n");
        for (String descLine : descLines) {
            builder.append("      ").append(descLine).append(NL);
        }
    }

    private static void printCommandUsage(Command command) {
        StringBuilder builder = new StringBuilder();
        appendCommandUsage(builder, command);
        System.err.print(builder.toString());
    }

    // The verbosity options are accepted anywhere, by every command.
    private static String[] consumeVerbosityOptions(String... args) {
        List<String> remaining = new ArrayList<>();
        for (String arg : args) {
            if ("-v".equals(arg)) {
                Log.setThreshold(Log.Level.DEBUG);
            } else if ("-vv".equals(arg)) {
                Log.setThreshold(Log.Level.VERBOSE);
            } else {
                remaining.add(arg);
            }
        }
        return remaining.toArray(new String[0]);
    }

    public static void main(String... args) throws Exception {
        int exitCode = execute(args);
        if (exitCode != 0) {
            // on success, do not exit explicitly: some threads may still be running
            System.exit(exitCode);
        }
    }

    // Return the exit code.
    private static int execute(String... rawArgs) throws Exception {
        String[] args = consumeVerbosityOptions(rawArgs);
        if (args.length == 0) {
            printUsage();
            return 0;
        }

        String cmd = args[0];
        for (Command command : Command.values()) {
            if (cmd.equals(command.command)) {
                // forget args[0] containing the command name
                String[] commandArgs = Arrays.copyOfRange(args, 1, args.length);

                CommandLineArguments arguments;
                try {
                    arguments = CommandLineArguments.parse(command.acceptedParameters, commandArgs);
                } catch (IllegalArgumentException e) {
                    Log.e(TAG, e.getMessage());
                    printCommandUsage(command);
                    return EXIT_INVALID_ARGUMENTS;
                }

                try {
                    command.execute(arguments);
                } catch (IOException | CommandExecutionException | InterruptedException e) {
                    Log.e(TAG, "Execution error: " + e.getMessage());
                    return EXIT_EXECUTION_ERROR;
                } catch (Exception | Error e) {
                    // This is a bug, or an environment which is not supported. Without this block, the JVM would return the exit code 1,
                    // which means that the command does not exist.
                    Log.e(TAG, "Execution error: " + e + " (execute the command again with -vv for more details)");
                    Log.v(TAG, "Unexpected error", e);
                    return EXIT_EXECUTION_ERROR;
                }
                return 0;
            }
        }

        if ("rt".equals(cmd)) {
            Log.e(TAG, "The 'rt' command has been renamed to 'run'. Try 'gnirehtet run' instead.");
            printCommandUsage(Command.RUN);
        } else {
            Log.e(TAG, "Unknown command: " + cmd);
            printUsage();
        }
        return EXIT_UNKNOWN_COMMAND;
    }
}
