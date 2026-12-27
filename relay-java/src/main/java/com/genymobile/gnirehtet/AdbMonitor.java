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

import java.io.EOFException;
import java.io.IOException;
import java.net.Inet4Address;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.ByteChannel;
import java.nio.channels.ReadableByteChannel;
import java.nio.channels.SocketChannel;
import java.nio.channels.WritableByteChannel;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;
import java.util.stream.Collectors;

public class AdbMonitor {

    public interface AdbDevicesCallback {
        void onNewDeviceConnected(String serial);
    }

    private static final String TAG = AdbMonitor.class.getSimpleName();
    private static final int DEFAULT_ADB_SERVER_PORT = 5037;

    private static final String TRACK_DEVICES_REQUEST = "0012host:track-devices";
    private static final int LENGTH_FIELD_SIZE = 4;
    private static final int MAX_PACKET_SIZE = 0xffff; // the length is written with 4 hexadecimal digits
    private static final int BUFFER_SIZE = LENGTH_FIELD_SIZE + MAX_PACKET_SIZE;
    private static final int OKAY_SIZE = 4;
    private static final long RETRY_DELAY_ADB_DAEMON_OK = 1000;
    private static final long RETRY_DELAY_ADB_DAEMON_KO = 5000;
    private static final long RETRY_DELAY_MAX = 30000;
    // A shorter connection is a failure, even if the adb daemon answered: for example, if two versions of adb are used at the same time,
    // each one kills the daemon started by the other one.
    static final long MIN_WORKING_DURATION_MS = 5000;

    private List<String> connectedDevices = new ArrayList<>();

    private final AdbDevicesCallback callback;
    private final int adbServerPort;
    private final long minWorkingDurationMs;

    // always ready to be read
    private final ByteBuffer socketBuffer = ByteBuffer.allocate(BUFFER_SIZE);

    // number of consecutive failures
    private int failures;

    // when the devices have been received for the first time on the current connection (null if they have not)
    private Long workingSince;

    public AdbMonitor(AdbDevicesCallback callback) {
        this(callback, getAdbServerPort(), MIN_WORKING_DURATION_MS);
    }

    AdbMonitor(AdbDevicesCallback callback, int adbServerPort, long minWorkingDurationMs) {
        this.callback = callback;
        this.adbServerPort = adbServerPort;
        this.minWorkingDurationMs = minWorkingDurationMs;
    }

    // The port may be changed by the same environment variable as for adb.
    private static int getAdbServerPort() {
        try {
            return Integer.parseInt(System.getenv("ANDROID_ADB_SERVER_PORT"));
        } catch (NumberFormatException e) {
            // not defined, or invalid
            return DEFAULT_ADB_SERVER_PORT;
        }
    }

    public void monitor() {
        while (true) {
            Exception e = trackDevices();
            Log.e(TAG, "Failed to monitor adb devices: " + e);
            // always wait before a new attempt, whatever the error is
            repairAdbDaemon(failures);
        }
    }

    // package-private for tests
    int getFailures() {
        return failures;
    }

    /**
     * Track the devices until the connection to the adb daemon is lost: this always ends with an error.
     */
    Exception trackDevices() {
        // Forget everything about the previous connection. In particular, if the adb daemon has been restarted, then all the tunnels are
        // lost, so all the devices must be considered as new ones, even if they have never been unplugged.
        socketBuffer.clear().flip();
        connectedDevices = new ArrayList<>();
        workingSince = null;
        try {
            connectAndTrackDevices();
            throw new IllegalStateException("The devices are not tracked anymore");
        } catch (Exception e) {
            if (workingSince != null && System.nanoTime() - workingSince >= TimeUnit.MILLISECONDS.toNanos(minWorkingDurationMs)) {
                // the adb daemon worked, this is the first failure
                failures = 0;
            }
            failures++;
            return e;
        }
    }

    private void connectAndTrackDevices() throws IOException {
        SocketChannel socketChannel = SocketChannel.open();
        try {
            socketChannel.connect(new InetSocketAddress(Inet4Address.getLoopbackAddress(), adbServerPort));
            trackDevicesOnChannel(socketChannel);
        } finally {
            socketChannel.close();
        }
    }

    private void trackDevicesOnChannel(ByteChannel channel) throws IOException {
        writeRequest(channel, TRACK_DEVICES_REQUEST);
        consumeOkay(channel);
        while (true) {
            String packet = nextPacket(channel);
            if (workingSince == null) {
                workingSince = System.nanoTime();
            }
            handlePacket(packet);
        }
    }

    private static void writeRequest(WritableByteChannel channel, String request) throws IOException {
        ByteBuffer requestBuffer = ByteBuffer.wrap(request.getBytes(StandardCharsets.US_ASCII));
        channel.write(requestBuffer);
    }

