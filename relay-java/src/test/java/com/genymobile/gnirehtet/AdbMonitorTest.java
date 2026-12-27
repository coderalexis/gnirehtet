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
import org.junit.Test;

import java.io.IOException;
import java.net.Inet4Address;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.Semaphore;

public class AdbMonitorTest {

    private static ByteBuffer toByteBuffer(String s) {
        return ByteBuffer.wrap(s.getBytes(StandardCharsets.US_ASCII));
    }

    @Test
    public void testReadValidPacket() {
        String data = "00180123456789ABCDEF\tdevice\n";
        String result = AdbMonitor.readPacket(toByteBuffer(data));
        Assert.assertEquals("0123456789ABCDEF\tdevice\n", result);
    }

    @Test
    public void testReadValidPackets() {
        String data = "00300123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n";
        String result = AdbMonitor.readPacket(toByteBuffer(data));
        Assert.assertEquals("0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n", result);
    }

    @Test
    public void testReadValidPacketWithGarbage() {
        String data = "00180123456789ABCDEF\tdevice\ngarbage";
        String result = AdbMonitor.readPacket(toByteBuffer(data));
        Assert.assertEquals("0123456789ABCDEF\tdevice\n", result);
    }

    @Test
    public void testReadShortPacket() {
        String data = "00180123456789ABCDEF\tdevi";
        String result = AdbMonitor.readPacket(toByteBuffer(data));
        Assert.assertNull(result);
    }

    @Test
    public void testHandlePacketDevice() {
        final String[] pSerial = new String[1];
        AdbMonitor monitor = new AdbMonitor((serial) -> pSerial[0] = serial);
        String packet = "0123456789ABCDEF\tdevice\n";
        monitor.handlePacket(packet);
        Assert.assertEquals("0123456789ABCDEF", pSerial[0]);
    }

    @Test
    public void testHandlePacketOffline() {
        final String[] pSerial = new String[1];
        AdbMonitor monitor = new AdbMonitor((serial) -> pSerial[0] = serial);
        String packet = "0123456789ABCDEF\toffline\n";
        monitor.handlePacket(packet);
        Assert.assertNull(pSerial[0]);
    }

    @Test
    public void testMultipleConnectedDevices() {
        final String[] pSerials = new String[2];
        AdbMonitor monitor = new AdbMonitor(new AdbMonitor.AdbDevicesCallback() {
            private int i;
            @Override
            public void onNewDeviceConnected(String serial) {
                pSerials[i++] = serial;
            }
        });
        String packet = "0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n";
        monitor.handlePacket(packet);
        Assert.assertEquals("0123456789ABCDEF", pSerials[0]);
        Assert.assertEquals("FEDCBA9876543210", pSerials[1]);
    }

    @Test
    @SuppressWarnings("checkstyle:MagicNumber")
    public void testMultipleConnectedDevicesWithDisconnection() {
        final String[] pSerials = new String[3];
        AdbMonitor monitor = new AdbMonitor(new AdbMonitor.AdbDevicesCallback() {
            private int i;
            @Override
            public void onNewDeviceConnected(String serial) {
                pSerials[i++] = serial;
            }
        });
        String packet = "0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n";
        monitor.handlePacket(packet);
        packet = "0123456789ABCDEF\tdevice\n";
        monitor.handlePacket(packet);
        packet = "0123456789ABCDEF\tdevice\nFEDCBA9876543210\tdevice\n";
        monitor.handlePacket(packet);
        Assert.assertEquals("0123456789ABCDEF", pSerials[0]);
        Assert.assertEquals("FEDCBA9876543210", pSerials[1]);
        Assert.assertEquals("FEDCBA9876543210", pSerials[2]);
    }

    @Test
    @SuppressWarnings("checkstyle:MagicNumber")
    public void testSplitPackets() {
        // several devices, more than what the initial buffer (1024 bytes) could contain
        StringBuilder devices = new StringBuilder();
        for (int i = 0; i < 100; ++i) {
            devices.append(String.format("emulator-%04d\tdevice\n", i));
        }
        ByteBuffer buffer = toByteBuffer(String.format("%04x", devices.length()) + devices + "0004abc");
        Assert.assertEquals(devices.toString(), AdbMonitor.readPacket(buffer));
        // the last one is not complete: the previous one must not be read again
        Assert.assertNull(AdbMonitor.readPacket(buffer));
        Assert.assertEquals("0004abc".length(), buffer.remaining());
    }

    /**
     * State of the monitor after the end of a connection.
     */
    private record Result(String error, int failures, List<String> serials) {
    }

