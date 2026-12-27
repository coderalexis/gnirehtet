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
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URLConnection;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;
import java.util.stream.Stream;
import java.util.zip.CRC32;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/**
 * Command {@code install-adb}: download adb from the official website, if the user accepts.
 */
final class AdbInstaller {

    static final String LICENSE_URL = "https://developer.android.com/studio/terms";
    private static final String BASE_URL = "https://dl.google.com/android/repository";
    // Only for tests: download from another server (possibly by HTTP)
    private static final String TEST_URL_VARIABLE = "GNIREHTET_TEST_ADB_URL";
    private static final String TEMP_PREFIX = AdbFinder.PLATFORM_TOOLS + ".tmp";
    // This file contains the licenses, adb works without it
    private static final String OPTIONAL_FILE = "NOTICE.txt";
    private static final int BUFFER_SIZE = 65536;
    private static final int TIMEOUT_MS = 30000;

    // Limits (same values as in the Rust version): the archives contain less than 20 MB
    static final int MAX_SIZE = 100 * 1024 * 1024;
    private static final long MAX_DURATION_MS = 30 * 60 * 1000;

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
        System.out.print(installer.describe(url, destination, current, testUrl == null));
        if (!yes && !confirm(new BufferedReader(new InputStreamReader(System.in)))) {
            throw new IOException("cancelled, nothing has been installed");
        }

