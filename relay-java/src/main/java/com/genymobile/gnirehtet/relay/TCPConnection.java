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
import java.nio.channels.SelectionKey;
import java.nio.channels.Selector;
import java.nio.channels.SocketChannel;
import java.util.Random;

public class TCPConnection extends AbstractConnection implements PacketSource {

    private static final String TAG = TCPConnection.class.getSimpleName();

    // same value as GnirehtetService.MTU in the client
    private static final int MTU = 0x4000;
    // 20 bytes for IP headers, 20 bytes for TCP headers
    private static final int MAX_PAYLOAD_SIZE = MTU - 20 - 20;

    // Capacity of the buffer storing the data received from the client until they are written to the network socket
    private static final int CLIENT_TO_NETWORK_CAPACITY = 4 * IPv4Packet.MAX_PACKET_LENGTH;

    // Window advertised to the client. It is relative to the acknowledgement number, and the data are acknowledged only once written to the
    // network socket, so it bounds the amount of data to store in the clientToNetwork buffer.
    private static final int WINDOW = 0xffff;
    // Window scale (RFC 7323) applied to WINDOW if the client supports it, so that more than 64 KiB may be in transit from the client.
    // The advertised window (scaled or not) must never exceed the buffer capacity: WINDOW << WINDOW_SHIFT <= CLIENT_TO_NETWORK_CAPACITY.
    private static final int WINDOW_SHIFT = 2;

    // Maximum amount of data in transit to the client, even if its window is larger.
    //
    // The relay does not support retransmission: it relies on a lossless path to the client. But the client may drop incoming packets when
    // too many are received in a burst, even within its window (the queues of its network stack are bounded by the memory used by the
    // packets, which is bigger than their payload). In that case, the connection would stall forever.
    //
    // On an Android 15 emulator, packets are dropped from about 1 MiB in transit (never with 512 KiB), so keep a margin.
    private static final int MAX_CLIENT_WINDOW = 256 * 1024;

    private static final Random RANDOM = new Random();

    /**
     * See <a href="https://tools.ietf.org/html/rfc793#page-23">RFC793</a>.
     */
    public enum State {
        SYN_SENT,
        SYN_RECEIVED,
        ESTABLISHED,
        CLOSE_WAIT,
        LAST_ACK,
        CLOSING,
        FIN_WAIT_1,
        FIN_WAIT_2;

        public boolean isConnected() {
            return this != SYN_SENT && this != SYN_RECEIVED;
        }

        public boolean isClosed() {
            return this == FIN_WAIT_1 || this == FIN_WAIT_2 || this == CLOSING || this == LAST_ACK;
        }
    }

    private final StreamBuffer clientToNetwork = new StreamBuffer(CLIENT_TO_NETWORK_CAPACITY);
    private final Packetizer networkToClient;
    private IPv4Packet packetForClient;

    private final SocketChannel channel;
    private final SelectionKey selectionKey;
    private int interests;

    private State state;
    private int synSequenceNumber;
    private int sequenceNumber;
    private int acknowledgementNumber;
    private int theirAcknowledgementNumber;
    private Integer finSequenceNumber; // null means "no FIN sent yet"
    private boolean finReceived;
    private int clientWindow;
    // shift count to apply to the window of the client (RFC 7323), TCPHeader.NO_WINDOW_SHIFT if the window scale option is not negotiated
    private int clientWindowShift = TCPHeader.NO_WINDOW_SHIFT;