    /**
     * Execute a fake adb daemon, which sends one of the responses to each client then closes the connection.
     */
    private static List<Result> trackDevicesOnFakeDaemon(long minWorkingDurationMs, String... responses) throws Exception {
        List<Result> results = new ArrayList<>();
        try (ServerSocket server = new ServerSocket(0, 1, Inet4Address.getLoopbackAddress())) {
            Thread thread = new Thread(() -> {
                try {
                    for (String response : responses) {
                        try (Socket socket = server.accept()) {
                            socket.getInputStream().readNBytes("0012host:track-devices".length());
                            socket.getOutputStream().write(response.getBytes(StandardCharsets.US_ASCII));
                        }
                    }
                } catch (IOException e) {
                    // the test will fail
                    e.printStackTrace();
                }
            });
            thread.start();

            List<String> serials = new ArrayList<>();
            AdbMonitor monitor = new AdbMonitor(serials::add, server.getLocalPort(), minWorkingDurationMs);
            for (int i = 0; i < responses.length; ++i) {
                String error = monitor.trackDevices().toString();
                results.add(new Result(error, monitor.getFailures(), new ArrayList<>(serials)));
                serials.clear();
            }
            thread.join();
        }
        return results;
    }

    @Test(timeout = 10000)
    public void testConnectionClosedBeforeOkay() throws Exception {
        List<Result> results = trackDevicesOnFakeDaemon(0, "", "OK", "OKAY", "");
        for (int i = 0; i < results.size(); ++i) {
            Result result = results.get(i);
            Assert.assertTrue(result.error(), result.error().contains("EOFException"));
            // it is used to compute the delay before the next attempt
            Assert.assertEquals(i + 1, result.failures());
            Assert.assertTrue(result.serials().isEmpty());
        }
    }

    @Test(timeout = 10000)
    public void testRequestRefused() throws Exception {
        List<Result> results = trackDevicesOnFakeDaemon(0, "FAIL0007unknown", "garbage");
        Assert.assertTrue(results.get(0).error(), results.get(0).error().endsWith("devices: unknown"));
        Assert.assertTrue(results.get(1).error(), results.get(1).error().contains("Unexpected response"));
        Assert.assertEquals(2, results.get(1).failures());
    }

    @Test(timeout = 10000)
    public void testDaemonRestarted() throws Exception {
        // the last packet of each connection is truncated: it must not be read by the next one
        String[] responses = {
                "OKAY0009A\tdevice\n0012A\tdevice\nB\tdev",
                "",
                "OKAY0012A\tdevice\nB\tdevice\n00",
                "OKAYzzzz",
                "OKAY0009A\tdevice\n",
        };
        List<Result> results = trackDevicesOnFakeDaemon(0, responses);
        // The tunnels are lost when the daemon is restarted, so the devices which are still connected are new ones for each connection
        List<String> serials = results.stream().map((result) -> String.join(",", result.serials())).toList();
        Assert.assertEquals(List.of("A", "", "A,B", "", "A"), serials);
        // reset once the daemon works
        Assert.assertEquals(List.of(1, 2, 1, 2, 1), results.stream().map(Result::failures).toList());

        // the daemon answers, but it is always stopped immediately
        results = trackDevicesOnFakeDaemon(AdbMonitor.MIN_WORKING_DURATION_MS, responses);
        Assert.assertEquals(List.of(1, 2, 3, 4, 5), results.stream().map(Result::failures).toList());
    }

    // A device which is reported several times while its client is being started.
    @Test(timeout = 10000)
    public void testDeviceFlappingWhileStarting() throws Exception {
        StartingDevices startingDevices = new StartingDevices();
        BlockingQueue<String> started = new LinkedBlockingQueue<>();
        BlockingQueue<Boolean> results = new LinkedBlockingQueue<>();
        Semaphore resume = new Semaphore(0);
        AdbMonitor monitor = new AdbMonitor((serial) -> new Thread(() -> results.add(startingDevices.run(serial, () -> {
            started.add(serial);
            resume.acquireUninterruptibly();
            return true;
        }))).start());
        monitor.handlePacket("A\tdevice\n");
        Assert.assertEquals("A", started.take());
        for (int i = 0; i < 3; ++i) {
            monitor.handlePacket("A\toffline\n");
            monitor.handlePacket("A\tdevice\n");
        }
        for (int i = 0; i < 3; ++i) {
            Assert.assertFalse(results.take());
        }
        Assert.assertTrue(started.isEmpty());

        // its tunnel may have been lost in the meantime, so it is started again, but only once
        resume.release();
        Assert.assertEquals("A", started.take());
        resume.release();
        Assert.assertTrue(results.take());
        Assert.assertTrue(started.isEmpty());
    }

    @Test
    @SuppressWarnings("checkstyle:MagicNumber")
    public void testRetryDelay() {
        Assert.assertEquals(1000, AdbMonitor.computeRetryDelay(1000, 1));
        Assert.assertEquals(2000, AdbMonitor.computeRetryDelay(1000, 2));
        Assert.assertEquals(30000, AdbMonitor.computeRetryDelay(1000, 100));
        Assert.assertEquals(30000, AdbMonitor.computeRetryDelay(5000, 100));
    }
}
