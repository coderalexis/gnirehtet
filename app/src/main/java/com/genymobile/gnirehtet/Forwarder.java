/*
 * Copyright (C) 2017 Genymobile
 * Copyright (C) 2026 David MANZI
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

import android.net.VpnService;
import android.util.Log;

import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InterruptedIOException;
import java.io.OutputStream;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;

public class Forwarder {

    private static final ExecutorService EXECUTOR_SERVICE = Executors.newFixedThreadPool(3);

    private static final String TAG = Forwarder.class.getSimpleName();

    // IPPacketOutputStream does not accept more bytes at once
    static final int BUFSIZE = IPPacketOutputStream.MAX_IP_PACKET_LENGTH;

    private static final byte[] DUMMY_ADDRESS = {42, 42, 42, 42};
    private static final int DUMMY_PORT = 4242;
    private static final byte[] EMPTY_PACKET = new byte[0];

    private final FileDescriptor vpnFileDescriptor;
    private final PersistentRelayTunnel tunnel;
    private final boolean ipv6;

    private Future<?> deviceToTunnelFuture;
    private Future<?> tunnelToDeviceFuture;

    /**
     * Create a forwarder.
     *
     * @param vpnService        the VPN service
     * @param vpnFileDescriptor the VPN interface
     * @param listener          the listener to notify when the relay server is connected or disconnected
     * @param ipv6              whether the IPv6 packets must be forwarded to the relay server (otherwise, they are dropped)
     */
    public Forwarder(VpnService vpnService, FileDescriptor vpnFileDescriptor, RelayTunnelListener listener, boolean ipv6) {
        this.vpnFileDescriptor = vpnFileDescriptor;
        this.ipv6 = ipv6;
        tunnel = new PersistentRelayTunnel(vpnService, listener);
    }

    public void forward() {
        deviceToTunnelFuture = EXECUTOR_SERVICE.submit(new Runnable() {
            @Override
            public void run() {
                try {
                    forwardDeviceToTunnel();
                } catch (InterruptedIOException e) {
                    Log.d(TAG, "Device to tunnel interrupted");
                } catch (IOException e) {
                    Log.e(TAG, "Device to tunnel exception", e);
                }
            }
        });
        tunnelToDeviceFuture = EXECUTOR_SERVICE.submit(new Runnable() {
            @Override
            public void run() {
                try {
                    forwardTunnelToDevice();
                } catch (InterruptedIOException e) {
                    Log.d(TAG, "Tunnel to device interrupted");
                } catch (IOException e) {
                    Log.e(TAG, "Tunnel to device exception", e);
                }
            }
        });
    }

    public void stop() {
        tunnel.close();
        if (tunnelToDeviceFuture != null) {
            tunnelToDeviceFuture.cancel(true);
        }
        if (deviceToTunnelFuture != null) {
            deviceToTunnelFuture.cancel(true);
        }
        wakeUpReadWorkaround();
    }

    private void forwardDeviceToTunnel() throws IOException {
        Log.d(TAG, "Device to tunnel forwarding started");
        try (FileInputStream vpnInput = new FileInputStream(vpnFileDescriptor)) {
            forwardDeviceToTunnel(vpnInput, tunnel, ipv6);
        }
        Log.d(TAG, "Device to tunnel forwarding stopped");
    }

    private void forwardTunnelToDevice() throws IOException {
        Log.d(TAG, "Tunnel to device forwarding started");
        try (FileOutputStream vpnOutput = new FileOutputStream(vpnFileDescriptor)) {
            forwardTunnelToDevice(tunnel, vpnOutput);
        }
        Log.d(TAG, "Tunnel to device forwarding stopped");
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    static void forwardDeviceToTunnel(InputStream vpnInput, Tunnel tunnel, boolean ipv6) throws IOException {
        byte[] buffer = new byte[BUFSIZE];
        boolean unexpectedVersionLogged = false;
        while (true) {
            // blocking read (of exactly one packet)
            int r = vpnInput.read(buffer);
            if (r == -1) {
                Log.d(TAG, "VPN closed");
                break;
            }
            if (r > 0) {
                int version = (buffer[0] & 0xf0) >> 4;
                if (version == 4 || (version == 6 && ipv6)) {
                    // blocking send
                    tunnel.send(buffer, r);
                } else if (!unexpectedVersionLogged) {
                    // see <https://github.com/Genymobile/gnirehtet/issues/69>
                    // The system keeps sending IPv6 packets (several per second) even if the VPN has no IPv6 address, but
                    // the relay server may not support them: log only the first one.
                    Log.w(TAG, "Dropping packets with unexpected IP version: " + version + " (logged only once)");
                    unexpectedVersionLogged = true;
                }
            } else {
                Log.d(TAG, "Empty read");
            }
        }
    }

    static void forwardTunnelToDevice(PersistentRelayTunnel tunnel, OutputStream vpnOutput) throws IOException {
        IPPacketOutputStream packetOutputStream = new IPPacketOutputStream(vpnOutput);

        byte[] buffer = new byte[BUFSIZE];
        while (true) {
            // blocking receive
            int w = tunnel.receive(buffer);
            if (w == -1) {
                Log.d(TAG, "Tunnel closed");
                break;
            }
            if (w == PersistentRelayTunnel.RECONNECTED) {
                // the end of the last packet of the previous connection will never be received
                packetOutputStream.reset();
                continue;
            }
            try {
                // blocking write
                packetOutputStream.write(buffer, 0, w);
            } catch (InvalidPacketException e) {
                // The boundaries of the next packets are unknown: start again from a new connection
                Log.e(TAG, "Unexpected data received from the relay server, reconnecting", e);
                tunnel.reconnect();
            }
        }
    }

    /**
     * Neither vpnInterface.close() nor vpnInputStream.close() wake up a blocking
     * vpnInputStream.read().
     * <p>
     * Therefore, we need to make Android send a packet to the VPN interface (here by sending a UDP
     * packet), so that any blocking read will be woken up.
     * <p>
     * Since the tunnel is closed at this point, it will never reach the network.
     */
    private void wakeUpReadWorkaround() {
        // network actions may not be called from the main thread
        EXECUTOR_SERVICE.execute(new Runnable() {
            @Override
            public void run() {
                try (DatagramSocket socket = new DatagramSocket()) {
                    InetAddress dummyAddr = InetAddress.getByAddress(DUMMY_ADDRESS);
                    DatagramPacket packet = new DatagramPacket(EMPTY_PACKET, 0, dummyAddr, DUMMY_PORT);
                    socket.send(packet);
                } catch (IOException e) {
                    // ignore
                }
            }
        });
    }
}