    public TCPConnection(ConnectionId id, Client client, Selector selector, IPv4Header ipv4Header, TCPHeader tcpHeader) throws IOException {
        super(id, client);

        TCPHeader shrinkedTcpHeader = tcpHeader.copy();
        shrinkedTcpHeader.shrinkOptions(); // no TCP options
        shrinkedTcpHeader.setWindow(WINDOW);

        networkToClient = new Packetizer(ipv4Header, shrinkedTcpHeader);
        networkToClient.getResponseIPv4Header().swapSourceAndDestination();
        networkToClient.getResponseTransportHeader().swapSourceAndDestination();

        SelectionHandler selectionHandler = (selectionKey) -> {
            if (selectionKey.isValid() && selectionKey.isConnectable()) {
                processConnect();
            }
            if (selectionKey.isValid() && selectionKey.isReadable()) {
                processReceive();
            }
            if (selectionKey.isValid() && selectionKey.isWritable()) {
                processSend();
            }
            updateInterests();
        };
        channel = createChannel();
        // interests will be set on the first packet received
        // set the initial value now so that they won't need to be updated
        interests = SelectionKey.OP_CONNECT;
        selectionKey = channel.register(selector, interests, selectionHandler);
    }

    @Override
    public void disconnect() {
        logi(TAG, "Close");
        selectionKey.cancel();
        try {
            channel.close();
        } catch (IOException e) {
            loge(TAG, "Cannot close connection channel", e);
        }
    }

    private void processReceive() {
        try {
            assert packetForClient == null : "The IPv4Packet shares the networkToClient buffer, it must not be corrupted";
            int remainingClientWindow = getRemainingClientWindow();
            assert remainingClientWindow > 0 : "If remainingClientWindow is 0, then processReceive() should not have been called";
            int maxPayloadSize = Math.min(remainingClientWindow, MAX_PAYLOAD_SIZE);
            updateHeaders(TCPHeader.FLAG_ACK | TCPHeader.FLAG_PSH);
            packetForClient = networkToClient.packetize(channel, maxPayloadSize);
            if (packetForClient == null) {
                eof();
                return;
            }
            consume(this);
        } catch (IOException e) {
            loge(TAG, "Cannot read", e);
            resetConnection();
        }
    }

    private void processSend() {
        try {
            int w = clientToNetwork.writeTo(channel);
            if (w > 0) {
                acknowledgementNumber += w;

                logd(TAG, w + " bytes written to the network socket");

                if (finReceived && clientToNetwork.isEmpty()) {
                    logd(TAG, "No more pending data, process the pending FIN");
                    doHandleFin();
                } else {
                    logd(TAG, "Sending ACK " + numbers() + " to client");
                    sendEmptyPacketToClient(TCPHeader.FLAG_ACK);
                }
            } else {
                close();
            }
        } catch (IOException e) {
            loge(TAG, "Cannot write", e);
            resetConnection();
        }
    }

    private void eof() {
        sendEmptyPacketToClient(TCPHeader.FLAG_FIN | TCPHeader.FLAG_ACK);

        finSequenceNumber = sequenceNumber;
        ++sequenceNumber; // FIN counts for 1 byte
        if (state == State.CLOSE_WAIT) {
            state = State.LAST_ACK;
        } else {
            state = State.FIN_WAIT_1;
        }
        logd(TAG, "State = " + state);
    }

    private int getRemainingClientWindow() {
        // in Java, (signed) integer overflow is well-defined: it wraps around
        int remaining = theirAcknowledgementNumber + clientWindow - sequenceNumber;
        if (remaining < 0 || remaining > clientWindow) {
            // our sequence number is outside their window
            return 0;
        }
        return remaining;
    }

    @Override
    public boolean isExpired() {
        // no external timeout expiration
        return false;
    }

    private void updateHeaders(int flags) {
        TCPHeader tcpHeader = (TCPHeader) networkToClient.getResponseTransportHeader();
        tcpHeader.setFlags(flags);
        tcpHeader.setSequenceNumber(sequenceNumber);
        tcpHeader.setAcknowledgementNumber(acknowledgementNumber);
    }

    private SocketChannel createChannel() throws IOException {
        logi(TAG, "Open");
        SocketChannel socketChannel = SocketChannel.open();
        socketChannel.configureBlocking(false);
        socketChannel.connect(getRewrittenDestination());
        return socketChannel;
    }