        deleteStaleDirectories(programDirectory);
        Path temp = createTempDirectory(programDirectory);
        // executed on Ctrl+C
        Thread shutdownHook = new Thread(() -> deleteDirectory(temp));
        Runtime.getRuntime().addShutdownHook(shutdownHook);
        try {
            System.out.println("Downloading " + url + "...");
            // only the test server may use HTTP
            byte[] data = download(url, testUrl == null, MAX_SIZE, MAX_DURATION_MS);
            installer.installArchive(data, temp, destination);
        } finally {
            deleteDirectory(temp);
            removeShutdownHook(shutdownHook);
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

    private static Path createTempDirectory(Path programDirectory) throws IOException {
        try {
            // next to the destination: the files must be on the same file system to be moved
            return Files.createTempDirectory(programDirectory, TEMP_PREFIX);
        } catch (IOException e) {
            throw new IOException("cannot write to " + programDirectory + ": " + e + ". Download adb manually: "
                    + AdbFinder.PLATFORM_TOOLS_PAGE, e);
        }
    }

    private static void removeShutdownHook(Thread shutdownHook) {
        try {
            Runtime.getRuntime().removeShutdownHook(shutdownHook);
        } catch (IllegalStateException e) {
            // it is being executed
        }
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
    String describe(String url, Path destination, Path currentAdb, boolean official) {
        StringBuilder builder = new StringBuilder();
        if (official) {
            builder.append("This command downloads adb, from the Android SDK Platform-Tools published by Google.\n");
        } else {
            builder.append("WARNING: ").append(TEST_URL_VARIABLE)
                    .append(" is set, so adb is NOT downloaded from the official server of Google.\n")
                    .append("Unset this variable, unless you are testing gnirehtet itself.\n");
        }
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

    static byte[] download(String url, boolean httpsOnly, int maxSize, long maxDurationMs) throws IOException {
        if (httpsOnly && !url.startsWith("https://")) {
            throw new IOException("the download failed: " + url + " does not use HTTPS");
        }
        long start = System.nanoTime();
        try {
            // the redirections to another protocol are never followed
            URLConnection connection = URI.create(url).toURL().openConnection();
            connection.setConnectTimeout(TIMEOUT_MS);
            connection.setReadTimeout(TIMEOUT_MS);
            int status = ((HttpURLConnection) connection).getResponseCode();
            if (status != HttpURLConnection.HTTP_OK) {
                throw new IOException("HTTP status " + status);
            }
            long expected = connection.getContentLengthLong();
            if (expected > maxSize) {
                throw createTooBigException(maxSize);
            }
            ByteArrayOutputStream output = new ByteArrayOutputStream();
            try (InputStream input = connection.getInputStream()) {
                byte[] buffer = new byte[BUFFER_SIZE];
                int r;
                while ((r = input.read(buffer)) != -1) {
                    if (r > maxSize - output.size()) {
                        throw createTooBigException(maxSize);
                    }
                    if (System.nanoTime() - start > TimeUnit.MILLISECONDS.toNanos(maxDurationMs)) {
                        throw new IOException("it is not complete after " + TimeUnit.MILLISECONDS.toSeconds(maxDurationMs) + " seconds");
                    }
                    output.write(buffer, 0, r);
                }
            }
            if (expected != -1 && expected != output.size()) {
                throw new IOException("the connection has been closed");
            }
            return output.toByteArray();
        } catch (IOException e) {
            throw new IOException("the download failed: " + e.getMessage(), e);
        }
    }

    private static IOException createTooBigException(int maxSize) {
        return new IOException("the file is bigger than " + maxSize + " bytes");
    }

    // Extract the necessary files to temp, then move them to the destination.
    void installArchive(byte[] data, Path temp, Path destination) throws IOException {
        // extract everything before changing anything in the destination
        Map<String, byte[]> contents;
        try {
            contents = readArchive(data, temp);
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

    // Return the content of the necessary files.
    //
    // Like the Rust version, only read the files listed by the directory at the end of the archive: a crafted archive may contain other
    // ones, which would be found by reading it sequentially.
    private Map<String, byte[]> readArchive(byte[] data, Path temp) throws IOException {
        Path file = Files.write(temp.resolve("archive.zip"), data);
        Map<String, byte[]> contents = new LinkedHashMap<>();
        try (ZipFile zip = new ZipFile(file.toFile())) {
            List<? extends ZipEntry> entries = Collections.list(zip.entries());
            for (String name : getFiles()) {
                // the paths are the expected ones: they are never read from the archive
                String path = AdbFinder.PLATFORM_TOOLS + "/" + name;
                List<? extends ZipEntry> found = entries.stream().filter((entry) -> entry.getName().equals(path)).toList();
                if (found.size() > 1) {
                    throw new IOException("could not extract " + path + ": the archive contains it several times");
                }
                if (!found.isEmpty()) {
                    contents.put(name, readEntry(zip, found.get(0)));
                }
            }
        }
        return contents;
    }

    private static byte[] readEntry(ZipFile zip, ZipEntry entry) throws IOException {
        if (entry.getSize() > MAX_SIZE) {
            throw new IOException("could not extract " + entry.getName() + ": it is too big");
        }
        byte[] content;
        try (InputStream input = zip.getInputStream(entry)) {
            // the actual size may be different
            content = input.readNBytes((int) entry.getSize() + 1);
        }
        // not verified by ZipFile
        CRC32 crc = new CRC32();
        crc.update(content);
        if (content.length != entry.getSize() || crc.getValue() != entry.getCrc()) {
            throw new IOException("could not extract " + entry.getName() + ": the archive is corrupted");
        }
        return content;
    }

    // Delete the directories left by the previous executions which were killed (the ones created by the Rust version have a similar name).
    // Several simultaneous installations are not supported.
    static void deleteStaleDirectories(Path parent) {
        List<Path> stale;
        try (Stream<Path> files = Files.list(parent)) {
            stale = files.filter((path) -> path.getFileName().toString().matches(Pattern.quote(TEMP_PREFIX) + "[0-9]+"))
                    .filter((path) -> Files.isDirectory(path, LinkOption.NOFOLLOW_LINKS)).toList();
        } catch (IOException e) {
            // the creation of the temporary directory will report the error
            return;
        }
        stale.forEach(AdbInstaller::deleteDirectory);
    }

    private static void deleteDirectory(Path directory) {
        if (!Files.exists(directory)) {
            // already deleted on Ctrl+C
            return;
        }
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
