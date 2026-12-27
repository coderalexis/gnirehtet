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

import java.io.IOException;
import java.nio.channels.Selector;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

public class Router {

    private static final String TAG = Router.class.getSimpleName();

    private final Client client;
    private final Selector selector;

    // there are typically only few connections per client, HashMap would be less efficient
    private final List<Connection> connections = new ArrayList<>();
    private final Map<ConnectionId, Connection> connectionsById = new HashMap<>();

    public Router(Client client, Selector selector) {
        this.client = client;
        this.selector = selector;
    }

    public void sendToNetwork(IPv4Packet packet) {
        if (!packet.isValid()) {
            Log.w(TAG, "Dropping invalid packet");
            if (Log.isVerboseEnabled()) {
                Log.v(TAG, Binary.buildPacketString(packet.getRaw()));
            }
            return;
        }
        if (isStrayTcpPacket(packet)) {
            Log.d(TAG, "Rejecting a TCP packet which does not belong to any connection");
            TCPConnection.reject(client, packet);
            return;
        }
        try {
            Connection connection = getConnection(packet.getIpv4Header(), packet.getTransportHeader());
            connection.sendToNetwork(packet);
        } catch (IOException e) {
            Log.e(TAG, "Cannot create connection, dropping packet", e);
            if (packet.getTransportHeader() instanceof TCPHeader) {
                // Typically, there is no route to the destination. The applications must know it immediately, instead of waiting for a
                // timeout.
                TCPConnection.reject(client, packet);
            }
        }
    }

    private Connection getConnection(IPv4Header ipv4Header, TransportHeader transportHeader) throws IOException {
        ConnectionId id = ConnectionId.from(ipv4Header, transportHeader);
        Connection connection = find(id);
        if (connection == null) {
            connection = createConnection(id, ipv4Header, transportHeader);
            connections.add(connection);
            connectionsById.put(id, connection);
        }
        return connection;
    }

    // package-private for tests
    Connection createConnection(ConnectionId id, IPv4Header ipv4Header, TransportHeader transportHeader) throws IOException {
        IPv4Header.Protocol protocol = id.getProtocol();
        if (protocol == IPv4Header.Protocol.UDP) {
            return new UDPConnection(id, client, selector, ipv4Header, (UDPHeader) transportHeader);
        }
        if (protocol == IPv4Header.Protocol.TCP) {
            return new TCPConnection(id, client, selector, ipv4Header, (TCPHeader) transportHeader);
        }
        throw new UnsupportedOperationException("Unsupported protocol: " + protocol);
    }

    private Connection find(ConnectionId id) {
        return connectionsById.get(id);
    }

    public void clear() {
        for (Connection connection : connections) {
            connection.disconnect();
        }
        connections.clear();
        connectionsById.clear();
    }

    public void remove(Connection connection) {
        if (!connections.remove(connection)) {
            throw new AssertionError("Removed a connection unknown from the router");
        }
        connectionsById.remove(connection.getId());
    }

    /**
     * Indicate whether the packet is a TCP packet which neither belongs to a known connection nor opens one (typically a packet received
     * after its connection has been closed).
     * <p>
     * No connection to the network must be opened for such a packet.
     */
    private boolean isStrayTcpPacket(IPv4Packet packet) {
        TransportHeader transportHeader = packet.getTransportHeader();
        if (!(transportHeader instanceof TCPHeader) || ((TCPHeader) transportHeader).isSyn()) {
            return false;
        }
        return find(ConnectionId.from(packet.getIpv4Header(), transportHeader)) == null;
    }

    /**
     * Called periodically, to handle the timeouts of the connections.
     *
     * @param now the current time, as returned by {@link System#nanoTime()}
     */
    public void tick(long now) {
        // copy the list: a connection may remove itself while iterating
        for (Connection connection : new ArrayList<>(connections)) {
            connection.tick(now);
        }
    }

    public void cleanExpiredConnections() {
        for (int i = connections.size() - 1; i >= 0; --i) {
            Connection connection = connections.get(i);
            if (connection.isExpired()) {
                Log.d(TAG, "Remove expired connection: " + connection.getId());
                connection.disconnect();
                connections.remove(i);
                connectionsById.remove(connection.getId());
            }
        }
    }
}
