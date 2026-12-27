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
import java.io.InputStream;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.Deque;

@SuppressWarnings("checkstyle:MagicNumber")
public class TestForwarder {

    /**
     * Tunnel receiving predefined chunks.
     */
    private static final class FakeTunnel extends PersistentRelayTunnel {
        private final Deque<byte[]> chunks = new ArrayDeque<>();
        private final ByteArrayOutputStream sent = new ByteArrayOutputStream();
        private int reconnections;

        private FakeTunnel(byte[]... chunks) {
            super(null, null);
            this.chunks.addAll(Arrays.asList(chunks));
        }

        @Override
        public void send(byte[] packet, int len) {
            sent.write(packet, 0, len);
        }

        @Override
        public int receive(byte[] packet) {
            if (chunks.isEmpty()) {
                return -1;
            }
            byte[] chunk = chunks.remove();
            // an empty chunk represents a new connection
            System.arraycopy(chunk, 0, packet, 0, chunk.length);
            return chunk.length;
        }

        @Override
        public void reconnect() {
            ++reconnections;
            // skip the data which belong to the current connection
            while (!chunks.isEmpty() && chunks.peek().length != RECONNECTED) {
                chunks.remove();
            }
        }
    }

    /**
     * VPN interface: exactly one packet is returned by read().
     */
    private static final class FakeVpnInput extends InputStream {
        private final Deque<byte[]> packets = new ArrayDeque<>();

        private FakeVpnInput(byte[]... packets) {
            this.packets.addAll(Arrays.asList(packets));
        }

        @Override
        public int read() {
            throw new UnsupportedOperationException();
        }

        @Override
        public int read(byte[] b) {
            if (packets.isEmpty()) {
                return -1;
            }
            byte[] packet = packets.remove();
            System.arraycopy(packet, 0, b, 0, packet.length);
            return packet.length;
        }
    }

    private static byte[] createPacket(int version, int length) {
        byte[] packet = new byte[length];
        Arrays.fill(packet, (byte) length);
        packet[0] = (byte) (version << 4 | 5);
        int lengthField = version == 6 ? length - 40 : length;
        int lengthOffset = version == 6 ? 4 : 2;
        packet[lengthOffset] = (byte) (lengthField >>> 8);
        packet[lengthOffset + 1] = (byte) lengthField;
        return packet;
    }

    private static byte[] concat(byte[]... arrays) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        for (byte[] array : arrays) {
            bos.write(array);
        }
        return bos.toByteArray();
    }

    @Test
    public void testReadBufferFitsInOneWritablePacket() throws IOException {
        Assert.assertTrue("Forwarder.BUFSIZE must not exceed the largest write IPPacketOutputStream accepts",
                Forwarder.BUFSIZE <= IPPacketOutputStream.MAX_IP_PACKET_LENGTH);

        byte[] packet = createPacket(6, Forwarder.BUFSIZE);
        ByteArrayOutputStream target = new ByteArrayOutputStream();
        new IPPacketOutputStream(target).write(packet, 0, packet.length);

        Assert.assertEquals(packet.length, target.size());
    }

    @Test
    public void testTunnelToDeviceFullReads() throws IOException {
        // every read fills the whole buffer, so the packets are split at arbitrary positions
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        for (int i = 0; i < 40; ++i) {
            bos.write(createPacket(i % 2 == 0 ? 4 : 6, 16384 - i));
        }
        byte[] stream = bos.toByteArray();
        FakeTunnel tunnel = new FakeTunnel();
        for (int i = 0; i < stream.length; i += Forwarder.BUFSIZE) {
            tunnel.chunks.add(Arrays.copyOfRange(stream, i, Math.min(i + Forwarder.BUFSIZE, stream.length)));
        }

        ByteArrayOutputStream vpnOutput = new ByteArrayOutputStream();
        Forwarder.forwardTunnelToDevice(tunnel, vpnOutput);
        Assert.assertArrayEquals(stream, vpnOutput.toByteArray());
        Assert.assertEquals(0, tunnel.reconnections);
    }

    @Test
    public void testTunnelToDeviceReconnection() throws IOException {
        // the first connection is interrupted in the middle of a packet
        byte[] first = createPacket(4, 100);
        byte[] second = createPacket(6, 200);
        FakeTunnel tunnel = new FakeTunnel(first, Arrays.copyOf(first, 99), new byte[0], second, first);

        ByteArrayOutputStream vpnOutput = new ByteArrayOutputStream();
        Forwarder.forwardTunnelToDevice(tunnel, vpnOutput);
        Assert.assertArrayEquals(concat(first, second, first), vpnOutput.toByteArray());
        Assert.assertEquals(0, tunnel.reconnections);
    }

    @Test
    public void testTunnelToDeviceInvalidData() throws IOException {
        // after invalid data, the tunnel must be reconnected, and nothing more must be read from the current connection
        byte[] valid = createPacket(4, 100);
        byte[] garbage = {0x12, 0x34};
        FakeTunnel tunnel = new FakeTunnel(concat(valid, garbage), valid, new byte[0], valid, valid);

        ByteArrayOutputStream vpnOutput = new ByteArrayOutputStream();
        Forwarder.forwardTunnelToDevice(tunnel, vpnOutput);
        Assert.assertArrayEquals(concat(valid, valid, valid), vpnOutput.toByteArray());
        Assert.assertEquals(1, tunnel.reconnections);
    }

    @Test
    public void testDeviceToTunnelIPv6Disabled() throws IOException {
        // the relay server may not support IPv6
        byte[] ipv4 = createPacket(4, 100);
        byte[] ipv6 = createPacket(6, 200);
        FakeTunnel tunnel = new FakeTunnel();
        Forwarder.forwardDeviceToTunnel(new FakeVpnInput(ipv6, ipv4, ipv6, ipv4), tunnel, false);
        Assert.assertArrayEquals(concat(ipv4, ipv4), tunnel.sent.toByteArray());
    }

    @Test
    public void testDeviceToTunnelIPv6Enabled() throws IOException {
        byte[] ipv4 = createPacket(4, 100);
        byte[] ipv6 = createPacket(6, 200);
        byte[] invalid = {(byte) 0x80, 1, 2, 3};
        FakeTunnel tunnel = new FakeTunnel();
        Forwarder.forwardDeviceToTunnel(new FakeVpnInput(ipv6, invalid, ipv4), tunnel, true);
        Assert.assertArrayEquals(concat(ipv6, ipv4), tunnel.sent.toByteArray());
    }
}
