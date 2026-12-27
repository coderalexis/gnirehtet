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
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

@SuppressWarnings("checkstyle:MagicNumber")
public class TestIPPacketOutputSteam {

    /**
     * Record the packets, and check that they are written one at a time.
     */
    private static final class CapturingOutputStream extends OutputStream {
        private final List<byte[]> packets = new ArrayList<>();

        @Override
        public void write(byte[] b, int off, int len) {
            packets.add(Arrays.copyOfRange(b, off, off + len));
        }

        @Override
        public void write(int b) {
            throw new AssertionError("Packets must be written individually to the target");
        }

        private void assertPackets(byte[]... expected) {
            Assert.assertEquals(expected.length, packets.size());
            for (int i = 0; i < expected.length; ++i) {
                Assert.assertArrayEquals("Packet #" + i + " must be identical", expected[i], packets.get(i));
            }
        }
    }

    private static byte[] createIPv4Packet(int length) {
        ByteBuffer buffer = ByteBuffer.allocate(length);
        for (int i = 20; i < length; ++i) {
            buffer.put(i, (byte) i);
        }
        buffer.put((byte) ((4 << 4) | 5)); // versionAndIHL
        buffer.put((byte) 0); // ToS
        buffer.putShort((short) length); // total length
        buffer.putInt(0); // IdFlagsFragmentOffset
        buffer.put((byte) 64); // TTL
        buffer.put((byte) 17); // protocol (UDP)
        return buffer.array();
    }

    private static byte[] createIPv6Packet(int length) {
        ByteBuffer buffer = ByteBuffer.allocate(length);
        for (int i = 40; i < length; ++i) {
            buffer.put(i, (byte) i);
        }
        buffer.put((byte) (6 << 4)); // version
        buffer.put((byte) 0);
        buffer.putShort((short) 0); // flow label
        buffer.putShort((short) (length - 40)); // payload length
        buffer.put((byte) 59); // no next header
        buffer.put((byte) 64); // hop limit
        return buffer.array();
    }