    @Override
    public void sendToNetwork(IPv4Packet packet) {
        handlePacket(packet);
        logd(TAG, "current ack=" + acknowledgementNumber);
        updateInterests();
    }

    private void handlePacket(IPv4Packet packet) {
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();
        if (state == null) {
            handleFirstPacket(packet);
            return;
        }

        if (tcpHeader.isSyn()) {
            // the client always initiates the connection
            // at this point, any SYN packet received is duplicate
            handleDuplicateSyn(packet);
            return;
        }

        int packetSequenceNumber = tcpHeader.getSequenceNumber();
        int expectedPacket = acknowledgementNumber + clientToNetwork.size();
        if (packetSequenceNumber != expectedPacket) {
            // ignore packet already received or out-of-order, retransmission is already managed by both sides
            logw(TAG, "Ignoring packet " + packetSequenceNumber + " (acking " + tcpHeader.getAcknowledgementNumber() + "); expecting "
                    + expectedPacket + "; flags=" + tcpHeader.getFlags());
            // in Java, (signed) integer overflow is well-defined: it wraps around
            boolean alreadyReceived = expectedPacket - packetSequenceNumber > 0;
            if (alreadyReceived && state.isConnected() && !tcpHeader.isRst()) {
                // The client retransmits data: it probably did not receive our ACK. Acknowledge again, otherwise it would retransmit
                // forever.
                sendEmptyPacketToClient(TCPHeader.FLAG_ACK);
            }
            return;
        }

        // the window of a non-SYN packet is scaled if the window scale option has been negotiated
        clientWindow = Math.min(tcpHeader.getWindow() << Math.max(clientWindowShift, 0), MAX_CLIENT_WINDOW);
        theirAcknowledgementNumber = tcpHeader.getAcknowledgementNumber();

        logd(TAG, "Receiving expected paquet " + packetSequenceNumber + " (flags = " + tcpHeader.getFlags() + ")");

        if (tcpHeader.isRst()) {
            logd(TAG, "Reset requested, closing");
            close();
            return;
        }

        if (tcpHeader.isAck()) {
            logd(TAG, "Client acked " + tcpHeader.getAcknowledgementNumber());
            handleAck(packet);
        }

        if (tcpHeader.isFin()) {
            handleFin();
        }

        if (finSequenceNumber != null && tcpHeader.getAcknowledgementNumber() == finSequenceNumber + 1) {
            logd(TAG, "Received ACK of FIN");
            handleFinAck();
        }
    }

    private void handleFirstPacket(IPv4Packet packet) {
        logd(TAG, "handleFirstPacket()");
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();
        if (!tcpHeader.isSyn()) {
            logw(TAG, "Unexpected first packet " + tcpHeader.getSequenceNumber() + "; acking " + tcpHeader.getAcknowledgementNumber()
                    + "; flags=" + tcpHeader.getFlags());
            sequenceNumber = tcpHeader.getAcknowledgementNumber(); // make a RST in the window client
            resetConnection();
            return;
        }

        int theirSequenceNumber = tcpHeader.getSequenceNumber();
        acknowledgementNumber = theirSequenceNumber + 1;
        synSequenceNumber = theirSequenceNumber;

        sequenceNumber = RANDOM.nextInt();
        logd(TAG, "initialized seqNum=" + sequenceNumber + "; ackNum=" + acknowledgementNumber);
        clientWindowShift = tcpHeader.getWindowShift();
        // the window of a SYN packet is never scaled
        clientWindow = tcpHeader.getWindow();
        state = State.SYN_SENT;
        logd(TAG, "State = " + state);
    }

    private void handleDuplicateSyn(IPv4Packet packet) {
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();
        int theirSequenceNumber = tcpHeader.getSequenceNumber();
        if (state == State.SYN_SENT) {
            // we didn't call finishConnect() yet, we can accept this packet as if it were the first SYN
            synSequenceNumber = theirSequenceNumber;
            acknowledgementNumber = theirSequenceNumber + 1;
        } else if (theirSequenceNumber != synSequenceNumber) {
            // duplicate SYN with different sequence number
            resetConnection();
        }
    }

