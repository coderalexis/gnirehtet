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

import org.junit.After;
import org.junit.Assert;
import org.junit.Before;
import org.junit.BeforeClass;
import org.junit.Test;

import java.io.DataInputStream;
import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketException;
import java.nio.ByteBuffer;
import java.util.Arrays;

/**
 * Tests of the relay server at the packet level: they play the role of the Android application, connected to a real relay server.
 * <p>
 * The packets are intentionally built and checked without any code of the relay server.
 */
@SuppressWarnings("checkstyle:MagicNumber")
public class RelayTest {

    private static final int TIMEOUT = 10000;

    private static final byte[] DEVICE = {10, 0, 0, 2};
    // mapped to localhost
    static final byte[] HOST = {10, 0, 2, 2};
    private static final byte[] BROADCAST = {(byte) 255, (byte) 255, (byte) 255, (byte) 255};

    private static final int TCP = 6;
    private static final int UDP = 17;

    static final int SYN = 1 << 1;
    static final int RST = 1 << 2;
    static final int ACK = 1 << 4;

    static final int SEQUENCE_NUMBER = 0xffffffff;

    private static int relayPort;

    private Socket socket;
    private DataInputStream input;

    @BeforeClass
    public static void startRelay() {
        relayPort = findClosedPort();
        Thread thread = new Thread(() -> {
            try {
                new Relay(relayPort).run();
            } catch (IOException e) {
                throw new AssertionError("Relay server error", e);
            }
        });
        thread.setDaemon(true);
        thread.start();
    }

    @Before
    public void connect() throws Exception {
        long deadline = System.currentTimeMillis() + TIMEOUT;
        while (true) {
            socket = new Socket();
            try {
                socket.connect(new InetSocketAddress(InetAddress.getLoopbackAddress(), relayPort), TIMEOUT);
                break;
            } catch (IOException e) {
                // the relay server is starting
                Assert.assertTrue("Cannot connect", System.currentTimeMillis() < deadline);
                Thread.sleep(10);
            }
        }
        socket.setTcpNoDelay(true);
        socket.setSoTimeout(TIMEOUT);
        input = new DataInputStream(socket.getInputStream());
        input.readInt(); // client id
    }

    @After
    public void disconnect() throws IOException {
        socket.close();
    }

    private static int findClosedPort() {
        try (ServerSocket serverSocket = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
            return serverSocket.getLocalPort();
        } catch (IOException e) {
            throw new AssertionError(e);
        }
    }

