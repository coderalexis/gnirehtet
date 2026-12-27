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

package com.genymobile.gnirehtet.relay;

import org.junit.Assert;
import org.junit.Test;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.Channels;
import java.nio.channels.ReadableByteChannel;
import java.util.Arrays;

@SuppressWarnings("checkstyle:MagicNumber")
public class IPv4PacketBufferTest {

    private static ByteBuffer createMockPacket() {
        ByteBuffer buffer = ByteBuffer.allocate(32);
        writeMockPacketTo(buffer);
        buffer.flip();
        return buffer;
    }

    private static void writeMockPacketTo(ByteBuffer buffer) {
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

    private static ReadableByteChannel contentToChannel(ByteBuffer buffer) {
        ByteArrayInputStream bis = new ByteArrayInputStream(buffer.array(), buffer.arrayOffset() + buffer.position(), buffer.limit());
        return Channels.newChannel(bis);
    }

    @Test
    public void testParseIPv4PacketBuffer() throws IOException {
        ByteBuffer buffer = createMockPacket();

        IPv4PacketBuffer packetBuffer = new IPv4PacketBuffer();

        packetBuffer.readFrom(contentToChannel(buffer));

        IPv4Packet packet = packetBuffer.asIPv4Packet();
        Assert.assertNotNull(packet);

        checkPacketHeaders(packet);
    }

    @Test
    public void testParseFragmentedIPv4PacketBuffer() throws IOException {
        ByteBuffer buffer = createMockPacket();

        IPv4PacketBuffer packetBuffer = new IPv4PacketBuffer();

        // onReadable the first 14 bytes
        buffer.limit(14);
        packetBuffer.readFrom(contentToChannel(buffer));

        Assert.assertNull(packetBuffer.asIPv4Packet());

        // onReadable the remaining
        buffer.limit(32).position(14);
        packetBuffer.readFrom(contentToChannel(buffer));

        IPv4Packet packet = packetBuffer.asIPv4Packet();
        Assert.assertNotNull(packet);

        checkPacketHeaders(packet);
    }

    private static ByteBuffer createMockPackets() {
        ByteBuffer buffer = ByteBuffer.allocate(32 * 3);
        for (int i = 0; i < 3; ++i) {
            writeMockPacketTo(buffer);
        }
        buffer.flip();
        return buffer;
    }

    @Test
    public void testMultiPackets() throws IOException {
        ByteBuffer buffer = createMockPackets();

        IPv4PacketBuffer packetBuffer = new IPv4PacketBuffer();
        packetBuffer.readFrom(contentToChannel(buffer));

        for (int i = 0; i < 3; ++i) {
            IPv4Packet packet = packetBuffer.asIPv4Packet();
            Assert.assertNotNull(packet);
            checkPacketHeaders(packet);
            packetBuffer.next();
        }

        // after the 3 packets have been consumed, there is nothing left
        Assert.assertNull(packetBuffer.asIPv4Packet());
    }

    private static void assertInvalidAfterFirstPacket(byte... invalidData) throws IOException {
        ByteBuffer buffer = ByteBuffer.allocate(32 + invalidData.length);
        writeMockPacketTo(buffer);
        buffer.put(invalidData);
        buffer.flip();

        IPv4PacketBuffer packetBuffer = new IPv4PacketBuffer();
        packetBuffer.readFrom(contentToChannel(buffer));
        // the packets preceding the invalid data are valid
        checkPacketHeaders(packetBuffer.asIPv4Packet());
        packetBuffer.next();
        try {
            packetBuffer.asIPv4Packet();
            Assert.fail("The data are invalid, so it must throw");
        } catch (IOException e) {
            // expected
        }
    }

    @Test
    public void testInvalidVersion() throws IOException {
        for (int version = 0; version < 16; ++version) {
            // the IPv6 packets are ignored
            if (version != 4 && version != 6) {
                assertInvalidAfterFirstPacket((byte) (version << 4));
            }
        }
    }

    @Test
    public void testInvalidLength() throws IOException {
        for (int length = 0; length < 20; ++length) {
            assertInvalidAfterFirstPacket((byte) 0x45, (byte) 0, (byte) 0, (byte) length);
        }
    }

    private static byte[] createIPv6Packet(int payloadLength) {
        ByteBuffer packet = ByteBuffer.allocate(40 + payloadLength);
        // the payload looks like an invalid header, to detect any error about the length
        Arrays.fill(packet.array(), (byte) 0xff);
        packet.putInt(6 << 28).putShort((short) payloadLength).put((byte) 17).put((byte) 64);
        return packet.array();
    }

    // Read the whole stream, by chunks, and return the number of IPv4 packets it contains.
    private static int countIPv4Packets(byte[] stream, int chunkSize) throws IOException {
        IPv4PacketBuffer packetBuffer = new IPv4PacketBuffer();
        int count = 0;
        int position = 0;
        while (position < stream.length) {
            ByteBuffer chunk = ByteBuffer.wrap(stream, position, Math.min(chunkSize, stream.length - position)).slice();
            int r = packetBuffer.readFrom(contentToChannel(chunk));
            Assert.assertTrue("The buffer must never be full", r > 0);
            position += r;
            IPv4Packet packet;
            while ((packet = packetBuffer.asIPv4Packet()) != null) {
                checkPacketHeaders(packet);
                packetBuffer.next();
                ++count;
            }
        }
        return count;
    }

    @Test
    public void testIPv6PacketsAreIgnored() throws IOException {
        // the largest one does not fit in the buffer
        for (int payloadLength : new int[] {0, 1, 8, 1400, 65495, 65535}) {
            byte[] ipv6Packet = createIPv6Packet(payloadLength);
            ByteBuffer stream = ByteBuffer.allocate(5 * ipv6Packet.length + 3 * 32);
            stream.put(ipv6Packet);
            writeMockPacketTo(stream);
            stream.put(ipv6Packet).put(ipv6Packet);
            writeMockPacketTo(stream);
            writeMockPacketTo(stream);
            stream.put(ipv6Packet).put(ipv6Packet);
            for (int chunkSize : new int[] {1, 5, 7, 39, 41, 1000, 0x10000}) {
                Assert.assertEquals(3, countIPv4Packets(stream.array(), chunkSize));
            }
        }
    }

    @Test
    public void testInvalidDataAfterIPv6Packet() throws IOException {
        // the start of the next packet is known, but it is invalid
        byte[] stream = Arrays.copyOf(createIPv6Packet(100), 141);
        stream[140] = 0x12;
        try {
            countIPv4Packets(stream, stream.length);
            Assert.fail("The data are invalid, so it must throw");
        } catch (IOException e) {
            // expected
        }
    }

    private static void checkPacketHeaders(IPv4Packet packet) {
        IPv4Header ipv4Header = packet.getIpv4Header();
        Assert.assertEquals(20, ipv4Header.getHeaderLength());
        Assert.assertEquals(32, ipv4Header.getTotalLength());
        Assert.assertEquals(IPv4Header.Protocol.UDP, ipv4Header.getProtocol());
        Assert.assertEquals(0x12345678, ipv4Header.getSource());
        Assert.assertEquals(0x42424242, ipv4Header.getDestination());

        UDPHeader udpHeader = (UDPHeader) packet.getTransportHeader();
        Assert.assertEquals(8, udpHeader.getHeaderLength());
        Assert.assertEquals(1234, udpHeader.getSourcePort());
        Assert.assertEquals(5678, udpHeader.getDestinationPort());
    }
}