    private void handleFin() {
        logd(TAG, "Received a FIN from the client " + numbers());
        finReceived = true;
        if (clientToNetwork.isEmpty()) {
            logd(TAG, "No pending data, process the FIN immediately");
            doHandleFin();
        }
        // otherwise, the FIN will be processed once clientToNetwork is empty
    }

    private void doHandleFin() {
        ++acknowledgementNumber; // received FIN counts for 1 byte

        switch (state) {
            case ESTABLISHED:
                sendEmptyPacketToClient(TCPHeader.FLAG_FIN | TCPHeader.FLAG_ACK);
                finSequenceNumber = sequenceNumber;
                ++sequenceNumber; // FIN counts for 1 byte
                // do not wait for the real network connection, switch immediately to LAST_ACK (bypass CLOSE_WAIT)
                state = State.LAST_ACK;
                logd(TAG, "State = " + state);
                break;
            case FIN_WAIT_1:
                sendEmptyPacketToClient(TCPHeader.FLAG_ACK);
                state = State.CLOSING;
                logd(TAG, "State = " + state);
                break;
            case FIN_WAIT_2:
                sendEmptyPacketToClient(TCPHeader.FLAG_ACK);
                close();
                break;
            default:
                logw(TAG, "Received FIN while state was " + state);
        }
    }

    private void handleFinAck() {
        switch (state) {
            case LAST_ACK:
            case CLOSING:
                close();
                break;
            case FIN_WAIT_1:
                state = State.FIN_WAIT_2;
                logd(TAG, "State = " + state);
                break;
            case FIN_WAIT_2:
                // do nothing
                break;
            default:
                logw(TAG, "Received FIN ACK while state was " + state);
        }
    }

    private void handleAck(IPv4Packet packet) {
        logd(TAG, "handleAck()");
        if (state == State.SYN_RECEIVED) {
            state = State.ESTABLISHED;
            logd(TAG, "State = " + state);
            return;
        }

        if (Log.isVerboseEnabled()) {
            logv(TAG, Binary.buildPacketString(packet.getRaw()));
        }

        int payloadLength = packet.getPayloadLength();
        if (payloadLength == 0) {
            // no data to transmit
            return;
        }

        if (clientToNetwork.remaining() < payloadLength) {
            logw(TAG, "Not enough space, dropping packet");
            return;
        }

        clientToNetwork.readFrom(packet.getPayload());
        // data will be ACKed once written to the network socket
    }

    private void processConnect() {
        logd(TAG, "processConnect()");
        if (!finishConnect()) {
            // the RST must acknowledge the SYN, otherwise the client ignores it (RFC 793) and waits until its connection attempt times out
            sendEmptyPacketToClient(TCPHeader.FLAG_RST | TCPHeader.FLAG_ACK);
            close();
            return;
        }
        logd(TAG, "SYN_RECEIVED, acking " + numbers());
        state = State.SYN_RECEIVED;
        logd(TAG, "State = " + state);
        sendSynAckToClient();
        ++sequenceNumber; // SYN counts for 1 byte
    }

