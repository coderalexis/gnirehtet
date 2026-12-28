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
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.StandardSocketOptions;
import java.nio.channels.ServerSocketChannel;
import java.nio.channels.SocketChannel;

/**
 * The relay server must not delay the small packets, in any direction.
 */
public class SocketOptionsTest {

    private static ServerSocketChannel listen() throws IOException {
        ServerSocketChannel server = ServerSocketChannel.open();
        server.bind(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0));
        return server;
    }

    @Test
    public void testDataAreNotDelayedToTheNetwork() throws IOException {
        try (ServerSocketChannel server = listen();
             SocketChannel channel = TCPConnection.openChannel((InetSocketAddress) server.getLocalAddress())) {
            Assert.assertTrue(channel.getOption(StandardSocketOptions.TCP_NODELAY));
        }
    }

    @Test
    public void testDataAreNotDelayedToTheClient() throws IOException {
        try (ServerSocketChannel server = listen();
             SocketChannel client = SocketChannel.open(server.getLocalAddress());
             SocketChannel channel = TunnelServer.acceptChannel(server)) {
            Assert.assertTrue(channel.getOption(StandardSocketOptions.TCP_NODELAY));
        }
    }
}
