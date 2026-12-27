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
import org.junit.Test;

import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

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
}
