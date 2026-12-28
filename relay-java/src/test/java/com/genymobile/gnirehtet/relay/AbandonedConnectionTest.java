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
import org.junit.Test;

import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.channels.SelectionKey;
import java.nio.channels.Selector;
import java.nio.channels.SocketChannel;
import java.util.concurrent.TimeUnit;

/**
 * Tests of the connections waiting for a packet that the client never sends.
 * <p>
 * The event loop is controlled by the test, so that the test controls the time.
 */
@SuppressWarnings("checkstyle:MagicNumber")
public class AbandonedConnectionTest {

    private static final int FIN = 1;
    private static final int SYN = RelayTest.SYN;
    private static final int RST = RelayTest.RST;
    private static final int ACK = RelayTest.ACK;

    private static final long TIMEOUT = TimeUnit.SECONDS.toNanos(10);
    // the abandoned connections are closed after 2 hours and 4 minutes
    private static final long BEFORE_ABANDONED = TimeUnit.MINUTES.toNanos(2 * 60 + 3);
    private static final long AFTER_ABANDONED = TimeUnit.MINUTES.toNanos(2 * 60 + 5);

    private Selector selector;
    private TunnelServer tunnelServer;
    private SocketChannel client;
    private ServerSocket server;
    private int sequenceNumber = 1000;
    private int acknowledgementNumber;

    @Before
    public void connect() throws IOException {
        int relayPort;
        try (ServerSocket socket = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
            relayPort = socket.getLocalPort();
        }
        selector = Selector.open();
        tunnelServer = new TunnelServer(relayPort, selector);
        server = new ServerSocket(0, 1, InetAddress.getLoopbackAddress());
        client = SocketChannel.open(new InetSocketAddress(InetAddress.getLoopbackAddress(), relayPort));
        client.configureBlocking(false);
        receive(4); // client id
    }

    @After
    public void disconnect() throws IOException {
        client.close();
        server.close();
        for (SelectionKey key : selector.keys()) {
            key.channel().close();
        }
        selector.close();
    }

    private void runOnce() throws IOException {
        selector.select(10);
        for (SelectionKey key : selector.selectedKeys()) {
            ((SelectionHandler) key.attachment()).onReady(key);
        }
        selector.selectedKeys().clear();
    }

    /**
     * Handle everything which is already sent.
     */
    private void runSomeTime() throws IOException {
        for (int i = 0; i < 10; ++i) {
            runOnce();
        }
    }

    private ByteBuffer receive(int length) throws IOException {
        long deadline = System.nanoTime() + TIMEOUT;
        ByteBuffer data = ByteBuffer.allocate(length);
        while (data.hasRemaining()) {
            Assert.assertTrue("Nothing received", System.nanoTime() - deadline < 0);
            runOnce();
            Assert.assertNotEquals("Disconnected", -1, client.read(data));
        }
        return data;
    }

    /**
     * Receive a packet without payload.
     *
     * @return its flags
     */
    private int receiveFlags() throws IOException {
        ByteBuffer packet = receive(40);
        receive(packet.getShort(2) - 40); // TCP options
        int flags = packet.get(33);
        acknowledgementNumber = packet.getInt(24) + ((flags & (SYN | FIN)) != 0 ? 1 : 0);
        return flags;
    }

    private void send(int flags, int number) throws IOException {
        byte[] packet = RelayTest.tcpPacket(RelayTest.HOST, server.getLocalPort(), flags, number, acknowledgementNumber);
        Assert.assertEquals(packet.length, client.write(ByteBuffer.wrap(packet)));
    }

    private void sendAck() throws IOException {
        send(ACK, sequenceNumber);
        runSomeTime();
    }

    private void open() throws IOException {
        send(SYN, sequenceNumber);
        ++sequenceNumber;
        Assert.assertEquals(SYN | ACK, receiveFlags());
    }

    /**
     * Open a connection, which is then closed by the server only.
     */
    private void openHalfClosed() throws IOException {
        open();
        sendAck();
        server.accept().close();
        Assert.assertEquals(FIN | ACK, receiveFlags());
        sendAck();
    }

    private void assertSilent() throws IOException {
        runSomeTime();
        Assert.assertEquals("Unexpected packet", 0, client.read(ByteBuffer.allocate(1)));
    }

    /**
     * Check that the connection is closed once it has been abandoned for too long.
     */
    private void assertAbandoned() throws IOException {
        tunnelServer.tick(System.nanoTime() + BEFORE_ABANDONED);
        assertSilent();
        tunnelServer.tick(System.nanoTime() + AFTER_ABANDONED);
        Assert.assertEquals(RST, receiveFlags());
        // the connection does not exist anymore, so its packets are rejected
        sendAck();
        Assert.assertEquals(RST, receiveFlags());
    }

    @Test
    public void testHalfClosedConnection() throws IOException {
        openHalfClosed();
        assertAbandoned();
    }

    @Test
    public void testHalfOpenConnection() throws IOException {
        open();
        assertAbandoned();
    }

    @Test
    public void testHalfClosedConnectionWithKeepAlive() throws IOException {
        openHalfClosed();
        long before = System.nanoTime();
        // a keep-alive packet has the sequence number of the last byte already acknowledged
        send(ACK, sequenceNumber - 1);
        Assert.assertEquals(ACK, receiveFlags());
        // too late for the previous packet, but not for the keep-alive
        tunnelServer.tick(before + (AFTER_ABANDONED + BEFORE_ABANDONED) / 2);
        assertSilent();
        assertAbandoned();
    }

    @Test
    public void testIdleEstablishedConnection() throws IOException {
        open();
        sendAck();
        try (Socket connection = server.accept()) {
            tunnelServer.tick(System.nanoTime() + 100 * AFTER_ABANDONED);
            assertSilent();
            // it still works
            connection.getOutputStream().write(42);
            Assert.assertEquals(42, receive(41).get(40));
        }
    }
}
