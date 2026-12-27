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

import java.io.IOException;
import java.net.NoRouteToHostException;
import java.nio.ByteBuffer;
import java.nio.channels.Selector;
import java.nio.channels.SocketChannel;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

@SuppressWarnings("checkstyle:MagicNumber")
public class RouterTest {

    /**
     * The error is reported while the connection is being created, typically because there is no route to the destination.
     * <p>
     * It depends on the platform, so it is simulated here (the asynchronous errors are tested by {@link RelayTest}).
     */
    @Test
    public void testConnectionWhichCannotBeCreated() throws IOException {
        List<byte[]> sent = new ArrayList<>();
        try (Selector selector = Selector.open(); SocketChannel channel = SocketChannel.open()) {
            channel.configureBlocking(false);
            Client client = new Client(selector, channel, (closed) -> { }) {
                @Override
                public boolean sendToClient(IPv4Packet packet) {
                    ByteBuffer raw = packet.getRaw();
                    sent.add(Arrays.copyOf(raw.array(), packet.getRawLength()));
                    return true;
                }
            };
            Router router = new Router(client, selector) {
                @Override
                Connection createConnection(ConnectionId id, IPv4Header ipv4Header, TransportHeader transportHeader) throws IOException {
                    throw new NoRouteToHostException("expected by the test");
                }
            };
            // there is no response to a datagram
            router.sendToNetwork(new IPv4Packet(ByteBuffer.wrap(RelayTest.udpPacket(80, new byte[] {1, 2, 3}))));
            Assert.assertTrue(sent.isEmpty());
            router.sendToNetwork(new IPv4Packet(ByteBuffer.wrap(RelayTest.tcpPacket(RelayTest.HOST, 80, RelayTest.SYN))));
        }
        Assert.assertEquals(1, sent.size());
        ByteBuffer packet = ByteBuffer.wrap(sent.get(0));
        Assert.assertEquals(40, packet.capacity());
        Assert.assertArrayEquals(RelayTest.HOST, Arrays.copyOfRange(packet.array(), 12, 16));
        Assert.assertEquals(80, packet.getShort(20));
        // without the acknowledgement of the SYN, the client would ignore it
        Assert.assertEquals(RelayTest.RST | RelayTest.ACK, packet.get(33));
        Assert.assertEquals(RelayTest.SEQUENCE_NUMBER + 1, packet.getInt(28));
    }
}
