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

import org.junit.Assert;
import org.junit.Test;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InterruptedIOException;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.Deque;

@SuppressWarnings("checkstyle:MagicNumber")
public class TestPersistentRelayTunnel {

    /**
     * Connection to the relay server receiving predefined chunks, then failing.
     */
    private static final class FakeTunnel implements Tunnel {
        private final Deque<byte[]> chunks = new ArrayDeque<>();
        private final boolean eof;
        private final ByteArrayOutputStream sent = new ByteArrayOutputStream();
        private boolean failOnSend;
        private boolean closed;

        /**
         * @param eof whether the end of the stream is reported after the last chunk, instead of an error
         */
        private FakeTunnel(boolean eof, byte[]... chunks) {
            this.eof = eof;
            this.chunks.addAll(Arrays.asList(chunks));
        }

        @Override
        public void send(byte[] packet, int len) throws IOException {
            if (closed || failOnSend) {
                throw new IOException("Broken pipe (test)");
            }
            sent.write(packet, 0, len);
        }

        @Override
        public int receive(byte[] packet) throws IOException {
            if (closed || chunks.isEmpty()) {
                if (eof) {
                    return -1;
                }
                throw new IOException("Connection reset (test)");
            }
            byte[] chunk = chunks.remove();
            System.arraycopy(chunk, 0, packet, 0, chunk.length);
            return chunk.length;
        }

        @Override
        public void close() {
            closed = true;
        }
    }

    /**
     * Provide the tunnels one after the other, without any delay. Once they are all closed, the calling thread is interrupted.
     */
    private static final class FakeProvider extends RelayTunnelProvider {
        private final Deque<FakeTunnel> tunnels = new ArrayDeque<>();

        private FakeProvider(FakeTunnel... tunnels) {
            super(null, null);
            this.tunnels.addAll(Arrays.asList(tunnels));
        }

        @Override
        public Tunnel getCurrentTunnel() throws InterruptedException {
            if (tunnels.isEmpty()) {
                throw new InterruptedException("No more tunnels");
            }
            return tunnels.peek();
        }

        @Override
        public void invalidateTunnel() {
            if (!tunnels.isEmpty()) {
                tunnels.remove().close();
            }
        }

        @Override
        public void invalidateTunnel(Tunnel tunnelToInvalidate) {
            if (tunnels.peek() == tunnelToInvalidate) {
                invalidateTunnel();
            }
        }
    }

    private static byte[] createIPv4Packet(int length) {
        byte[] packet = new byte[length];
        Arrays.fill(packet, (byte) length);
        packet[0] = 0x45;
        packet[2] = 0;
        packet[3] = (byte) length;
        return packet;
    }

    private static void assertReceived(byte[] expected, PersistentRelayTunnel tunnel) throws IOException {
        byte[] buffer = new byte[1000];
        int r = tunnel.receive(buffer);
        Assert.assertArrayEquals(expected, Arrays.copyOf(buffer, r));
    }

    private static void assertReconnected(PersistentRelayTunnel tunnel) throws IOException {
        Assert.assertEquals(PersistentRelayTunnel.RECONNECTED, tunnel.receive(new byte[1000]));
    }

    private static void testReceiveAfterFailure(boolean eof) throws IOException {
        FakeTunnel first = new FakeTunnel(eof, new byte[] {1, 2}, new byte[] {3});
        FakeTunnel second = new FakeTunnel(eof, new byte[] {4, 5}, new byte[] {6});
        PersistentRelayTunnel tunnel = new PersistentRelayTunnel(new FakeProvider(first, second));

        // the first connection is not a reconnection
        assertReceived(new byte[] {1, 2}, tunnel);
        assertReceived(new byte[] {3}, tunnel);
        // reported exactly once, before any data of the new connection
        assertReconnected(tunnel);
        Assert.assertTrue(first.closed);
        assertReceived(new byte[] {4, 5}, tunnel);
        assertReceived(new byte[] {6}, tunnel);
    }

    @Test
    public void testReconnectionAfterEof() throws IOException {
        testReceiveAfterFailure(true);
    }

    @Test
    public void testReconnectionAfterError() throws IOException {
        testReceiveAfterFailure(false);
    }

    @Test
    public void testReconnectionTriggeredBySend() throws IOException {
        // the sending thread detects the failure first, so receive() never fails
        FakeTunnel first = new FakeTunnel(false, new byte[] {1, 2}, new byte[] {3});
        first.failOnSend = true;
        FakeTunnel second = new FakeTunnel(false, new byte[] {4, 5});
        PersistentRelayTunnel tunnel = new PersistentRelayTunnel(new FakeProvider(first, second));

        assertReceived(new byte[] {1, 2}, tunnel);
        tunnel.send(new byte[] {42}, 1);
        Assert.assertArrayEquals(new byte[] {42}, second.sent.toByteArray());
        assertReconnected(tunnel);
        assertReceived(new byte[] {4, 5}, tunnel);
    }

    @Test
    public void testExplicitReconnection() throws IOException {
        FakeTunnel first = new FakeTunnel(false, new byte[] {1, 2}, new byte[] {3});
        FakeTunnel second = new FakeTunnel(false, new byte[] {4, 5});
        PersistentRelayTunnel tunnel = new PersistentRelayTunnel(new FakeProvider(first, second));

        assertReceived(new byte[] {1, 2}, tunnel);
        tunnel.reconnect();
        assertReconnected(tunnel);
        assertReceived(new byte[] {4, 5}, tunnel);
    }

    @Test
    public void testPartialPacketIsDiscarded() throws IOException {
        // the first connection is interrupted in the middle of a packet
        byte[] packet = createIPv4Packet(100);
        byte[] otherPacket = createIPv4Packet(60);
        FakeTunnel first = new FakeTunnel(false, packet, Arrays.copyOf(packet, 70));
        FakeTunnel second = new FakeTunnel(false, otherPacket, packet);
        PersistentRelayTunnel tunnel = new PersistentRelayTunnel(new FakeProvider(first, second));

        ByteArrayOutputStream vpnOutput = new ByteArrayOutputStream();
        try {
            Forwarder.forwardTunnelToDevice(tunnel, vpnOutput);
            Assert.fail("There are no more tunnels, so it must throw");
        } catch (InterruptedIOException e) {
            // expected, clear the interrupted status
            Assert.assertTrue(Thread.interrupted());
        }

        ByteArrayOutputStream expected = new ByteArrayOutputStream();
        expected.write(packet);
        expected.write(otherPacket);
        expected.write(packet);
        Assert.assertArrayEquals(expected.toByteArray(), vpnOutput.toByteArray());
    }
}