    /**
     * Send the SYN/ACK packet to the client.
     * <p>
     * It includes the maximum segment size option: without it, the client would only send segments of the default size (536 bytes).
     * <p>
     * If the client supports window scaling (RFC 7323), then it also includes the window scale option, which enables it in both directions.
     */
    @SuppressWarnings("checkstyle:MagicNumber")
    private void sendSynAckToClient() {
        // the packetizer only builds packets without TCP options, so append them manually
        ByteBuffer emptyPacket = createEmptyResponsePacket(TCPHeader.FLAG_SYN | TCPHeader.FLAG_ACK).getRaw();
        int emptyPacketLength = emptyPacket.remaining();
        // the packet has no payload and its TCP header has no options (20 bytes)
        int tcpIndex = emptyPacketLength - 20;

        byte[] mssOption = TCPHeader.createMssOption(MAX_PAYLOAD_SIZE);
        byte[] windowScaleOption = clientWindowShift == TCPHeader.NO_WINDOW_SHIFT ? new byte[0] : TCPHeader.createWindowScaleOption(WINDOW_SHIFT);

        int totalLength = emptyPacketLength + mssOption.length + windowScaleOption.length;
        ByteBuffer raw = ByteBuffer.allocate(totalLength);
        raw.put(emptyPacket);
        raw.put(mssOption);
        raw.put(windowScaleOption);
        raw.putShort(2, (short) totalLength);
        int dataOffset = (totalLength - tcpIndex) / 4;
        raw.put(tcpIndex + 12, (byte) (raw.get(tcpIndex + 12) & 0x0f | dataOffset << 4));

        IPv4Packet packet = new IPv4Packet(raw);
        packet.computeChecksums();
        sendToClient(packet);
    }

    private boolean finishConnect() {
        try {
            return channel.finishConnect();
        } catch (IOException e) {
            loge(TAG, "Cannot finish connect", e);
            return false;
        }
    }

    private void resetConnection() {
        logd(TAG, "Resetting connection");
        state = null;
        sendEmptyPacketToClient(TCPHeader.FLAG_RST);
        close();
    }

    private IPv4Packet createEmptyResponsePacket(int flags) {
        updateHeaders(flags);
        IPv4Packet packet = networkToClient.packetizeEmptyPayload();
        logd(TAG, "Forging empty response (flags=" + flags + ") " + numbers());
        if (Log.isVerboseEnabled()) {
            logd(TAG, Binary.buildPacketString(packet.getRaw()));
        }
        if ((flags & TCPHeader.FLAG_ACK) != 0) {
            logd(TAG, "Acking " + numbers());
        }
        return packet;
    }

    private void sendEmptyPacketToClient(int flags) {
        sendToClient(createEmptyResponsePacket(flags));
    }

    protected void updateInterests() {
        if (!selectionKey.isValid()) {
            return;
        }
        int interestOps = 0;
        if (mayRead()) {
            interestOps |= SelectionKey.OP_READ;
        }
        if (mayWrite()) {
            interestOps |= SelectionKey.OP_WRITE;
        }
        if (mayConnect()) {
            interestOps |= SelectionKey.OP_CONNECT;
        }
        if (interests != interestOps) {
            // interests must be changed
            interests = interestOps;
            selectionKey.interestOps(interestOps);
        }
    }

    private boolean mayRead() {
        if (!state.isConnected() || state.isClosed()) {
            return false;
        }
        if (packetForClient != null) {
            // a packet is already pending
            return false;
        }
        return getRemainingClientWindow() > 0;
    }

    private boolean mayWrite() {
        return !clientToNetwork.isEmpty();
    }

    private boolean mayConnect() {
        return state == State.SYN_SENT;
    }

    private String numbers() {
        return "(seq=" + sequenceNumber + ", ack=" + acknowledgementNumber + ")";
    }

    @Override
    public IPv4Packet get() {
        // TODO update only when necessary
        updateAcknowledgementNumber(packetForClient);
        return packetForClient;
    }

    private void updateAcknowledgementNumber(IPv4Packet packet) {
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();
        tcpHeader.setAcknowledgementNumber(acknowledgementNumber);
        packet.computeChecksums();
    }

    @Override
    public void next() {
        logd(TAG, "Packet (" + packetForClient.getPayloadLength() + " bytes) sent to client " + numbers());
        if (Log.isVerboseEnabled()) {
            logv(TAG, Binary.buildPacketString(packetForClient.getRaw()));
        }
        sequenceNumber += packetForClient.getPayloadLength();
        packetForClient = null;
        updateInterests();
    }
}