    // The daemon initially sends "OKAY" if it accepts the request, or "FAIL" followed by a message.
    private void consumeOkay(ReadableByteChannel channel) throws IOException {
        while (socketBuffer.remaining() < OKAY_SIZE) {
            fillBufferFrom(channel);
        }
        byte[] raw = new byte[OKAY_SIZE];
        socketBuffer.get(raw);
        String status = new String(raw, StandardCharsets.US_ASCII);
        if ("FAIL".equals(status)) {
            throw new IOException("ADB daemon refused to track the devices: " + nextPacket(channel));
        }
        if (!"OKAY".equals(status)) {
            throw new IOException("Unexpected response from ADB daemon: \"" + status + "\"");
        }
    }

    private String nextPacket(ReadableByteChannel channel) throws IOException {
        String packet;
        while ((packet = readPacket(socketBuffer)) == null) {
            // need more data
            fillBufferFrom(channel);
        }
        return packet;
    }

    private void fillBufferFrom(ReadableByteChannel channel) throws IOException {
        socketBuffer.compact();
        int r = channel.read(socketBuffer);
        socketBuffer.flip();
        if (r == -1) {
            throw new EOFException("ADB daemon closed the track-devices connexion");
        }
    }

    static String readPacket(ByteBuffer input) {
        if (input.remaining() < LENGTH_FIELD_SIZE) {
            return null;
        }
        // each packet contains 4 bytes representing the String length in hexa, followed by a list of device states, one per line;
        // each line contains: the device serial, `\t', the state, '\n'
        // for example: "00360123456789abcdef\tdevice\nfedcba9876543210\tunauthorized\n":
        //  - 0036 indicates that the data is 0x36 (54) bytes length
        //  - the device with serial 0123456789abcdef is connected
        //  - the device with serial fedcba9876543210 is unauthorized
        int start = input.position();
        byte[] lengthField = new byte[LENGTH_FIELD_SIZE];
        input.get(lengthField);
        int length = parseLength(lengthField);
        if (input.remaining() < length) {
            // not enough data (do not go back to the beginning of the buffer: it may contain previous packets)
            input.position(start);
            return null;
        }
        byte[] packet = new byte[length];
        input.get(packet);
        return new String(packet, StandardCharsets.UTF_8);
    }

    void handlePacket(String packet) {
        List<String> currentConnectedDevices = parseConnectedDevices(packet);
        for (String serial : currentConnectedDevices) {
            if (!connectedDevices.contains(serial)) {
                callback.onNewDeviceConnected(serial);
            }
        }
        connectedDevices = currentConnectedDevices;
    }

    private static List<String> parseConnectedDevices(String packet) {
        return Status.parseDevices(packet).stream()
                .filter((device) -> Status.DEVICE_READY.equals(device.state()))
                .map(Status.Device::serial)
                .collect(Collectors.toList());
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    private static int parseLength(byte[] data) {
        if (data.length < LENGTH_FIELD_SIZE) {
            throw new IllegalArgumentException("Length field must be at least 4 bytes length");
        }
        int result = 0;
        for (int i = 0; i < LENGTH_FIELD_SIZE; ++i) {
            int digit = Character.digit((char) data[i], 0x10);
            if (digit == -1) {
                throw new IllegalArgumentException("Cannot parse hexa length: \"" + new String(data, StandardCharsets.US_ASCII) + "\"");
            }
            result = (result << 4) + digit;
        }
        return result;
    }

    private static void repairAdbDaemon(int failures) {
        if (startAdbDaemon(failures)) {
            sleep(computeRetryDelay(RETRY_DELAY_ADB_DAEMON_OK, failures));
        } else {
            sleep(computeRetryDelay(RETRY_DELAY_ADB_DAEMON_KO, failures));
        }
    }

    // package-private for tests
    static long computeRetryDelay(long baseDelay, int failures) {
        int exponent = Math.min(5, Math.max(0, failures - 1));
        long factor = 1L << exponent;
        return Math.min(RETRY_DELAY_MAX, baseDelay * factor);
    }

    private static boolean startAdbDaemon(int failures) {
        Log.i(TAG, "Restarting adb deamon");
        try {
            Process process = new ProcessBuilder(AdbFinder.getAdb().path().toString(), "start-server")
                    .redirectOutput(ProcessBuilder.Redirect.INHERIT)
                    .redirectError(ProcessBuilder.Redirect.INHERIT).start();
            int exitCode = process.waitFor();
            if (exitCode != 0) {
                Log.e(TAG, "Could not restart adb daemon (exited on error)");
                return false;
            }
            return true;
        } catch (AdbFinder.AdbNotFoundException e) {
            // only explain where it has been searched once
            Log.e(TAG, "Could not restart adb daemon: " + (failures <= 1 ? e.getMessage() : "adb not found"));
            return false;
        } catch (InterruptedException | IOException e) {
            Log.e(TAG, "Could not restart adb daemon", e);
            return false;
        }
    }

    private static void sleep(long delay) {
        try {
            Thread.sleep(delay);
        } catch (InterruptedException e) {
            // should never happen
        }
    }
}
