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
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.SelectionKey;
import java.nio.channels.Selector;
import java.nio.channels.SocketChannel;
import java.util.Random;
import java.util.concurrent.TimeUnit;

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
    // The client may drop incoming packets when too many are received in a burst, even within its window (the queues of its network stack
    // are bounded by the memory used by the packets, which is bigger than their payload). The lost data are retransmitted, but everything
    // following them too (go-back-N), and the relay has no congestion control: it is far more efficient not to trigger losses. This is also
    // the maximum amount of memory used to store the unacknowledged data of a connection.
    private static final int MAX_CLIENT_WINDOW = 1024 * 1024;

    // Maximum number of bytes read from the network socket at once
    private static final int READ_CHUNK_SIZE = 64 * 1024;

    // Number of duplicate ACKs indicating that a packet has been lost (RFC 5681)
    private static final int DUP_ACKS_THRESHOLD = 3;

    // Delay without any acknowledgement after which the unacknowledged data are retransmitted. It is doubled on every consecutive timeout.
    private static final long INITIAL_RTO = TimeUnit.MILLISECONDS.toNanos(500);
    private static final long MAX_RTO = TimeUnit.SECONDS.toNanos(8);

    // Delay without any packet from the client after which a half-open or half-closed connection is considered as abandoned.
    //
    // It is the minimal value recommended for the established connections by RFC 5382 (section 5): it is a bit longer than the default
    // interval between two keep-alive packets (2 hours).
    private static final long ABANDONED_TIMEOUT = TimeUnit.MINUTES.toNanos(2 * 60 + 4);

    // Maximum amount of data in transit to the client. It may be overridden by the environment variable GNIREHTET_MAX_CLIENT_WINDOW (in
    // bytes), to test the retransmission (the client drops packets if the value is too high).
    private static final int EFFECTIVE_MAX_CLIENT_WINDOW = getPositiveIntEnv("GNIREHTET_MAX_CLIENT_WINDOW", MAX_CLIENT_WINDOW);

    // Number of data packets after which one is deliberately not sent to the client, to test the retransmission (0 to never drop any
    // packet). It is set by the environment variable GNIREHTET_TEST_DROP_EVERY (testing only).
    private static final int TEST_DROP_INTERVAL = getPositiveIntEnv("GNIREHTET_TEST_DROP_EVERY", 0);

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

        /**
         * Indicate whether the relay may wait for a packet from the client forever: either the client did not acknowledge the SYN/ACK, or
         * the server closed the connection, but the client did not.
         * <p>
         * In the other states, either the connection may still receive data from the network, or something is retransmitted to the client
         * until it replies.
         *
         * @return {@code true} if only a packet from the client may change the state
         */
        public boolean isWaitingForClient() {
            return this == SYN_RECEIVED || this == FIN_WAIT_2;
        }
    }

    private final StreamBuffer clientToNetwork = new StreamBuffer(CLIENT_TO_NETWORK_CAPACITY);
    private final Packetizer networkToClient;

    // Data received from the network which are not acknowledged by the client yet: they may have to be retransmitted. The first byte has
    // sequence number theirAcknowledgementNumber, and the next byte to send has sequence number sequenceNumber.
    private final SendBuffer sendBuffer = new SendBuffer(EFFECTIVE_MAX_CLIENT_WINDOW);
    // sequence number following the last byte (or FIN) ever sent
    private int sendMax;
    // the network socket reached EOF (or must not be read anymore)
    private boolean networkEof;
    // the FIN must be sent again once the retransmitted data are sent
    private boolean finToResend;
    // number of consecutive duplicate ACKs received
    private int dupAcks;
    // registered to the client as a pending packet source
    private boolean pending;
    // last time a packet was received from the client, as returned by System.nanoTime()
    private long lastPacket = System.nanoTime();
    // last time the client acknowledged new data (or the first data in transit were sent), as returned by System.nanoTime()
    private long lastProgress = System.nanoTime();
    // current retransmission timeout, in nanoseconds
    private long rto = INITIAL_RTO;
    // number of data packets sent to the client, and how many of them contained data already sent
    private int dataPackets;
    private int retransmittedPackets;
    // only used for testing
    private final ForcedLoss forcedLoss = new ForcedLoss(TEST_DROP_INTERVAL);
    private boolean closed;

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
    // window field of the last packet received from the client (neither scaled nor limited)
    private int clientRawWindow;
    // shift count to apply to the window of the client (RFC 7323), TCPHeader.NO_WINDOW_SHIFT if the window scale option is not negotiated
    private int clientWindowShift = TCPHeader.NO_WINDOW_SHIFT;

    public TCPConnection(ConnectionId id, Client client, Selector selector, IPv4Header ipv4Header, TCPHeader tcpHeader) throws IOException {
        super(id, client);

        networkToClient = createPacketizer(ipv4Header, tcpHeader);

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

    private static int getPositiveIntEnv(String name, int defaultValue) {
        try {
            String value = System.getenv(name);
            int parsed = value == null ? 0 : Integer.parseInt(value);
            return parsed > 0 ? parsed : defaultValue;
        } catch (NumberFormatException | SecurityException e) {
            return defaultValue;
        }
    }

    // Create the packetizer building the packets to send to the client, in response to the packets having the headers passed as parameters.
    private static Packetizer createPacketizer(IPv4Header ipv4Header, TCPHeader tcpHeader) {
        TCPHeader shrinkedTcpHeader = tcpHeader.copy();
        shrinkedTcpHeader.shrinkOptions(); // no TCP options
        shrinkedTcpHeader.setWindow(WINDOW);

        Packetizer packetizer = new Packetizer(ipv4Header, shrinkedTcpHeader);
        packetizer.getResponseIPv4Header().swapSourceAndDestination();
        packetizer.getResponseTransportHeader().swapSourceAndDestination();
        return packetizer;
    }

    /**
     * Reject a packet which does not belong to any connection, without connecting to the network.
     * <p>
     * Either the packet does not open a connection (typically, it has been received after its connection has been closed), or its
     * connection cannot be opened.
     *
     * @param client the client which sent the packet
     * @param packet the packet to reject
     */
    public static void reject(Client client, IPv4Packet packet) {
        TCPHeader tcpHeader = (TCPHeader) packet.getTransportHeader();
        if (tcpHeader.isRst()) {
            // never reply to a RST
            return;
        }
        Packetizer packetizer = createPacketizer(packet.getIpv4Header(), tcpHeader);
        TCPHeader responseHeader = (TCPHeader) packetizer.getResponseTransportHeader();
        if (tcpHeader.isSyn()) {
            // the RST must acknowledge the SYN, otherwise the client ignores it (RFC 793)
            responseHeader.setSequenceNumber(0);
            responseHeader.setAcknowledgementNumber(tcpHeader.getSequenceNumber() + 1);
            responseHeader.setFlags(TCPHeader.FLAG_RST | TCPHeader.FLAG_ACK);
        } else {
            // make a RST in the window client
            responseHeader.setSequenceNumber(tcpHeader.getAcknowledgementNumber());
            responseHeader.setAcknowledgementNumber(0);
            responseHeader.setFlags(TCPHeader.FLAG_RST);
        }
        // losing this packet is harmless
        client.sendToClient(packetizer.packetizeEmptyPayload());
    }

    @Override
    public void disconnect() {
        closed = true;
        logi(TAG, "Close");
        logd(TAG, dataPackets + " data packets sent to client, including " + retransmittedPackets + " retransmitted");
        selectionKey.cancel();
        try {
            channel.close();
        } catch (IOException e) {
            loge(TAG, "Cannot close connection channel", e);
        }
    }

    private void processReceive() {
        try {
            // The data are not sent to the client directly: they are stored until the client acknowledges them, so that they can be
            // retransmitted.
            int r = sendBuffer.readFrom(channel, READ_CHUNK_SIZE);
            if (r == -1) {
                logd(TAG, "Network EOF");
                networkEof = true;
            }
            flush();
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

    /**
     * Send to the client the data which are not sent yet, within the limits of its window and of the client buffer, then the FIN once all
     * the data are sent.
     */
    private void flush() {
        if (closed || state == null || !state.isConnected()) {
            return;
        }
        while (true) {
            int offset = getSentLength();
            int unsent = Math.max(0, sendBuffer.size() - offset);
            int length = Math.min(Math.min(unsent, getRemainingClientWindow()), MAX_PAYLOAD_SIZE);
            if (length <= 0) {
                break;
            }
            boolean firstRetransmission = offset == 0 && hasUnacknowledged();
            if (forcedLoss.mustLose(sequenceNumber, firstRetransmission)) {
                // pretend that the packet has been sent
                logd(TAG, "Dropping a packet (testing)");
            } else {
                updateHeaders(TCPHeader.FLAG_ACK | TCPHeader.FLAG_PSH);
                IPv4Packet packet = networkToClient.packetize(sendBuffer.slice(offset, length));
                if (!sendStreamDataToClient(packet)) {
                    // the client buffer is full: it will call back once some space is available
                    if (!pending) {
                        pending = true;
                        registerPendingPacketSource(this);
                    }
                    return;
                }
                logd(TAG, "Packet (" + length + " bytes) sent to client " + numbers());
                if (Log.isVerboseEnabled()) {
                    logv(TAG, Binary.buildPacketString(packet.getRaw()));
                }
            }
            ++dataPackets;
            if (isRetransmitting()) {
                ++retransmittedPackets;
            }
            advanceSequenceNumber(length);
        }

        if (networkEof && getSentLength() >= sendBuffer.size()) {
            // all the data are sent
            if (finSequenceNumber == null) {
                sendFin();
            } else if (finToResend) {
                resendFin();
            }
        }
    }

    // Number of bytes of the send buffer which are already sent (the sequence number also counts the FIN, which is not stored in the
    // buffer).
    private int getSentLength() {
        // in Java, (signed) integer overflow is well-defined: it wraps around
        return sequenceNumber - theirAcknowledgementNumber;
    }

    // Whether some data (or the FIN) sent to the client are not acknowledged.
    private boolean hasUnacknowledged() {
        return sendMax != theirAcknowledgementNumber;
    }

    // Increment the sequence number once data (or a FIN) are sent.
    private void advanceSequenceNumber(int length) {
        if (!hasUnacknowledged()) {
            // first data in transit: (re)start the retransmission timer
            lastProgress = System.nanoTime();
            rto = INITIAL_RTO;
        }
        sequenceNumber += length;
        if (!isRetransmitting()) {
            sendMax = sequenceNumber;
        }
    }

    // Whether the next byte to send has already been sent.
    private boolean isRetransmitting() {
        // in Java, (signed) integer overflow is well-defined: it wraps around
        return sequenceNumber - sendMax < 0;
    }

    /**
     * Handle the acknowledgement number of a packet received from the client.
     *
     * @param ack                the acknowledgement number
     * @param duplicateCandidate {@code false} if the packet may not be considered as a duplicate ACK (it has a payload, a SYN or FIN flag,
     *                           or it updates the window)
     */
    private void handleAcknowledgementNumber(int ack, boolean duplicateCandidate) {
        int acked = ack - theirAcknowledgementNumber;
        int unacknowledged = sendMax - theirAcknowledgementNumber;
        if (acked == 0) {
            if (duplicateCandidate && unacknowledged > 0) {
                ++dupAcks;
                if (dupAcks == DUP_ACKS_THRESHOLD) {
                    logd(TAG, dupAcks + " duplicate ACKs, retransmitting from " + ack);
                    retransmit();
                }
            }
            return;
        }
        if (acked < 0 || acked > unacknowledged) {
            // acknowledgement of data never sent (or an obsolete packet), ignore it
            return;
        }

        theirAcknowledgementNumber = ack;
        // the FIN is acknowledged like a byte, but it is not stored in the buffer
        sendBuffer.consume(Math.min(acked, sendBuffer.size()));
        if (ack - sequenceNumber > 0) {
            // during a retransmission, the client acknowledges data it had already received
            sequenceNumber = ack;
        }
        dupAcks = 0;
        lastProgress = System.nanoTime();
        rto = INITIAL_RTO;
    }

    /**
     * Send again all the data which are not acknowledged by the client (go-back-N).
     * <p>
     * The data are actually sent by the next call to {@link #flush()}.
     */
    private void retransmit() {
        sequenceNumber = theirAcknowledgementNumber;
        if (finSequenceNumber != null) {
            finToResend = true;
        }
    }

    // Send the FIN to the client, once all the data from the network are sent.
    private void sendFin() {
        sendEmptyPacketToClient(TCPHeader.FLAG_FIN | TCPHeader.FLAG_ACK);

        finSequenceNumber = sequenceNumber;
        advanceSequenceNumber(1); // FIN counts for 1 byte
        if (state == State.CLOSE_WAIT) {
            state = State.LAST_ACK;
        } else {
            state = State.FIN_WAIT_1;
        }
        logd(TAG, "State = " + state);
    }

    // Send the FIN again, after a retransmission of the data preceding it.
    private void resendFin() {
        finToResend = false;
        sendEmptyPacketToClient(TCPHeader.FLAG_FIN | TCPHeader.FLAG_ACK);
        advanceSequenceNumber(1); // FIN counts for 1 byte
    }

    @Override
    public void tick(long now) {
        if (closed || state == null) {
            return;
        }
        if (state.isWaitingForClient() && now - lastPacket >= ABANDONED_TIMEOUT) {
            logi(TAG, "Abandoned by the client, resetting");
            resetConnection();
            return;
        }
        if (!state.isConnected() || !hasUnacknowledged()) {
            return;
        }
        if (now - lastProgress < rto) {
            return;
        }
        logd(TAG, "No acknowledgement for " + TimeUnit.NANOSECONDS.toMillis(rto) + " ms, retransmitting from " + theirAcknowledgementNumber);
        lastProgress = now;
        rto = Math.min(rto * 2, MAX_RTO);
        dupAcks = 0;
        retransmit();
        flush();
        updateInterests();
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
        return openChannel(getRewrittenDestination());
    }

    static SocketChannel openChannel(InetSocketAddress destination) throws IOException {
        SocketChannel socketChannel = SocketChannel.open();
        try {
            socketChannel.configureBlocking(false);
            // The TCP stack of the client has already decided when to send its data (according to the options of the socket of the
            // application), so never delay them.
            socketChannel.socket().setTcpNoDelay(true);
            socketChannel.connect(destination);
        } catch (IOException e) {
            socketChannel.close();
            throw e;
        }
        return socketChannel;
    }

    @Override
    public void sendToNetwork(IPv4Packet packet) {
        lastPacket = System.nanoTime();
        handlePacket(packet);
        logd(TAG, "current ack=" + acknowledgementNumber);
        if (!closed) {
            // the client may have acknowledged data or opened its window
            flush();
        }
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

        boolean windowUpdated = tcpHeader.getWindow() != clientRawWindow;
        clientRawWindow = tcpHeader.getWindow();
        // the window of a non-SYN packet is scaled if the window scale option has been negotiated
        clientWindow = Math.min(tcpHeader.getWindow() << Math.max(clientWindowShift, 0), EFFECTIVE_MAX_CLIENT_WINDOW);

        logd(TAG, "Receiving expected paquet " + packetSequenceNumber + " (flags = " + tcpHeader.getFlags() + ")");

        if (tcpHeader.isRst()) {
            logd(TAG, "Reset requested, closing");
            close();
            return;
        }

        if (tcpHeader.isAck()) {
            logd(TAG, "Client acked " + tcpHeader.getAcknowledgementNumber());
            boolean connected = state.isConnected();
            handleAck(packet);
            if (connected && !closed) {
                boolean duplicateCandidate = packet.getPayloadLength() == 0 && !windowUpdated && !tcpHeader.isFin();
                handleAcknowledgementNumber(tcpHeader.getAcknowledgementNumber(), duplicateCandidate);
            }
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
        clientRawWindow = clientWindow;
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
                // the network socket will not be read anymore
                networkEof = true;
                state = State.CLOSE_WAIT;
                if (getSentLength() < sendBuffer.size()) {
                    // Some data received from the network are not sent to the client yet: acknowledge its FIN now, our FIN will be sent
                    // once all the data are sent.
                    sendEmptyPacketToClient(TCPHeader.FLAG_ACK);
                    logd(TAG, "State = " + state);
                } else {
                    // do not wait for the real network connection: the FIN is sent immediately, and the state is switched to LAST_ACK
                    // (bypass CLOSE_WAIT)
                    sendFin();
                }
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
        // nothing is waiting for an acknowledgement yet
        theirAcknowledgementNumber = sequenceNumber;
        sendMax = sequenceNumber;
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
        if (!state.isConnected() || state.isClosed() || networkEof) {
            return false;
        }
        // read from the network only if the data can be stored until the client acknowledges them
        return sendBuffer.remaining() > 0;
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
    public void sendPending() {
        pending = false;
        if (!closed) {
            flush();
            updateInterests();
        }
    }
}
