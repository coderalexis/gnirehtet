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

import com.genymobile.gnirehtet.relay.Log;

import java.io.File;
import java.io.IOException;
import java.net.URISyntaxException;
import java.nio.file.Files;
import java.nio.file.InvalidPathException;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.function.Function;

/**
 * Search the {@code adb} executable.
 */
public final class AdbFinder {

    /**
     * What indicated the location of adb.
     */
    public enum Source {
        ADB_VARIABLE,
        PROGRAM_DIRECTORY,
        PATH,
        ANDROID_HOME,
        ANDROID_SDK_ROOT,
        DEFAULT_SDK;

        /**
         * Return the identifier used by {@code status --json}: it must not change.
         *
         * @return the identifier
         */
        public String getId() {
            return name().toLowerCase(Locale.ROOT);
        }
    }

    public record Adb(Path path, Source source) {
    }

    /**
     * Its message describes where adb has been searched, and how to get it.
     */
    public static class AdbNotFoundException extends IOException {
        public AdbNotFoundException(String message) {
            super(message);
        }
    }

    public static final String PLATFORM_TOOLS = "platform-tools";
    public static final String PLATFORM_TOOLS_PAGE = "https://developer.android.com/tools/releases/platform-tools";

    private static final String TAG = AdbFinder.class.getSimpleName();

    private static volatile Adb cachedAdb;

    private final Function<String, String> environment;
    private final Path programDirectory;
    private final List<Path> defaultSdks = new ArrayList<>();
    private final String executableSuffix;

    /**
     * Create a finder.
     *
     * @param environment      return the value of an environment variable, or {@code null}
     * @param programDirectory the directory containing the program, or {@code null} if it is unknown
     * @param osName           the name of the operating system, as returned by the property {@code os.name}
     */
    AdbFinder(Function<String, String> environment, Path programDirectory, String osName) {
        // an empty variable is considered as not defined
        this.environment = (name) -> {
            String value = environment.apply(name);
            return value == null || value.isEmpty() ? null : value;
        };
        this.programDirectory = programDirectory;
        String os = osName.toLowerCase(Locale.ROOT);
        boolean windows = os.startsWith("windows");
        executableSuffix = windows ? ".exe" : "";
        Path parent = getDirectory(windows ? "LOCALAPPDATA" : "HOME");
        if (parent != null) {
            if (windows) {
                defaultSdks.add(parent.resolve("Android").resolve("Sdk"));
            } else if (os.startsWith("mac")) {
                defaultSdks.add(parent.resolve("Library").resolve("Android").resolve("sdk"));
            } else {
                defaultSdks.add(parent.resolve("Android").resolve("Sdk"));
            }
        }
    }

    /**
     * Search adb on this computer. The result is kept once it has been found.
     *
     * @return adb
     * @throws AdbNotFoundException if it is not found
     */
    public static Adb getAdb() throws AdbNotFoundException {
        Adb adb = cachedAdb;
        if (adb == null) {
            adb = new AdbFinder(System::getenv, getProgramDirectory(), System.getProperty("os.name", "")).find();
            Log.d(TAG, "Using " + adb.path() + " (" + adb.source().getId() + ")");
            cachedAdb = adb;
        }
        return adb;
    }

    /**
     * Return the directory containing the JAR file.
     *
     * @return the directory, or {@code null} if it is unknown
     */
    static Path getProgramDirectory() {
        try {
            Path path = Paths.get(AdbFinder.class.getProtectionDomain().getCodeSource().getLocation().toURI()).toAbsolutePath();
            return Files.isDirectory(path) ? path : path.getParent();
        } catch (URISyntaxException | RuntimeException e) {
            return null;
        }
    }

    // The returned path is always absolute: a relative one would be ambiguous, because depending on the platform, a simple name is searched in
    // PATH when it is executed.
    Adb find() throws AdbNotFoundException {
        String variable = environment.apply("ADB");
        if (variable != null) {
            Path path = findAdbVariable(variable);
            if (path == null) {
                // using another adb than the requested one would be confusing
                throw new AdbNotFoundException("adb not found: the environment variable ADB is set to \"" + variable
                        + "\", which is not an executable file. Fix it, or unset it to search adb in the usual locations.");
            }
            return new Adb(path, Source.ADB_VARIABLE);
        }
        for (Map.Entry<Path, Source> candidate : getCandidates().entrySet()) {
            Path path = findExecutable(candidate.getKey().resolve("adb"));
            if (path != null) {
                return new Adb(path, candidate.getValue());
            }
        }
        throw new AdbNotFoundException(describeLocations());
    }