    private static byte[] concat(byte[]... arrays) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        for (byte[] array : arrays) {
            bos.write(array);
        }
        return bos.toByteArray();
    }

    private ByteBuffer createMockPacket() {
        ByteBuffer buffer = ByteBuffer.allocate(32);
        writeMockPacketTo(buffer);
        buffer.flip();
        return buffer;
    }

    private void writeMockPacketTo(ByteBuffer buffer) {
        buffer.put((byte) ((4 << 4) | 5)); // versionAndIHL
        buffer.put((byte) 0); // ToS
        buffer.putShort((short) 32); // total length 20 + 8 + 4
        buffer.putInt(0); // IdFlagsFragmentOffset
        buffer.put((byte) 0); // TTL
        buffer.put((byte) 17); // protocol (UDP)
        buffer.putShort((short) 0); // checksum
        buffer.putInt(0x12345678); // source address
        buffer.putInt(0x42424242); // destination address

        buffer.putShort((short) 1234); // source port
        buffer.putShort((short) 5678); // destination port
        buffer.putShort((short) 12); // length
        buffer.putShort((short) 0); // checksum

        buffer.putInt(0x11223344); // payload
    }

    @Test
    public void testSimplePacket() throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(bos);

        byte[] rawPacket = createMockPacket().array();

        pos.write(rawPacket, 0, 14);
        Assert.assertEquals("Partial packet should not be written", 0, bos.size());

        pos.write(rawPacket, 14, 14);
        Assert.assertEquals("Partial packet should not be written", 0, bos.size());

        pos.write(rawPacket, 28, 4);
        Assert.assertEquals("Complete packet should be written", 32, bos.size());

        byte[] result = bos.toByteArray();
        Assert.assertTrue("Resulting array must be identical", Arrays.equals(rawPacket, result));
    }

    @Test
    public void testSeveralPacketsAtOnce() throws IOException {
        class CountingOutputStream extends ByteArrayOutputStream {
            private int packetCount;

            @Override
            public void write(byte[] b, int off, int len) {
                super.write(b, off, len);
                ++packetCount;
            }
        }
        CountingOutputStream cos = new CountingOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(cos);

        ByteBuffer buffer = ByteBuffer.allocate(3 * 32);
        for (int i = 0; i < 3; ++i) {
            writeMockPacketTo(buffer);
        }
        byte[] rawPackets = buffer.array();

        pos.write(rawPackets, 0, 70); // 2 packets + 6 bytes
        Assert.assertEquals("Exactly 2 packets should have been written", 64, cos.size());
        Assert.assertEquals("Packets should be written individually to the target", 2, cos.packetCount);

        pos.write(rawPackets, 70, 26);
        Assert.assertEquals("Exactly 3 packets should have been written", 96, cos.size());
        Assert.assertEquals("Packets should be written individually to the target", 3, cos.packetCount);
    }

    @Test
    public void testMaximumIPv6Packet() throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(bos);

        int packetLength = 40 + 65535;
        byte[] rawPacket = createIPv6Packet(packetLength);
        pos.write(rawPacket, 0, rawPacket.length);
        Assert.assertEquals("Maximum IPv6 packet should be written", packetLength, bos.size());
        Assert.assertArrayEquals("Resulting array must be identical", rawPacket, bos.toByteArray());
    }

    @Test
    public void testReadPacketLength() throws IOException {
        ByteBuffer ipv6 = ByteBuffer.wrap(createIPv6Packet(40 + 65535));
        Assert.assertEquals(40 + 65535, IPPacketOutputStream.readPacketLength(ipv6));
        ipv6.limit(6); // just enough to read the payload length
        Assert.assertEquals(40 + 65535, IPPacketOutputStream.readPacketLength(ipv6));
        ipv6.limit(5);
        Assert.assertEquals(-1, IPPacketOutputStream.readPacketLength(ipv6));
        Assert.assertEquals(40, IPPacketOutputStream.readPacketLength(ByteBuffer.wrap(createIPv6Packet(40))));

        ByteBuffer ipv4 = ByteBuffer.wrap(createIPv4Packet(65535));
        Assert.assertEquals(65535, IPPacketOutputStream.readPacketLength(ipv4));
        ipv4.limit(4); // just enough to read the total length
        Assert.assertEquals(65535, IPPacketOutputStream.readPacketLength(ipv4));
        ipv4.limit(3);
        Assert.assertEquals(-1, IPPacketOutputStream.readPacketLength(ipv4));
        ipv4.limit(0);
        Assert.assertEquals(-1, IPPacketOutputStream.readPacketLength(ipv4));
        Assert.assertEquals(20, IPPacketOutputStream.readPacketLength(ByteBuffer.wrap(createIPv4Packet(20))));
    }

    @Test
    public void testInterleavedPacketsByteByByte() throws IOException {
        CapturingOutputStream cos = new CapturingOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(cos);

        byte[][] packets = {createIPv4Packet(33), createIPv6Packet(77), createIPv6Packet(40), createIPv4Packet(20), createIPv6Packet(1300)};
        byte[] stream = concat(packets);
        for (int i = 0; i < stream.length; ++i) {
            if (i % 2 == 0) {
                pos.write(stream, i, 1);
            } else {
                pos.write(stream[i]);
            }
        }
        cos.assertPackets(packets);
    }

    @Test
    public void testPartialReadsOfEverySize() throws IOException {
        byte[][] packets = {createIPv6Packet(48), createIPv4Packet(28), createIPv4Packet(41), createIPv6Packet(61)};
        byte[] stream = concat(packets);
        for (int chunk = 1; chunk <= stream.length; ++chunk) {
            CapturingOutputStream cos = new CapturingOutputStream();
            IPPacketOutputStream pos = new IPPacketOutputStream(cos);
            for (int i = 0; i < stream.length; i += chunk) {
                pos.write(stream, i, Math.min(chunk, stream.length - i));
            }
            cos.assertPackets(packets);
        }
    }

    @Test
    public void testLargeReadAfterLargestPartialPacket() throws IOException {
        // the worst case for the size of the buffer
        CapturingOutputStream cos = new CapturingOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(cos);
        byte[] packet = createIPv6Packet(IPPacketOutputStream.MAX_IP_PACKET_LENGTH);
        byte[] stream = concat(packet, packet, packet);
        pos.write(stream, 0, packet.length - 1);
        cos.assertPackets();
        pos.write(stream, packet.length - 1, IPPacketOutputStream.MAX_IP_PACKET_LENGTH);
        cos.assertPackets(packet);
        pos.write(stream, 2 * packet.length - 1, IPPacketOutputStream.MAX_IP_PACKET_LENGTH);
        cos.assertPackets(packet, packet);
        pos.write(stream, 3 * packet.length - 1, 1);
        cos.assertPackets(packet, packet, packet);
    }

    private static void assertInvalid(byte[] data) throws IOException {
        CapturingOutputStream cos = new CapturingOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(cos);
        byte[] valid = createIPv6Packet(60);
        pos.write(valid, 0, valid.length);
        try {
            pos.write(data, 0, data.length);
            Assert.fail("The packet is invalid, so it must throw");
        } catch (InvalidPacketException e) {
            // expected
        }

        // once reset, the stream is usable again
        pos.reset();
        pos.write(valid, 0, valid.length);
        cos.assertPackets(valid, valid);
    }

    @Test
    public void testInvalidVersion() throws IOException {
        for (int version = 0; version < 16; ++version) {
            if (version != 4 && version != 6) {
                assertInvalid(new byte[] {(byte) (version << 4)});
            }
        }
    }

    @Test
    public void testInvalidIPv4Length() throws IOException {
        for (int length = 0; length < 20; ++length) {
            byte[] data = createIPv4Packet(20);
            data[3] = (byte) length;
            assertInvalid(data);
        }
    }

    @Test
    public void testResetForgetsPartialPacket() throws IOException {
        CapturingOutputStream cos = new CapturingOutputStream();
        IPPacketOutputStream pos = new IPPacketOutputStream(cos);
        byte[] first = createIPv4Packet(100);
        byte[] second = createIPv6Packet(100);
        pos.write(first, 0, 99);
        pos.reset();
        pos.write(second, 0, second.length);
        cos.assertPackets(second);
    }
}
