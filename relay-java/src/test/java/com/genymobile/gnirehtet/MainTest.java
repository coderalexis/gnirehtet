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

import org.junit.Assert;
import org.junit.Assume;
import org.junit.Test;

import java.io.IOException;
import java.net.Inet4Address;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.stream.Stream;

@SuppressWarnings("checkstyle:MagicNumber")
public class MainTest {

    // far more than the capacity of a pipe on any platform
    private static final int LONG_OUTPUT_LINES = 50000;

    /**
     * Program executed by the tests in a separate process, in place of adb.
     */
    public static final class FakeAdb {
        private FakeAdb() {
            // not instantiable
        }

        public static void main(String... args) {
            int lines = Integer.parseInt(args[0]);
            System.out.println("    versionCode=42 minSdk=21 targetSdk=35");
            for (int i = 0; i < lines; ++i) {
                System.out.println("line " + i);
            }
            System.out.println("end");
            System.out.flush();
            System.exit(Integer.parseInt(args[1]));
        }
    }

    private static List<String> createJavaCommand(Class<?> mainClass, String... args) {
        String java = Paths.get(System.getProperty("java.home"), "bin", "java").toString();
        List<String> command = new ArrayList<>(Arrays.asList(java, "-cp", System.getProperty("java.class.path"), mainClass.getName()));
        command.addAll(Arrays.asList(args));
        return command;
    }

    private static List<String> createCommand(int lines, int exitCode) {
        return createJavaCommand(FakeAdb.class, String.valueOf(lines), String.valueOf(exitCode));
    }

    private static void assertExitCode(int expected, String... args) throws Exception {
        ProcessBuilder processBuilder = new ProcessBuilder(createJavaCommand(Main.class, args));
        processBuilder.redirectOutput(ProcessBuilder.Redirect.DISCARD).redirectError(ProcessBuilder.Redirect.DISCARD);
        Assert.assertEquals(Arrays.toString(args), expected, processBuilder.start().waitFor());
    }

    // The same exit codes are used by the Rust version.
    @Test(timeout = 60000)
    public void testExitCodeOnUsageError() throws Exception {
        assertExitCode(0);
        assertExitCode(1, "unknown");
        assertExitCode(1, "rt");
        assertExitCode(2, "start", "-6");
        assertExitCode(2, "run", "-r", "10.0.0.1/8");
        assertExitCode(2, "start", "-d", "dns.google");
        assertExitCode(2, "stop", "serial", "unexpected");
        assertExitCode(2, "relay", "-p", "abc", "-v");
    }

    // On some devices, "dumpsys package" prints far more text after the version code than what a pipe may contain.
    @Test(timeout = 60000)
    public void testLongOutputIsReadUntilTheEnd() throws Exception {
        String output = Main.execOutput(createCommand(LONG_OUTPUT_LINES, 0));
        Assert.assertEquals("42", Status.parseVersionCode(output));
        Assert.assertTrue(output.trim().endsWith("line " + (LONG_OUTPUT_LINES - 1) + System.lineSeparator() + "end"));
    }

    @Test(timeout = 60000)
    public void testExitCodeIsReported() throws Exception {
        try {
            Main.execOutput(createCommand(LONG_OUTPUT_LINES, 3));
            Assert.fail("The command failed, so it must throw");
        } catch (CommandExecutionException e) {
            Assert.assertEquals(3, e.getExitCode());
        }
    }

    // An error during the execution of a valid command
    @Test(timeout = 60000)
    public void testExitCodeOnExecutionError() throws Exception {
        ProcessBuilder processBuilder = new ProcessBuilder(createJavaCommand(Main.class, "stop", "-s", "serial"));
        processBuilder.redirectOutput(ProcessBuilder.Redirect.DISCARD).redirectErrorStream(false);
        processBuilder.environment().put("ADB", "gnirehtet-missing-adb");
        Process process = processBuilder.start();
        String error = SystemDns.readAll(process.getErrorStream());
        Assert.assertEquals(3, process.waitFor());
        Assert.assertTrue(error, error.contains("Execution error: adb not found: the environment variable ADB is set to"));

        try (ServerSocket socket = new ServerSocket(0, 1, Inet4Address.getLoopbackAddress())) {
            String port = String.valueOf(socket.getLocalPort());
            assertExitCode(3, "relay", "-p", port);
            // nothing is executed on the devices in that case
            assertExitCode(3, "run", "-p", port, "-s", "serial");
            assertExitCode(3, "autorun", "-p", port);
        }
    }

