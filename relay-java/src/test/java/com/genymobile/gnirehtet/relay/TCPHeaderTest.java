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
import org.junit.Ignore;
import org.junit.Test;

import java.nio.ByteBuffer;

@SuppressWarnings("checkstyle:MagicNumber")
public class TCPHeaderTest {

    private static ByteBuffer createMockPacket() {
        ByteBuffer buffer = ByteBuffer.allocate(64);

        buffer.put((byte) ((4 << 4) | 5)); // versionAndIHL
        buffer.put((byte) 0); // ToS
        buffer.putShort((short) 44); // total length 20 + 20 + 4
        buffer.putInt(0); // IdFlagsFragmentOffset
        buffer.put((byte) 0); // TTL
        buffer.put((byte) 6); // protocol (TCP)
        buffer.putShort((short) 0); // checksum
        buffer.putInt(0x12345678); // source address
        buffer.putInt(0xa2a24242); // destination address

        buffer.putShort((short) 0x1234); // source port
        buffer.putShort((short) 0x5678); // destination port
        buffer.putInt(0x111); // sequence number
        buffer.putInt(0x222); // acknowledgment number
        buffer.putShort((short) (5 << 12)); // data offset + flags(0)
        buffer.putShort((short) 0); // window (don't care for these tests)
        buffer.putShort((short) 0); // checksum
        buffer.putShort((short) 0); // urgent pointer

        buffer.putInt(0x1122eeff); // payload

        return buffer;
    }

    private static ByteBuffer createMockOddPacket() {
        ByteBuffer buffer = ByteBuffer.allocate(64);

        buffer.put((byte) ((4 << 4) | 5)); // versionAndIHL
        buffer.put((byte) 0); // ToS
        buffer.putShort((short) 45); // total length 20 + 20 + 5
        buffer.putInt(0); // IdFlagsFragmentOffset
        buffer.put((byte) 0); // TTL
        buffer.put((byte) 6); // protocol (TCP)
        buffer.putShort((short) 0); // checksum
        buffer.putInt(0x12345678); // source address
        buffer.putInt(0xa2a24242); // destination address

        buffer.putShort((short) 0x1234); // source port
        buffer.putShort((short) 0x5678); // destination port
        buffer.putInt(0x111); // sequence number
        buffer.putInt(0x222); // acknowledgment number
        buffer.putShort((short) (5 << 12)); // data offset + flags(0)
        buffer.putShort((short) 0); // window (don't care for these tests)
        buffer.putShort((short) 0); // checksum
        buffer.putShort((short) 0); // urgent pointer

        // payload
        buffer.putInt(0x1122eeff);
        buffer.put((byte) 0x88);

        return buffer;
    }

    private static ByteBuffer createMockTCPHeader() {
        ByteBuffer buffer = ByteBuffer.allocate(20);

        buffer.putShort((short) 0x1234); // source port
        buffer.putShort((short) 0x5678); // destination port
        buffer.putInt(0x111); // sequence number
        buffer.putInt(0x222); // acknowledgment number
        buffer.putShort((short) (5 << 12)); // data offset + flags(0)
        buffer.putShort((short) 0); // window (don't care for these tests)
        buffer.putShort((short) 0); // checksum
        buffer.putShort((short) 0); // urgent pointer

        buffer.flip();
        return buffer;
    }