    private static int checksum(byte[]... parts) {
        int length = Arrays.stream(parts).mapToInt(part -> part.length).sum();
        // the last part may have an odd length
        ByteBuffer buffer = ByteBuffer.allocate(length + length % 2);
        for (byte[] part : parts) {
            buffer.put(part);
        }
        long sum = 0;
        for (int i = 0; i < buffer.capacity(); i += 2) {
            sum += Short.toUnsignedInt(buffer.getShort(i));
        }
        while (sum > 0xffff) {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        return (int) ~sum & 0xffff;
    }

    private static int transportChecksum(byte[] source, byte[] destination, int protocol, byte[] transport) {
        ByteBuffer pseudoHeader = ByteBuffer.allocate(12);
        pseudoHeader.put(source).put(destination).putShort((short) protocol).putShort((short) transport.length);
        return checksum(pseudoHeader.array(), transport);
    }

    private static byte[] ipv4Packet(byte[] destination, int protocol, byte[] transport) {
        ByteBuffer packet = ByteBuffer.allocate(20 + transport.length);
        packet.putShort((short) 0x4500).putShort((short) packet.capacity()).putInt(0).put((byte) 64).put((byte) protocol).putShort((short) 0);
        packet.put(DEVICE).put(destination);
        packet.putShort(10, (short) checksum(Arrays.copyOf(packet.array(), 20)));
        packet.put(transport);
        return packet.array();
    }

    static byte[] tcpPacket(byte[] destination, int port, int flags) {
        return tcpPacket(destination, port, flags, SEQUENCE_NUMBER, 0);
    }

    private static byte[] tcpPacket(byte[] destination, int port, int flags, int sequenceNumber, int acknowledgementNumber) {
        ByteBuffer transport = ByteBuffer.allocate(20);
        transport.putShort((short) 40000).putShort((short) port).putInt(sequenceNumber).putInt(acknowledgementNumber);
        transport.put((byte) (5 << 4)).put((byte) flags).putShort((short) 0xffff).putInt(0);
        transport.putShort(16, (short) transportChecksum(DEVICE, destination, TCP, transport.array()));
        return ipv4Packet(destination, TCP, transport.array());
    }

    static byte[] udpPacket(int port, byte[] payload) {
        ByteBuffer transport = ByteBuffer.allocate(8 + payload.length);
        transport.putShort((short) 40000).putShort((short) port).putShort((short) transport.capacity()).putShort((short) 0).put(payload);
        // the checksum is optional
        return ipv4Packet(HOST, UDP, transport.array());
    }

    private void send(byte[] data) throws IOException {
        socket.getOutputStream().write(data);
    }

    private ByteBuffer receive() throws IOException {
        byte[] start = new byte[4];
        input.readFully(start);
        Assert.assertEquals(0x45, start[0]);
        ByteBuffer packet = ByteBuffer.allocate(Short.toUnsignedInt(ByteBuffer.wrap(start).getShort(2)));
        packet.put(start);
        input.readFully(packet.array(), 4, packet.capacity() - 4);
        Assert.assertEquals("Invalid IPv4 checksum", 0, checksum(Arrays.copyOf(packet.array(), 20)));
        return packet;
    }

    private void assertConnectionFails(byte[] destination, int port) throws IOException {
        send(tcpPacket(destination, port, SYN));
        ByteBuffer packet = receive();
        Assert.assertEquals(40, packet.capacity());
        Assert.assertEquals(TCP, packet.get(9));
        byte[] raw = packet.array();
        Assert.assertArrayEquals(destination, Arrays.copyOfRange(raw, 12, 16));
        Assert.assertArrayEquals(DEVICE, Arrays.copyOfRange(raw, 16, 20));
        Assert.assertEquals("Invalid TCP checksum", 0, transportChecksum(destination, DEVICE, TCP, Arrays.copyOfRange(raw, 20, 40)));
        Assert.assertEquals(port, Short.toUnsignedInt(packet.getShort(20)));
        Assert.assertEquals(40000, Short.toUnsignedInt(packet.getShort(22)));
        // without the acknowledgement of the SYN, the client would ignore it
        Assert.assertEquals(RST | ACK, packet.get(33));
        Assert.assertEquals(SEQUENCE_NUMBER + 1, packet.getInt(28));
    }

    private void assertRelayed() throws IOException {
        try (DatagramSocket server = new DatagramSocket(0, InetAddress.getLoopbackAddress())) {
            server.setSoTimeout(TIMEOUT);
            send(udpPacket(server.getLocalPort(), new byte[] {1, 2, 3}));
            DatagramPacket datagram = new DatagramPacket(new byte[100], 100);
            server.receive(datagram);
            Assert.assertArrayEquals(new byte[] {1, 2, 3}, Arrays.copyOf(datagram.getData(), datagram.getLength()));
            server.send(new DatagramPacket(new byte[] {4, 5}, 2, datagram.getSocketAddress()));
            Assert.assertArrayEquals(new byte[] {4, 5}, Arrays.copyOfRange(receive().array(), 28, 30));
        }
    }

    @Test
    public void testRefusedConnection() throws IOException {
        assertConnectionFails(HOST, findClosedPort());
    }

    /**
     * The connection fails for another reason.
     * <p>
     * Depending on the platform and on the destination, the error is reported either immediately (as if there was no route to the
     * destination) or asynchronously. The immediate errors are tested on every platform by {@link RouterTest}.
     */
    @Test
    public void testConnectionError() throws IOException {
        assertConnectionFails(HOST, 0);
        assertConnectionFails(BROADCAST, 80);
        assertRelayed();
    }

    /**
     * Pretend that some packets are lost, including some retransmitted ones: the client must receive the same data, thanks to the
     * retransmission.
     */
    @Test
    public void testRetransmission() throws IOException {
        byte[] data = new byte[1000000];
        for (int i = 0; i < data.length; ++i) {
            data[i] = (byte) (i % 251);
        }
        byte[] received = new byte[data.length];
        int lost = 0;
        int retransmitted = 0;

        try (ServerSocket server = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
            Thread thread = new Thread(() -> {
                try (Socket connection = server.accept()) {
                    connection.getOutputStream().write(data);
                    // wait for the end of the test
                    connection.getInputStream().read();
                } catch (IOException e) {
                    // the relay server resets the connection at the end of the test
                }
            });
            thread.setDaemon(true);
            thread.start();

            int port = server.getLocalPort();
            send(tcpPacket(HOST, port, SYN));
            ByteBuffer synAck = receive();
            Assert.assertEquals(SYN | ACK, synAck.get(33));
            int start = synAck.getInt(24) + 1;
            send(tcpPacket(HOST, port, ACK, SEQUENCE_NUMBER + 1, start));

            int expected = 0;
            int sent = 0;
            for (int count = 0; expected < data.length; ++count) {
                ByteBuffer packet = receive();
                byte[] payload = Arrays.copyOfRange(packet.array(), 40, packet.capacity());
                int offset = packet.getInt(24) - start;
                if (offset < sent) {
                    ++retransmitted;
                }
                sent = Math.max(sent, offset + payload.length);
                if (count % 11 == 5) {
                    ++lost;
                    continue;
                }
                if (offset == expected) {
                    System.arraycopy(payload, 0, received, offset, payload.length);
                    expected += payload.length;
                }
                // it is a duplicate ACK if the packet is not the expected one
                send(tcpPacket(HOST, port, ACK, SEQUENCE_NUMBER + 1, start + expected));
            }
            send(tcpPacket(HOST, port, RST, SEQUENCE_NUMBER + 1, start + expected));
        }

        Assert.assertArrayEquals(data, received);
        Assert.assertTrue("Lost packets: " + lost, lost > 5);
        Assert.assertTrue("Retransmitted packets: " + retransmitted, retransmitted >= lost);
    }

    /**
     * The client sends IPv6 packets if it has been started by the Rust relay server with an IPv6 route.
     */
    @Test
    public void testIPv6PacketsAreIgnored() throws IOException {
        ByteBuffer packet = ByteBuffer.allocate(40 + 1000);
        packet.putInt(6 << 28).putShort((short) 1000).put((byte) UDP).put((byte) 64);
        for (int i = 0; i < 100; ++i) {
            send(packet.array());
        }
        // the client is not disconnected
        assertRelayed();
        send(packet.array());
        assertRelayed();
    }

    @Test
    public void testInvalidDataDisconnectTheClient() throws IOException {
        assertRelayed();
        send(new byte[] {0x12, 0x34, 0x56, 0x78});
        try {
            Assert.assertEquals(-1, input.read());
        } catch (SocketException e) {
            // connection reset
        }
    }

    @Test
    public void testStrayTcpPacket() throws IOException {
        send(tcpPacket(HOST, 12345, ACK));
        ByteBuffer packet = receive();
        Assert.assertEquals(RST, packet.get(33));
        Assert.assertEquals("The acknowledgement number of the received packet", 0, packet.getInt(24));
    }
}
