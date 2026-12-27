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

import com.sun.net.httpserver.HttpServer;
import org.junit.Assert;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.StringReader;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

@SuppressWarnings("checkstyle:MagicNumber")
public class AdbInstallerTest {

    private static final int TIMEOUT_MS = 10000;
    private static final byte[] ARCHIVE = TestData.readBytes("platform-tools.zip");

    private final AdbInstaller windows = new AdbInstaller("Windows 11", "amd64");
    private final AdbInstaller linux = new AdbInstaller("Linux", "amd64");

    @Rule
    public final TemporaryFolder temporaryFolder = new TemporaryFolder();

    private Path temp;
    private Path destination;

    @Before
    public void setUp() throws IOException {
        temp = temporaryFolder.newFolder("temp").toPath();
        destination = temporaryFolder.getRoot().toPath().resolve("dest");
    }

    private static List<String> list(Path directory) throws IOException {
        try (Stream<Path> files = Files.list(directory)) {
            return files.map((path) -> path.getFileName().toString()).sorted().collect(Collectors.toList());
        }
    }

    private static void assertFakeAdb(Path path) throws IOException {
        Assert.assertTrue(new String(Files.readAllBytes(path), StandardCharsets.UTF_8).startsWith("fake adb for the tests\n"));
    }

    @Test
    public void testUrlVariable() {
        Assert.assertNull(AdbInstaller.getTestUrl(null));
        Assert.assertNull(AdbInstaller.getTestUrl(""));
        Assert.assertEquals("http://localhost", AdbInstaller.getTestUrl("http://localhost"));
    }

    @Test
    public void testInstallFiles() throws IOException {
        windows.installArchive(ARCHIVE, temp, destination);
        Assert.assertEquals(Arrays.asList("AdbWinApi.dll", "AdbWinUsbApi.dll", "NOTICE.txt", "adb.exe"), list(destination));
        assertFakeAdb(destination.resolve("adb.exe"));

        // the existing files are replaced, the other ones are kept
        Files.write(destination.resolve("adb.exe"), new byte[] {0});
        Files.write(destination.resolve("other"), new byte[] {0});
        windows.installArchive(ARCHIVE, temp, destination);
        assertFakeAdb(destination.resolve("adb.exe"));
        Assert.assertTrue(Files.exists(destination.resolve("other")));
    }

    @Test
    public void testInstallExecutable() throws IOException {
        linux.installArchive(ARCHIVE, temp, destination);
        Assert.assertEquals(Arrays.asList("NOTICE.txt", "adb"), list(destination));
        Assert.assertTrue(Files.isExecutable(destination.resolve("adb")));
    }

    private void assertInvalid(byte[] data) throws IOException {
        try {
            linux.installArchive(data, temp, destination);
            Assert.fail("The archive is invalid");
        } catch (IOException e) {
            Assert.assertTrue(e.getMessage(), e.getMessage().startsWith("invalid download"));
        }
        Assert.assertFalse(Files.exists(destination));
    }

    // Create an archive containing two files (ZipOutputStream refuses to write the same name twice).
    private static byte[] createArchive(String name1, String name2) throws IOException {
        Assert.assertTrue(name1.length() >= name2.length());
        String placeholder = "#".repeat(name2.length());
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        try (ZipOutputStream zip = new ZipOutputStream(output)) {
            for (String name : new String[] {name1, placeholder}) {
                zip.putNextEntry(new ZipEntry(name));
                zip.write(new byte[] {1, 2, 3});
            }
        }
        return output.toString(StandardCharsets.ISO_8859_1).replace(placeholder, name2).getBytes(StandardCharsets.ISO_8859_1);
    }

    @Test
    public void testInvalidDownloads() throws IOException {
        assertInvalid("<html>Not found</html>".getBytes(StandardCharsets.US_ASCII));

        ByteArrayOutputStream output = new ByteArrayOutputStream();
        try (ZipOutputStream zip = new ZipOutputStream(output)) {
            zip.putNextEntry(new ZipEntry("other/adb"));
            zip.write(0);
        }
        assertInvalid(output.toByteArray());

        // which one is the actual one?
        assertInvalid(createArchive("platform-tools/adb", "platform-tools/adb"));
        linux.installArchive(createArchive("platform-tools/adb", "platform-tools/adc"), temp, destination);
        Assert.assertEquals(List.of("adb"), list(destination));
        Files.delete(destination.resolve("adb"));
        Files.delete(destination);

        // the announced size is too big, or not the actual one
        byte[] archive = createArchive("platform-tools/adb", "other");
        int header = new String(archive, StandardCharsets.ISO_8859_1).indexOf("PK\001\002");
        for (int size : new int[] {AdbInstaller.MAX_SIZE + 1, AdbInstaller.MAX_SIZE, 1}) {
            ByteBuffer.wrap(archive).order(ByteOrder.LITTLE_ENDIAN).putInt(header + 24, size);
            assertInvalid(archive);
        }

        // change the compressed data of adb, stored just after its name
        String name = "platform-tools/adb";
        byte[] corrupted = ARCHIVE.clone();
        corrupted[new String(ARCHIVE, StandardCharsets.ISO_8859_1).indexOf(name) + name.length() + 5] ^= (byte) 0xff;
        assertInvalid(corrupted);
    }