    // An exception which is not expected by the program is an execution error too: 1 means that the command does not exist.
    @Test(timeout = 60000)
    public void testExitCodeOnUnexpectedError() throws Exception {
        for (boolean verbose : new boolean[] {false, true}) {
            ProcessBuilder processBuilder = new ProcessBuilder(createJavaCommand(Main.class, "install-adb", "-y", verbose ? "-vv" : "-v"));
            processBuilder.redirectOutput(ProcessBuilder.Redirect.DISCARD);
            // without any protocol
            processBuilder.environment().put("GNIREHTET_TEST_ADB_URL", "invalid");
            Process process = processBuilder.start();
            String error = SystemDns.readAll(process.getErrorStream());
            Assert.assertEquals(3, process.waitFor());
            Assert.assertTrue(error, error.contains("Execution error: java.lang.IllegalArgumentException"));
            Assert.assertEquals(error, verbose, error.contains("\tat com.genymobile.gnirehtet"));
        }
    }

    // The temporary directory must be deleted on Ctrl+C.
    @Test(timeout = 60000)
    public void testInterruptInstallAdb() throws Exception {
        String os = System.getProperty("os.name");
        // there is no way to send Ctrl+C on Windows, and no official adb for the other architectures of Linux
        Assume.assumeFalse(os.startsWith("Windows") || os.startsWith("Linux") && !"amd64".equals(System.getProperty("os.arch")));
        try (ServerSocket server = new ServerSocket(0, 1, Inet4Address.getLoopbackAddress())) {
            ProcessBuilder processBuilder = new ProcessBuilder(createJavaCommand(Main.class, "install-adb", "-y"));
            processBuilder.redirectOutput(ProcessBuilder.Redirect.DISCARD).redirectError(ProcessBuilder.Redirect.DISCARD);
            processBuilder.environment().put("GNIREHTET_TEST_ADB_URL", "http://127.0.0.1:" + server.getLocalPort());
            Process process = processBuilder.start();
            // the server never answers
            try (Socket socket = server.accept()) {
                Assert.assertNotEquals(-1, socket.getInputStream().read());
                Assert.assertEquals(1, countTempDirectories());
                process.destroy(); // SIGTERM
                process.waitFor();
                Assert.assertEquals(0, countTempDirectories());
            }
        }
    }

    private static long countTempDirectories() throws IOException {
        try (Stream<Path> files = Files.list(AdbFinder.getProgramDirectory())) {
            return files.filter((path) -> path.getFileName().toString().startsWith("platform-tools.tmp")).count();
        }
    }

    @Test
    public void testSingleDevice() throws IOException {
        List<Status.Device> devices = Status.parseDevices(TestData.read("adb/devices.txt"));
        Main.checkSingleDevice(devices.subList(0, 1));
        Main.checkSingleDevice(new ArrayList<>());
        try {
            Main.checkSingleDevice(devices);
            Assert.fail("There are several devices");
        } catch (IOException e) {
            Assert.assertTrue(e.getMessage(), e.getMessage().endsWith("one of them: R58M00000AB, emulator-5554"));
        }
    }

    @Test
    public void testDescribeDevices() {
        List<Status.Device> devices = Status.parseDevices(TestData.read("adb/devices-mixed.txt"));
        String all = Main.describeDevices(devices, null);
        String expected = "[INFO] The state of the device R58M00000AB is 'unauthorized' (accept the USB debugging request on the device)"
                + System.lineSeparator();
        Assert.assertTrue(all, all.startsWith(expected));
        Assert.assertFalse(all, all.contains("emulator-5554"));
        Assert.assertTrue(all, all.contains("4 devices are connected"));
        Assert.assertEquals(expected, Main.describeDevices(devices, "R58M00000AB"));

        // the output must not change if everything is fine
        Assert.assertEquals("", Main.describeDevices(devices, "emulator-5554"));
        Assert.assertEquals("", Main.describeDevices(devices.subList(1, 2), null));
        Assert.assertEquals("", Main.describeDevices(new ArrayList<>(), null));
    }
}
