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

import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URLConnection;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * Command {@code install-adb}: download adb from the official website, if the user accepts.
 */
final class AdbInstaller {

    static final String LICENSE_URL = "https://developer.android.com/studio/terms";
    private static final String BASE_URL = "https://dl.google.com/android/repository";
    // Only for tests: download from another server (possibly by HTTP)
    private static final String TEST_URL_VARIABLE = "GNIREHTET_TEST_ADB_URL";
    // This file contains the licenses, adb works without it
    private static final String OPTIONAL_FILE = "NOTICE.txt";
    private static final int TIMEOUT_MS = 30000;

    private final String osName;
    private final String osArch;

    AdbInstaller(String osName, String osArch) {
        this.osName = osName;
        this.osArch = osArch;
    }

    /**
     * Download and install adb.
     *
     * @param yes {@code true} to not ask for a confirmation
     * @throws IOException if it could not be installed
     */
    static void install(boolean yes) throws IOException {
        AdbInstaller installer = new AdbInstaller(System.getProperty("os.name", ""), System.getProperty("os.arch", ""));
        String archive = installer.getArchiveName();
        Path programDirectory = AdbFinder.getProgramDirectory();
        if (programDirectory == null) {
            throw new IOException("the directory of gnirehtet is unknown");
        }
        String testUrl = getTestUrl(System.getenv(TEST_URL_VARIABLE));
        String url = (testUrl == null ? BASE_URL : testUrl) + "/" + archive;
        Path destination = programDirectory.resolve(AdbFinder.PLATFORM_TOOLS);

        Path current;
        try {
            current = AdbFinder.getAdb().path();
        } catch (AdbFinder.AdbNotFoundException e) {
            current = null;
        }
        System.out.print(installer.describe(url, destination, current));
        if (!yes && !confirm(new BufferedReader(new InputStreamReader(System.in)))) {
            throw new IOException("cancelled, nothing has been installed");
        }

        Path temp;
        try {
            // next to the destination: the files must be on the same file system to be moved
            temp = Files.createTempDirectory(programDirectory, AdbFinder.PLATFORM_TOOLS + ".tmp");
        } catch (IOException e) {
            throw new IOException("cannot write to " + programDirectory + ": " + e + ". Download adb manually: "
                    + AdbFinder.PLATFORM_TOOLS_PAGE, e);
        }
        try {
            System.out.println("Downloading " + url + "...");
            byte[] data = download(url, testUrl == null);
            installer.installArchive(data, temp, destination);
        } finally {
            deleteDirectory(temp);
        }

        System.out.println("adb is installed: " + destination.resolve(installer.getFiles().get(0)));
        String variable = System.getenv("ADB");
        if (variable != null && !variable.isEmpty()) {
            System.out.println("However, the environment variable ADB is set, so gnirehtet uses it instead. Unset it to use the "
                    + "installed one.");
        } else {
            System.out.println("gnirehtet will find it there, there is nothing to configure.");
        }
    }

    // An empty variable is considered as not defined.
    static String getTestUrl(String variable) {
        return variable == null || variable.isEmpty() ? null : variable;
    }

    private boolean isWindows() {
        return osName.toLowerCase(Locale.ROOT).startsWith("windows");
    }

    // The files to extract, starting with adb itself.
    List<String> getFiles() {
        return isWindows() ? List.of("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll", OPTIONAL_FILE) : List.of("adb", OPTIONAL_FILE);
    }

    // The name of the archive for this platform.
    String getArchiveName() throws IOException {
        String os = osName.toLowerCase(Locale.ROOT);
        if (isWindows()) {
            return "platform-tools-latest-windows.zip";
        }
        if (os.startsWith("mac")) {
            return "platform-tools-latest-darwin.zip";
        }
        if (os.startsWith("linux") && ("amd64".equals(osArch) || "x86_64".equals(osArch))) {
            return "platform-tools-latest-linux.zip";
        }
        throw new IOException("Google does not provide adb for this platform (" + osName + " " + osArch + "): install it from the packages "
                + "of your system (for example android-tools-adb or android-tools)");
    }

