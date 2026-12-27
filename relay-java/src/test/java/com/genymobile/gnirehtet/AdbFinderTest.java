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
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;

public class AdbFinderTest {

    @Rule
    public final TemporaryFolder temporaryFolder = new TemporaryFolder();

    private final String osName = System.getProperty("os.name");
    private final String suffix = osName.startsWith("Windows") ? ".exe" : "";
    private final Map<String, String> environment = new HashMap<>();
    private Path root;

    @Before
    public void setUp() {
        root = temporaryFolder.getRoot().toPath();
        String separator = File.pathSeparator;
        environment.put("PATH", separator + root.resolve("path1") + separator + root.resolve("path2"));
        environment.put("ANDROID_HOME", root.resolve("home").toString());
        environment.put("ANDROID_SDK_ROOT", root.resolve("root").toString());
        environment.put("LOCALAPPDATA", root.resolve("user").toString());
        environment.put("HOME", root.resolve("user").toString());
    }

    private AdbFinder createFinder() {
        return new AdbFinder(environment::get, root.resolve("program"), osName);
    }

    private Path createExecutable(Path directory, String name) throws IOException {
        Files.createDirectories(directory);
        Path path = Files.write(directory.resolve(name + suffix), new byte[] {0});
        Assert.assertTrue(path.toFile().setExecutable(true));
        return path;
    }

    private String getError() {
        try {
            return "Unexpected: " + createFinder().find();
        } catch (AdbFinder.AdbNotFoundException e) {
            return e.getMessage();
        }
    }

    private Path getDefaultSdk() {
        Path user = root.resolve("user");
        return osName.startsWith("Mac") ? user.resolve("Library").resolve("Android").resolve("sdk")
                : user.resolve("Android").resolve("Sdk");
    }

    @Test
    public void testSearchOrder() throws IOException {
        // from the last location to the first one: each one must take precedence over the previous ones
        Map<Path, AdbFinder.Source> expected = new LinkedHashMap<>();
        expected.put(getDefaultSdk().resolve("platform-tools"), AdbFinder.Source.DEFAULT_SDK);
        expected.put(root.resolve("root").resolve("platform-tools"), AdbFinder.Source.ANDROID_SDK_ROOT);
        expected.put(root.resolve("home").resolve("platform-tools"), AdbFinder.Source.ANDROID_HOME);
        expected.put(root.resolve("path2"), AdbFinder.Source.PATH);
        expected.put(root.resolve("path1"), AdbFinder.Source.PATH);
        expected.put(root.resolve("program").resolve("platform-tools"), AdbFinder.Source.PROGRAM_DIRECTORY);
        expected.put(root.resolve("program"), AdbFinder.Source.PROGRAM_DIRECTORY);

        Assert.assertTrue(getError().startsWith("adb not found. "));
        for (Map.Entry<Path, AdbFinder.Source> entry : expected.entrySet()) {
            Path path = createExecutable(entry.getKey(), "adb");
            Assert.assertEquals(new AdbFinder.Adb(path, entry.getValue()), createFinder().find());
        }

        Path path = createExecutable(root.resolve("custom"), "my-adb");
        environment.put("ADB", path.toString());
        Assert.assertEquals(new AdbFinder.Adb(path, AdbFinder.Source.ADB_VARIABLE), createFinder().find());
    }

    @Test
    public void testAdbVariable() throws IOException {
        createExecutable(root.resolve("path1"), "adb");
        Path path = createExecutable(root.resolve("path2"), "my-adb");
        // the extension is optional
        environment.put("ADB", root.resolve("path2").resolve("my-adb").toString());
        Assert.assertEquals(path, createFinder().find().path());
        // a name is searched in PATH
        environment.put("ADB", "my-adb");
        Assert.assertEquals(path, createFinder().find().path());

        // do not use another adb if this one does not exist
        environment.put("ADB", root.resolve("missing").toString());
        Assert.assertTrue(getError().contains("ADB is set to \"" + root.resolve("missing") + "\""));
        // a directory is not an executable
        environment.put("ADB", root.resolve("path1").toString());
        Assert.assertTrue(getError().contains("ADB is set to"));
        // an empty variable is ignored
        environment.put("ADB", "");
        Assert.assertEquals(AdbFinder.Source.PATH, createFinder().find().source());
    }

    // The current directory of the tests is the one of the module.
    @Test
    public void testRelativePaths() throws IOException {
        Path current = Paths.get("").toAbsolutePath();
        Path directory = Files.createTempDirectory(Files.createDirectories(current.resolve("build")), "adb-relative");
        Path file = null;
        try {
            Path path = createExecutable(directory, "my-adb");
            String relative = current.relativize(directory).toString();
            environment.put("ADB", relative + File.separator + "my-adb");
            Assert.assertEquals(path, createFinder().find().path());
            // as in a shell, a relative directory of PATH is honored
            environment.put("ADB", "my-adb");
            environment.put("PATH", relative);
            Assert.assertEquals(path, createFinder().find().path());

            // a simple name is never searched in the current directory
            file = createExecutable(current, directory.getFileName().toString());
            environment.put("ADB", file.getFileName().toString());
            environment.put("PATH", File.pathSeparator);
            Assert.assertTrue(getError().contains("ADB is set to"));
            environment.put("ADB", "." + File.separator + file.getFileName());
            Assert.assertEquals(file, createFinder().find().path().normalize());
        } finally {
            if (file != null) {
                Files.delete(file);
            }
            Files.deleteIfExists(directory.resolve("my-adb" + suffix));
            Files.delete(directory);
        }
    }

    @Test
    public void testDescribeLocations() {
        environment.remove("ANDROID_SDK_ROOT");
        String message = getError();
        String[] expected = {
                root.resolve("program").toString(),
                "PATH",
                "ANDROID_HOME (" + root.resolve("home").resolve("platform-tools") + ")",
                "ANDROID_SDK_ROOT (not set)",
                getDefaultSdk().resolve("platform-tools").toString(),
                "gnirehtet install-adb",
                AdbFinder.PLATFORM_TOOLS_PAGE,
        };
        for (String s : expected) {
            Assert.assertTrue(s + " not in " + message, message.contains(s));
        }
    }

    // The identifiers are used by "status --json", and they are the same in the Rust version.
    @Test
    public void testSourceIds() {
        Assert.assertEquals("adb_variable", AdbFinder.Source.ADB_VARIABLE.getId());
        Assert.assertEquals("program_directory", AdbFinder.Source.PROGRAM_DIRECTORY.getId());
        Assert.assertEquals("path", AdbFinder.Source.PATH.getId());
        Assert.assertEquals("android_home", AdbFinder.Source.ANDROID_HOME.getId());
        Assert.assertEquals("android_sdk_root", AdbFinder.Source.ANDROID_SDK_ROOT.getId());
        Assert.assertEquals("default_sdk", AdbFinder.Source.DEFAULT_SDK.getId());
    }
}
