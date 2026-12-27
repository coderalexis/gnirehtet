/*
 * Copyright (C) 2017 Genymobile
 * Copyright (C) 2026 David MANZI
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

package com.genymobile.gnirehtet;

import android.util.Log;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.ByteBuffer;

/**
 * Wrapper for writing one IP packet (v4 or v6) at a time to an {@link OutputStream}.
 * <p>
 * The input is a stream of packets without any delimiter: the length of every packet is read from its header. As a
 * consequence, if a header is invalid, then there is no way to know where the next packet starts, so
 * {@code write()} throws an {@link InvalidPacketException}, and the stream must not be used anymore until
 * {@link #reset()} is called.
 */
@SuppressWarnings("checkstyle:MagicNumber")
public class IPPacketOutputStream extends OutputStream {

    private static final String TAG = IPPacketOutputStream.class.getSimpleName();

    private static final int IPV4_MIN_HEADER_LENGTH = 20;
    private static final int IPV6_HEADER_LENGTH = 40;

    // The length is stored on 16 bits, but contrary to IPv4, the length of an IPv6 packet does not include its header
    static final int MAX_IP_PACKET_LENGTH = IPV6_HEADER_LENGTH + 65535;

    private final OutputStream target;
    // must always accept 1 full packet + any partial packet
    private final ByteBuffer buffer = ByteBuffer.allocate(2 * MAX_IP_PACKET_LENGTH);

    public IPPacketOutputStream(OutputStream target) {
        this.target = target;
    }

    @Override
    public void close() throws IOException {
        target.close();
    }

    @Override
    public void flush() throws IOException {
        target.flush();
    }

    /**
     * Forget the partial packet received so far (if any): the next byte written is the first one of a packet.
     */
    public void reset() {
        buffer.clear();
    }

    @Override
    public void write(byte[] b, int off, int len) throws IOException {
        if (len > MAX_IP_PACKET_LENGTH) {
            throw new IOException("IPPacketOutputStream does not support writing more than one packet at a time");
        }
        // by design, the buffer must always have enough space for one packet
        if (BuildConfig.DEBUG && len > buffer.remaining()) {
            Log.e(TAG, len  + " must be <= than " + buffer.remaining());
            Log.e(TAG, buffer.toString());
            throw new AssertionError("Buffer is unexpectedly full");
        }
        buffer.put(b, off, len);
        buffer.flip();
        sink();
        buffer.compact();
    }

    @Override
    public void write(int b) throws IOException {
        if (!buffer.hasRemaining()) {
            throw new IOException("IPPacketOutputStream buffer is full");
        }
        buffer.put((byte) b);
        buffer.flip();
        sink();
        buffer.compact();
    }

    private void sink() throws IOException {
        // sink all packets
        while (sinkPacket()) {
            // continue
        }
    }

    private boolean sinkPacket() throws IOException {
        int packetLength = readPacketLength(buffer);
        if (packetLength == -1 || packetLength > buffer.remaining()) {
            // no packet
            return false;
        }

        target.write(buffer.array(), buffer.arrayOffset() + buffer.position(), packetLength);
        buffer.position(buffer.position() + packetLength);
        return true;
    }

    /**
     * Read the packet IP version, assuming that an IP packets is stored at the current position.
     *
     * @param buffer the buffer
     * @return the IP version, or {@code -1} if not available
     */
    public static int readPacketVersion(ByteBuffer buffer) {
        if (!buffer.hasRemaining()) {
            // buffer is empty
            return -1;
        }
        // version is stored in the 4 first bits
        byte versionAndIHL = buffer.get(buffer.position());
        return (versionAndIHL & 0xf0) >> 4;
    }

    /**
     * Read the packet length, assuming that an IP packet is stored at the current position.
     *
     * @param buffer the buffer
     * @return the packet length (including the IP header), or {@code -1} if not available
     * @throws InvalidPacketException if the buffer does not contain an IP packet
     */
    public static int readPacketLength(ByteBuffer buffer) throws InvalidPacketException {
        int version = readPacketVersion(buffer);
        switch (version) {
            case -1:
                return -1;
            case 4:
                if (buffer.remaining() < 4) {
                    // buffer does not even contain the length field
                    return -1;
                }
                // packet length is 16 bits starting at offset 2
                int packetLength = Binary.unsigned(buffer.getShort(buffer.position() + 2));
                if (packetLength < IPV4_MIN_HEADER_LENGTH) {
                    throw new InvalidPacketException("Invalid IPv4 packet length: " + packetLength);
                }
                return packetLength;
            case 6:
                if (buffer.remaining() < 6) {
                    // buffer does not even contain the length field
                    return -1;
                }
                // payload length is 16 bits starting at offset 4
                return IPV6_HEADER_LENGTH + Binary.unsigned(buffer.getShort(buffer.position() + 4));
            default:
                throw new InvalidPacketException("Unsupported IP version: " + version);
        }
    }
}
