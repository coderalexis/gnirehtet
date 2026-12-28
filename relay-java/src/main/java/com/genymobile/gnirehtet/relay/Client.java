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
import java.nio.ByteBuffer;
import java.nio.channels.ClosedChannelException;
import java.nio.channels.SelectionKey;
import java.nio.channels.Selector;
import java.nio.channels.SocketChannel;
import java.util.ArrayList;
import java.util.List;

public class Client {

    private static final String TAG = Client.class.getSimpleName();

    private static int nextId = 0;

    private final int id;
    private final SocketChannel clientChannel;
    private final SelectionKey selectionKey;
    private final CloseListener<Client> closeListener;
    private int interests;

    private final IPv4PacketBuffer clientToNetwork = new IPv4PacketBuffer();
    // Capacity of the buffer storing the packets to send to the client
    private static final int NETWORK_TO_CLIENT_CAPACITY = 16 * IPv4Packet.MAX_PACKET_LENGTH;

    // Part of the networkToClient buffer which may not be used by data packets.
    //
    // When the buffer is full, a data packet may be deferred or dropped (according to the protocol), but a TCP control packet (typically an
    // ACK without payload) may not: it would never be sent again, so the client would keep waiting for it. This reserve guarantees that the
    // data packets may not prevent the control packets (which are small) from being sent.
    private static final int CONTROL_PACKETS_RESERVE = IPv4Packet.MAX_PACKET_LENGTH;

    // Part of the networkToClient buffer which may be used by stream (TCP) data.
    //
    // A stream packet which does not fit is deferred, so the streams fill this part as soon as the client is slower than the network, and
    // every packet has to wait for the ones already stored. Therefore, it must be small: a larger value increases the latency of all the
    // connections during a download, without increasing the throughput.
    //
    // The remaining part is available for the datagrams: they would be dropped if they did not fit.
    private static final int STREAM_DATA_CAPACITY = IPv4Packet.MAX_PACKET_LENGTH;

    private final StreamBuffer networkToClient = new StreamBuffer(NETWORK_TO_CLIENT_CAPACITY);
    private final Router router;

    private final List<PacketSource> pendingPacketSources = new ArrayList<>();

    // store the remaining bytes of "id" to send to the client before relaying any data
    private ByteBuffer pendingIdBuffer;

    public Client(Selector selector, SocketChannel clientChannel, CloseListener<Client> closeListener) throws ClosedChannelException {
        id = nextId++;
        this.clientChannel = clientChannel;
        router = new Router(this, selector);
        pendingIdBuffer = createIntBuffer(id);

        SelectionHandler selectionHandler = (selectionKey) -> {
            if (selectionKey.isValid() && selectionKey.isWritable()) {
                processSend();
            }
            if (selectionKey.isValid() && selectionKey.isReadable()) {
                processReceive();
            }
            if (selectionKey.isValid()) {
                updateInterests();
            }
        };
        // on start, we are interested only in writing (we must first send the client id)
        interests = SelectionKey.OP_WRITE;
        selectionKey = clientChannel.register(selector, interests, selectionHandler);

        this.closeListener = closeListener;
    }

    private static ByteBuffer createIntBuffer(int value) {
        final int intSize = 4;
        ByteBuffer buffer = ByteBuffer.allocate(intSize);
        buffer.putInt(value);
        buffer.flip();
        return buffer;
    }

    public int getId() {
        return id;
    }

    public Router getRouter() {
        return router;
    }

    private void processReceive() {
        if (!read()) {
            close();
            return;
        }
        pushToNetwork();
    }

    private void processSend() {
        if (mustSendId()) {
            if (!sendId()) {
                close();
            }
            return;
        }
        if (!write()) {
            close();
            return;
        }
        processPending();
    }

    private boolean read() {
        try {
            return clientToNetwork.readFrom(clientChannel) != -1;
        } catch (IOException e) {
            Log.e(TAG, "Cannot read", e);
            return false;
        }
    }

    private boolean write() {
        try {
            return networkToClient.writeTo(clientChannel) != -1;
        } catch (IOException e) {
            Log.e(TAG, "Cannot write", e);
            return false;
        }
    }

    private boolean mustSendId() {
        return pendingIdBuffer != null && pendingIdBuffer.hasRemaining();
    }