    // Describe what will be done, before asking for a confirmation.
    String describe(String url, Path destination, Path currentAdb) {
        StringBuilder builder = new StringBuilder();
        builder.append("This command downloads adb, from the Android SDK Platform-Tools published by Google.\n");
        builder.append("  URL:         ").append(url).append('\n');
        builder.append("  Destination: ").append(destination).append('\n');
        builder.append("  Files:       ").append(String.join(", ", getFiles())).append(" (the other ones are not extracted)\n");
        builder.append("By continuing, you accept the terms of the Android SDK License Agreement:\n");
        builder.append("  ").append(LICENSE_URL).append('\n');
        if (currentAdb != null) {
            builder.append("Note that adb is already available: ").append(currentAdb).append('\n');
        }
        if (getFiles().stream().anyMatch((file) -> Files.exists(destination.resolve(file)))) {
            builder.append("WARNING: the files which already exist in the destination will be replaced.\n");
        }
        return builder.toString();
    }

    static boolean confirm(BufferedReader input) throws IOException {
        System.out.print("Continue? [y/N] ");
        System.out.flush();
        String answer = input.readLine();
        if (answer == null) {
            // end of file, for example if it is executed by a script: use --yes in that case
            System.out.println();
            return false;
        }
        answer = answer.trim().toLowerCase(Locale.ROOT);
        return "y".equals(answer) || "yes".equals(answer);
    }

    static byte[] download(String url, boolean httpsOnly) throws IOException {
        if (httpsOnly && !url.startsWith("https://")) {
            throw new IOException("the download failed: " + url + " does not use HTTPS");
        }
        try {
            // the redirections to another protocol are never followed
            URLConnection connection = URI.create(url).toURL().openConnection();
            connection.setConnectTimeout(TIMEOUT_MS);
            connection.setReadTimeout(TIMEOUT_MS);
            int status = ((HttpURLConnection) connection).getResponseCode();
            if (status != HttpURLConnection.HTTP_OK) {
                throw new IOException("HTTP status " + status);
            }
            try (InputStream input = connection.getInputStream()) {
                byte[] data = input.readAllBytes();
                long expected = connection.getContentLengthLong();
                if (expected != -1 && expected != data.length) {
                    throw new IOException("the connection has been closed");
                }
                return data;
            }
        } catch (IOException e) {
            throw new IOException("the download failed: " + e.getMessage(), e);
        }
    }

    // Extract the necessary files to temp, then move them to the destination.
    void installArchive(byte[] data, Path temp, Path destination) throws IOException {
        // extract everything before changing anything in the destination
        Map<String, byte[]> contents;
        try {
            contents = readArchive(data);
        } catch (IOException | IllegalArgumentException e) {
            throw new IOException("invalid download: " + e.getMessage(), e);
        }
        for (String name : getFiles()) {
            byte[] content = contents.get(name);
            if (content != null) {
                Path extracted = temp.resolve(name);
                Files.write(extracted, content);
                if (!OPTIONAL_FILE.equals(name)) {
                    extracted.toFile().setExecutable(true, false);
                }
            } else if (!OPTIONAL_FILE.equals(name)) {
                throw new IOException("invalid download: it does not contain " + AdbFinder.PLATFORM_TOOLS + "/" + name);
            }
        }

        Files.createDirectories(destination);
        // adb is the first one: if it cannot be replaced, then nothing has been changed
        for (String name : getFiles()) {
            if (contents.containsKey(name)) {
                Path target = destination.resolve(name);
                try {
                    Files.move(temp.resolve(name), target, StandardCopyOption.REPLACE_EXISTING);
                } catch (IOException e) {
                    throw new IOException("cannot write " + target + ": " + e + " (if this adb is running, stop it with 'adb kill-server')",
                            e);
                }
            }
        }
    }

    // Return the content of the necessary files. Their checksums are verified while reading them.
    private Map<String, byte[]> readArchive(byte[] data) throws IOException {
        Map<String, byte[]> contents = new LinkedHashMap<>();
        boolean empty = true;
        try (ZipInputStream zip = new ZipInputStream(new ByteArrayInputStream(data))) {
            ZipEntry entry;
            while ((entry = zip.getNextEntry()) != null) {
                empty = false;
                for (String name : getFiles()) {
                    // the paths are the expected ones: they are never read from the archive
                    if (entry.getName().equals(AdbFinder.PLATFORM_TOOLS + "/" + name)) {
                        contents.put(name, zip.readAllBytes());
                    }
                }
            }
        }
        if (empty) {
            throw new IOException("this is not a valid ZIP file");
        }
        return contents;
    }

    private static void deleteDirectory(Path directory) {
        // it only contains files
        try (Stream<Path> files = Files.list(directory)) {
            for (Path file : files.toList()) {
                Files.deleteIfExists(file);
            }
            Files.deleteIfExists(directory);
        } catch (IOException e) {
            System.err.println("Cannot delete " + directory + ": " + e);
        }
    }
}