    @Test
    public void testEditHeaders() {
        ByteBuffer buffer = createMockTCPHeader();
        TCPHeader header = new TCPHeader(buffer);

        header.setSourcePort(1111);
        header.setDestinationPort(2222);
        header.setSequenceNumber(300);
        header.setAcknowledgementNumber(101);
        header.setFlags(TCPHeader.FLAG_FIN | TCPHeader.FLAG_ACK);

        Assert.assertEquals(1111, header.getSourcePort());
        Assert.assertEquals(2222, header.getDestinationPort());
        Assert.assertEquals(300, header.getSequenceNumber());
        Assert.assertEquals(101, header.getAcknowledgementNumber());
        Assert.assertEquals(TCPHeader.FLAG_FIN | TCPHeader.FLAG_ACK, header.getFlags());

        // assert the buffer has been modified
        int sourcePort = Short.toUnsignedInt(buffer.getShort(0));
        int destinationPort = Short.toUnsignedInt(buffer.getShort(2));
        int sequenceNumber = buffer.getInt(4);
        int acknowledgementNumber = buffer.getInt(8);
        short dataOffsetAndFlags = buffer.getShort(12);

        Assert.assertEquals(1111, sourcePort);
        Assert.assertEquals(2222, destinationPort);
        Assert.assertEquals(300, sequenceNumber);
        Assert.assertEquals(101, acknowledgementNumber);
        Assert.assertEquals(0x5011, dataOffsetAndFlags);

        header.swapSourceAndDestination();

        Assert.assertEquals(2222, header.getSourcePort());
        Assert.assertEquals(1111, header.getDestinationPort());

        sourcePort = Short.toUnsignedInt(buffer.getShort(0));
        destinationPort = Short.toUnsignedInt(buffer.getShort(2));

        Assert.assertEquals(2222, sourcePort);
        Assert.assertEquals(1111, destinationPort);
    }