    private static void assertDownloadFails(String expected, String url, boolean httpsOnly, int maxSize, long maxDurationMs) {
        try {
            AdbInstaller.download(url, httpsOnly, maxSize, maxDurationMs);
            Assert.fail(url);
        } catch (IOException e) {
            Assert.assertTrue(e.getMessage(), e.getMessage().startsWith("the download failed: "));
            Assert.assertTrue(e.getMessage(), e.getMessage().contains(expected));
        }
    }

    @Test
    public void testDeleteStaleDirectories() throws IOException {
        Path parent = temporaryFolder.newFolder("program").toPath();
        for (String name : new String[] {"platform-tools", "platform-tools.tmp", "platform-tools.tmp12",
                "platform-tools.tmp18446744073709551615", "platform-tools.tmp1a"}) {
            Files.write(Files.createDirectory(parent.resolve(name)).resolve("file"), new byte[] {0});
        }
        Files.write(parent.resolve("platform-tools.tmp3"), new byte[] {0}); // not a directory
        AdbInstaller.deleteStaleDirectories(parent);
        Assert.assertEquals(List.of("platform-tools", "platform-tools.tmp", "platform-tools.tmp1a", "platform-tools.tmp3"), list(parent));
    }

    @Test
    public void testDownload() throws IOException {
        HttpServer server = HttpServer.create(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0);
        server.createContext("/file.zip", (exchange) -> {
            exchange.sendResponseHeaders(200, ARCHIVE.length);
            exchange.getResponseBody().write(ARCHIVE);
            exchange.close();
        });
        // without the size
        server.createContext("/chunked.zip", (exchange) -> {
            exchange.sendResponseHeaders(200, 0);
            exchange.getResponseBody().write(ARCHIVE);
            exchange.close();
        });
        server.createContext("/slow.zip", (exchange) -> {
            exchange.sendResponseHeaders(200, 0);
            try {
                for (int i = 0; i < 500; ++i) {
                    exchange.getResponseBody().write(0);
                    exchange.getResponseBody().flush();
                    Thread.sleep(20);
                }
            } catch (InterruptedException e) {
                // the server is stopped
            }
            exchange.close();
        });
        server.start();
        try {
            String url = "http://127.0.0.1:" + server.getAddress().getPort();
            for (String file : new String[] {"/file.zip", "/chunked.zip"}) {
                Assert.assertArrayEquals(ARCHIVE, AdbInstaller.download(url + file, false, ARCHIVE.length, TIMEOUT_MS));
                assertDownloadFails("bigger than", url + file, false, ARCHIVE.length - 1, TIMEOUT_MS);
            }
            // the option for tests is necessary to use HTTP
            assertDownloadFails("does not use HTTPS", url + "/file.zip", true, ARCHIVE.length, TIMEOUT_MS);
            assertDownloadFails("HTTP status 404", url + "/missing.zip", false, ARCHIVE.length, TIMEOUT_MS);
            assertDownloadFails("not complete", url + "/slow.zip", false, ARCHIVE.length, 200);
        } finally {
            server.stop(0);
        }
    }

    @Test
    public void testArchiveName() throws IOException {
        Assert.assertEquals("platform-tools-latest-windows.zip", windows.getArchiveName());
        Assert.assertEquals("platform-tools-latest-linux.zip", linux.getArchiveName());
        Assert.assertEquals("platform-tools-latest-darwin.zip", new AdbInstaller("Mac OS X", "aarch64").getArchiveName());
        try {
            new AdbInstaller("Linux", "aarch64").getArchiveName();
            Assert.fail("There is no official adb for this architecture");
        } catch (IOException e) {
            Assert.assertTrue(e.getMessage().contains("aarch64"));
        }
    }

    @Test
    public void testConfirmation() throws IOException {
        for (String answer : new String[] {"y\n", "YES\r\n"}) {
            Assert.assertTrue(answer, AdbInstaller.confirm(new BufferedReader(new StringReader(answer))));
        }
        for (String answer : new String[] {"n\n", "\n", "", "yep\n"}) {
            Assert.assertFalse(answer, AdbInstaller.confirm(new BufferedReader(new StringReader(answer))));
        }
    }

    @Test
    public void testDescription() throws IOException {
        String url = "https://example.com/file.zip";
        String text = linux.describe(url, destination, null, true);
        for (String expected : new String[] {url, destination.toString(), AdbInstaller.LICENSE_URL, "adb, NOTICE.txt"}) {
            Assert.assertTrue(expected, text.contains(expected));
        }
        Assert.assertFalse(text.contains("already"));
        Assert.assertFalse(text.contains("WARNING"));
        Assert.assertTrue(text.contains("published by Google"));

        text = linux.describe(url, destination, null, false);
        Assert.assertTrue(text, text.startsWith("WARNING: GNIREHTET_TEST_ADB_URL is set"));
        Assert.assertFalse(text, text.contains("published by Google"));

        Files.createDirectories(destination);
        Files.write(destination.resolve("adb"), new byte[] {0});
        text = linux.describe(url, destination, temp.resolve("adb"), true);
        Assert.assertTrue(text.contains("already available: " + temp.resolve("adb")));
        Assert.assertTrue(text.contains("will be replaced"));
    }
}