    private boolean sendId() {
        assert mustSendId();
        try {
            if (clientChannel.write(pendingIdBuffer) == -1) {
                Log.w(TAG, "Cannot write client id #" + id + " (EOF)");
                return false;
            }
            if (!pendingIdBuffer.hasRemaining()) {
                // we don't need this buffer anymore, release it
                Log.d(TAG, "Client id #" + id + " sent to client");
                pendingIdBuffer = null;
            }
            return true;
        } catch (IOException e) {
            Log.e(TAG, "Cannot write client id #" + id, e);
            return false;
        }
    }

    private void pushToNetwork() {
        try {
            IPv4Packet packet;
            while ((packet = clientToNetwork.asIPv4Packet()) != null) {
                router.sendToNetwork(packet);
                clientToNetwork.next();
            }
        } catch (IOException e) {
            // the client will connect again, and start from a packet boundary
            Log.e(TAG, "Invalid data received from client #" + id + ", disconnecting it: " + e.getMessage());
            close();
        }
    }

    private void close() {
        selectionKey.cancel();
        try {
            clientChannel.close();
        } catch (IOException e) {
            Log.e(TAG, "Cannot close client connection", e);
        }
        router.clear();
        closeListener.onClosed(this);
    }

    private void updateInterests() {
        int interestOps = SelectionKey.OP_READ; // we always want to read
        if (!networkToClient.isEmpty()) {
            interestOps |= SelectionKey.OP_WRITE;
        }
        if (interests != interestOps) {
            // interests must be changed
            interests = interestOps;
            selectionKey.interestOps(interestOps);
        }
    }

    /**
     * Send a packet to the client, typically a TCP control packet (which must not be lost).
     * <p>
     * Data packets must be sent using {@link #sendStreamDataToClient(IPv4Packet)} (for streams) or {@link #sendDatagramToClient(IPv4Packet)} instead.
     *
     * @param packet the packet to send
     * @return {@code true} if the packet has been sent, {@code false} if the client buffer is full
     */
    public boolean sendToClient(IPv4Packet packet) {
        return sendToClient(packet, 0);
    }

    /**
     * Send a datagram (UDP) packet to the client.
     * <p>
     * It fails earlier than {@link #sendToClient(IPv4Packet)}, so that some space is always available for control packets.
     *
     * @param packet the packet to send
     * @return {@code true} if the packet has been sent, {@code false} if the client buffer is full
     */
    public boolean sendDatagramToClient(IPv4Packet packet) {
        return sendToClient(packet, CONTROL_PACKETS_RESERVE);
    }

    /**
     * Send a stream (TCP) data packet to the client.
     * <p>
     * It fails earlier than {@link #sendToClient(IPv4Packet)}, so that some space is always available for control packets and datagrams.
     *
     * @param packet the packet to send
     * @return {@code true} if the packet has been sent, {@code false} if the client buffer is full
     */
    public boolean sendStreamDataToClient(IPv4Packet packet) {
        return sendToClient(packet, NETWORK_TO_CLIENT_CAPACITY - STREAM_DATA_CAPACITY);
    }

    // Send a packet only if it would leave at least "reserve" bytes available in the buffer
    private boolean sendToClient(IPv4Packet packet, int reserve) {
        if (networkToClient.remaining() < packet.getRawLength() + reserve) {
            if (reserve == 0) {
                Log.w(TAG, "Client buffer full");
            } else {
                // this is expected when the client is slower than the network
                Log.d(TAG, "Client buffer full for data packets");
            }
            return false;
        }
        networkToClient.readFrom(packet.getRaw());
        updateInterests();
        return true;
    }

    /**
     * Register a source to be called back once some space is available in the client buffer.
     *
     * @param source the packet source
     */
    public void registerPendingPacketSource(PacketSource source) {
        pendingPacketSources.add(source);
    }

    private void processPending() {
        if (pendingPacketSources.isEmpty()) {
            return;
        }
        // the sources which cannot send all their packets register themselves again
        List<PacketSource> sources = new ArrayList<>(pendingPacketSources);
        pendingPacketSources.clear();
        for (PacketSource source : sources) {
            source.sendPending();
        }
        updateInterests();
    }

    /**
     * Called periodically, to handle the timeouts of the connections.
     *
     * @param now the current time, as returned by {@link System#nanoTime()}
     */
    public void tick(long now) {
        router.tick(now);
    }

    public void cleanExpiredConnections() {
        router.cleanExpiredConnections();
    }
}