    @Test
    public void testComputeChecksum() {
        ByteBuffer buffer = createMockPacket();
        buffer.flip();
        IPv4Packet packet = new IPv4Packet(buffer);
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();

        // set a fake checksum value to assert that it is correctly computed
        buffer.putShort(36, (short) 0x79);

        tcpHeader.computeChecksum(packet.getIpv4Header(), packet.getPayload());

        // pseudo-header
        int sum = 0x1234 + 0x5678 + 0xa2a2 + 0x4242 + 0x0006 + 0x0018;

        // header
        sum += 0x1234 + 0x5678 + 0x0000 + 0x0111 + 0x0000 + 0x0222 + 0x5000 + 0x0000 + 0x0000 + 0x0000;

        // payload
        sum += 0x1122 + 0xeeff;

        while ((sum & ~0xffff) != 0) {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        short checksum = (short) ~sum;

        Assert.assertEquals(checksum, tcpHeader.getChecksum());
    }

    @Test
    public void testComputeChecksumOddLength() {
        ByteBuffer buffer = createMockOddPacket();
        buffer.flip();

        IPv4Packet packet = new IPv4Packet(buffer);
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();

        // set a fake checksum value to assert that it is correctly computed
        buffer.putShort(36, (short) 0x79);

        tcpHeader.computeChecksum(packet.getIpv4Header(), packet.getPayload());

        // pseudo-header
        int sum = 0x1234 + 0x5678 + 0xa2a2 + 0x4242 + 0x0006 + 0x0019;

        // header
        sum += 0x1234 + 0x5678 + 0x0000 + 0x0111 + 0x0000 + 0x0222 + 0x5000 + 0x0000 + 0x0000 + 0x0000;

        // payload
        sum += 0x1122 + 0xeeff + 0x8800;

        while ((sum & ~0xffff) != 0) {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        short checksum = (short) ~sum;

        Assert.assertEquals(checksum, tcpHeader.getChecksum());
    }

    @Test
    public void testCopyTo() {
        ByteBuffer buffer = createMockTCPHeader();
        TCPHeader header = new TCPHeader(buffer);

        ByteBuffer target = ByteBuffer.allocate(40);
        target.position(12);
        TCPHeader copy = header.copyTo(target);
        copy.setSourcePort(9999);

        Assert.assertEquals(32, target.position());
        Assert.assertEquals("Header must modify target", 9999, target.getShort(12));
        Assert.assertEquals("Header must not modify buffer", 0x1234, buffer.getShort(0));
    }

    private static ByteBuffer createLongPacket() {
        ByteBuffer buffer = ByteBuffer.allocate(2048);

        buffer.put((byte) ((4 << 4) | 5)); // versionAndIHL
        buffer.put((byte) 0); // ToS
        buffer.putShort((short) 1240); // total length 20 + 20 + 1200
        buffer.putInt(0); // IdFlagsFragmentOffset
        buffer.put((byte) 0); // TTL
        buffer.put((byte) 6); // protocol (TCP)
        buffer.putShort((short) 0); // checksum
        buffer.putInt(0x12345678); // source address
        buffer.putInt(0xa2a24242); // destination address

        buffer.putShort((short) 0x1234); // source port
        buffer.putShort((short) 0x5678); // destination port
        buffer.putInt(0x111); // sequence number
        buffer.putInt(0x222); // acknowledgment number
        buffer.putShort((short) (5 << 12)); // data offset + flags(0)
        buffer.putShort((short) 0); // window (don't care for these tests)
        buffer.putShort((short) 0); // checksum
        buffer.putShort((short) 0); // urgent pointer

        // payload
        for (int i = 0; i < 1200; ++i) {
            buffer.put((byte) i);
        }

        return buffer;
    }

    @Ignore // manual benchmark
    @Test
    public void benchComputeChecksum() {
        ByteBuffer buffer = createLongPacket();
        buffer.flip();
        IPv4Packet packet = new IPv4Packet(buffer);
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();

        long start = System.currentTimeMillis();
        for (int i = 0; i < 5000000; ++i) {
            tcpHeader.computeChecksum(packet.getIpv4Header(), packet.getPayload());
        }
        long duration = System.currentTimeMillis() - start;
        System.out.println("5000000 TCP checksums: " + duration + "ms");
    }

    private static TCPHeader createHeaderWithOptions(int... options) {
        Assert.assertEquals(0, options.length % 4);
        int headerLength = 20 + options.length;
        ByteBuffer buffer = ByteBuffer.allocate(headerLength);
        buffer.putShort(12, (short) ((headerLength / 4) << 12)); // data offset + flags(0)
        for (int i = 0; i < options.length; ++i) {
            buffer.put(20 + i, (byte) options[i]);
        }
        return new TCPHeader(buffer);
    }

    @Test
    public void testWindowShiftOption() {
        // MSS, SACK permitted, timestamps, NOP, window scale (a typical Linux SYN)
        TCPHeader header = createHeaderWithOptions(2, 4, 0x3f, 0xd8, 4, 2, 8, 10, 0, 0, 0, 1, 0, 0, 0, 0, 1, 3, 3, 7);
        Assert.assertEquals(7, header.getWindowShift());
    }

    @Test
    public void testWindowShiftMissing() {
        Assert.assertEquals(TCPHeader.NO_WINDOW_SHIFT, createHeaderWithOptions().getWindowShift());
        // MSS only
        Assert.assertEquals(TCPHeader.NO_WINDOW_SHIFT, createHeaderWithOptions(2, 4, 0x3f, 0xd8).getWindowShift());
        // the options after "end of option list" must be ignored
        Assert.assertEquals(TCPHeader.NO_WINDOW_SHIFT, createHeaderWithOptions(0, 3, 3, 7).getWindowShift());
    }

    @Test
    public void testWindowShiftTooLarge() {
        Assert.assertEquals(14, createHeaderWithOptions(1, 3, 3, 200).getWindowShift());
    }

    @Test
    public void testWindowShiftMalformed() {
        // option length exceeding the header
        Assert.assertEquals(TCPHeader.NO_WINDOW_SHIFT, createHeaderWithOptions(2, 40, 0, 0).getWindowShift());
        // option length 0 (would loop forever)
        Assert.assertEquals(TCPHeader.NO_WINDOW_SHIFT, createHeaderWithOptions(2, 0, 3, 3).getWindowShift());
        // option kind without length at the end of the header
        Assert.assertEquals(TCPHeader.NO_WINDOW_SHIFT, createHeaderWithOptions(1, 1, 1, 3).getWindowShift());
    }

    @Test
    public void testCreateOptions() {
        Assert.assertArrayEquals(new byte[] {2, 4, 0x3f, (byte) 0xd8}, TCPHeader.createMssOption(16344));

        byte[] mss = TCPHeader.createMssOption(16344);
        byte[] windowScale = TCPHeader.createWindowScaleOption(5);
        // the window scale option must be found after an MSS option
        TCPHeader header = createHeaderWithOptions(mss[0], mss[1], mss[2], mss[3], windowScale[0], windowScale[1], windowScale[2],
                windowScale[3]);
        Assert.assertEquals(5, header.getWindowShift());
    }

    @Test
    public void testSetWindow() {
        TCPHeader header = createHeaderWithOptions();
        header.setWindow(0xffff);
        Assert.assertEquals(0xffff, header.getWindow());
        Assert.assertEquals((short) 0xffff, header.getRaw().getShort(14));
    }
}