    // The directories which may contain adb, in the order of preference.
    private Map<Path, Source> getCandidates() {
        Map<Path, Source> candidates = new LinkedHashMap<>();
        if (programDirectory != null) {
            candidates.putIfAbsent(programDirectory, Source.PROGRAM_DIRECTORY);
            // where "install-adb" installs it
            candidates.putIfAbsent(programDirectory.resolve(PLATFORM_TOOLS), Source.PROGRAM_DIRECTORY);
        }
        for (Path directory : getSearchPath()) {
            candidates.putIfAbsent(directory, Source.PATH);
        }
        addSdk(candidates, getDirectory("ANDROID_HOME"), Source.ANDROID_HOME);
        addSdk(candidates, getDirectory("ANDROID_SDK_ROOT"), Source.ANDROID_SDK_ROOT);
        for (Path sdk : defaultSdks) {
            addSdk(candidates, sdk, Source.DEFAULT_SDK);
        }
        return candidates;
    }

    private static void addSdk(Map<Path, Source> candidates, Path sdk, Source source) {
        if (sdk != null) {
            candidates.putIfAbsent(sdk.resolve(PLATFORM_TOOLS), source);
        }
    }

    // As in a shell, a simple name is only searched in PATH, anything else is the path of a file.
    private Path findAdbVariable(String value) {
        Path path = toPath(value);
        if (path == null) {
            return null;
        }
        // the root is a drive on Windows ("C:adb" is relative to the current directory of this drive)
        if (value.indexOf('/') != -1 || value.indexOf(File.separatorChar) != -1 || path.getRoot() != null) {
            return findExecutable(path);
        }
        for (Path directory : getSearchPath()) {
            Path found = findExecutable(directory.resolve(path));
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    // An empty item of PATH designates the current directory: ignore it, as executing a file found there would be surprising. A relative one
    // is explicit, so it is honored, as in a shell.
    private List<Path> getSearchPath() {
        String value = environment.apply("PATH");
        if (value == null) {
            return Collections.emptyList();
        }
        List<Path> directories = new ArrayList<>();
        for (String item : value.split(File.pathSeparator)) {
            // an item may be quoted on Windows
            String directory = executableSuffix.isEmpty() ? item : item.replace("\"", "");
            Path path = directory.isEmpty() ? null : toPath(directory);
            if (path != null) {
                directories.add(path);
            }
        }
        return directories;
    }

    private Path getDirectory(String variable) {
        String value = environment.apply(variable);
        return value == null ? null : toPath(value);
    }

    private static Path toPath(String value) {
        try {
            return Paths.get(value);
        } catch (InvalidPathException e) {
            return null;
        }
    }

    // Return the absolute path if it is an executable file, possibly after having added the extension (".exe").
    private Path findExecutable(Path path) {
        Path withExtension = path.resolveSibling(path.getFileName() + executableSuffix);
        for (Path candidate : new Path[] {withExtension, path}) {
            if (Files.isRegularFile(candidate) && Files.isExecutable(candidate)) {
                return candidate.toAbsolutePath();
            }
        }
        return null;
    }

    private String describeLocations() {
        StringBuilder builder = new StringBuilder("adb not found. It has been searched in:");
        List<String> locations = new ArrayList<>();
        locations.add("the environment variable ADB (not set)");
        if (programDirectory != null) {
            locations.add("the directory of gnirehtet (" + programDirectory + ")");
        }
        locations.add("the directories of PATH");
        for (String variable : new String[] {"ANDROID_HOME", "ANDROID_SDK_ROOT"}) {
            Path sdk = getDirectory(variable);
            locations.add(variable + " (" + (sdk == null ? "not set" : sdk.resolve(PLATFORM_TOOLS)) + ")");
        }
        for (Path sdk : defaultSdks) {
            locations.add(sdk.resolve(PLATFORM_TOOLS).toString());
        }
        for (String location : locations) {
            builder.append("\n  - ").append(location);
        }
        builder.append("\nTo download it, execute 'gnirehtet install-adb', or see ").append(PLATFORM_TOOLS_PAGE);
        return builder.toString();
    }
}
