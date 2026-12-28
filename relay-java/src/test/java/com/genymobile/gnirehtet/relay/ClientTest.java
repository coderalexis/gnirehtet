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
import java.nio.ByteBuffer;
import java.nio.channels.Selector;
import java.nio.channels.SocketChannel;
import java.util.function.Predicate;

@SuppressWarnings("checkstyle:MagicNumber")
public class ClientTest {

    /**
     * Send packets until the buffer is considered as full.
     *
     * @return the number of bytes sent
     */
    private static int fill(IPv4Packet packet, Predicate<IPv4Packet> send) {
        int sent = 0;
        while (send.test(packet)) {
            sent += packet.getRawLength();
        }
        return sent;
    }

    @Test
    public void testStreamDataLeaveSpaceInTheBuffer() throws IOException {
        try (Selector selector = Selector.open(); SocketChannel channel = SocketChannel.open()) {
            channel.configureBlocking(false);
            // the packets are only stored, because the events are not handled
            Client client = new Client(selector, channel, (closed) -> { });
            IPv4Packet packet = new IPv4Packet(ByteBuffer.wrap(RelayTest.udpPacket(80, new byte[1000])));

            int streamData = fill(packet, client::sendStreamDataToClient);
            // several packets of the maximum size of the VPN interface (16384 bytes) must fit
            Assert.assertTrue("Stream data: " + streamData, streamData >= 64000 && streamData <= 65575);

            // most of the buffer is available for the datagrams...
            int datagrams = fill(packet, client::sendDatagramToClient);
            Assert.assertTrue("Datagrams: " + datagrams, datagrams > 900000);

            // ... which cannot prevent the control packets from being sent
            int control = fill(packet, client::sendToClient);
            Assert.assertTrue("Control packets: " + control, control > 64000);
        }
    }
}
