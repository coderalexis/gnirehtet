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

import java.nio.ByteBuffer;

@SuppressWarnings("checkstyle:MagicNumber")
public class TCPHeader implements TransportHeader {

    public static final int FLAG_FIN = 1 << 0;
    public static final int FLAG_SYN = 1 << 1;
    public static final int FLAG_RST = 1 << 2;
    public static final int FLAG_PSH = 1 << 3;
    public static final int FLAG_ACK = 1 << 4;
    public static final int FLAG_URG = 1 << 5;

    /**
     * Value returned by {@link #getWindowShift()} if the header has no window scale option.
     */
    public static final int NO_WINDOW_SHIFT = -1;

    private static final int BASE_HEADER_LENGTH = 20;

    private static final int OPTION_END = 0;
    private static final int OPTION_NOP = 1;
    private static final int OPTION_MSS = 2;
    private static final int OPTION_MSS_LENGTH = 4;
    private static final int OPTION_WINDOW_SCALE = 3;
    private static final int OPTION_WINDOW_SCALE_LENGTH = 3;
    // RFC 7323: the shift count must be limited to 14
    private static final int MAX_WINDOW_SHIFT = 14;

    private final ByteBuffer raw;
    private int sourcePort;
    private int destinationPort;
    private int headerLength;
    private int sequenceNumber;
    private int acknowledgementNumber;
    private int flags;
    private int window;

    public TCPHeader(ByteBuffer raw) {
        this.raw = raw;
        sourcePort = Short.toUnsignedInt(raw.getShort(0));
        destinationPort = Short.toUnsignedInt(raw.getShort(2));

        sequenceNumber = raw.getInt(4);
        acknowledgementNumber = raw.getInt(8);

        short dataOffsetAndFlags = raw.getShort(12);
        headerLength = (dataOffsetAndFlags & 0xf000) >> 10;
        flags = dataOffsetAndFlags & 0x1ff;

        window = Short.toUnsignedInt(raw.getShort(14));

        raw.limit(headerLength);
    }

    public int getWindow() {
        return window;
    }

    public void setWindow(int window) {
        this.window = window;
        raw.putShort(14, (short) window);
    }

    /**
     * Find the window scale option (RFC 7323) in the header options.
     *
     * @return the shift count, or {@link #NO_WINDOW_SHIFT} if the header has no window scale option
     */
    public int getWindowShift() {
        int end = raw.limit();
        int i = BASE_HEADER_LENGTH;
        while (i < end) {
            int kind = raw.get(i) & 0xff;
            if (kind == OPTION_END) {
                break;
            }
            if (kind == OPTION_NOP) {
                ++i;
                continue;
            }
            if (i + 1 >= end) {
                // malformed option
                break;
            }
            int length = raw.get(i + 1) & 0xff;
            if (length < 2 || i + length > end) {
                // malformed option
                break;
            }
            if (kind == OPTION_WINDOW_SCALE && length == OPTION_WINDOW_SCALE_LENGTH) {
                return Math.min(raw.get(i + 2) & 0xff, MAX_WINDOW_SHIFT);
            }
            i += length;
        }
        return NO_WINDOW_SHIFT;
    }

    /**
     * Build the maximum segment size option to be appended to a TCP header.
     *
     * @param mss the maximum segment size
     * @return the raw option
     */
    public static byte[] createMssOption(int mss) {
        return new byte[] {OPTION_MSS, OPTION_MSS_LENGTH, (byte) (mss >> 8), (byte) mss};
    }

    /**
     * Build the window scale option (padded to 4 bytes) to be appended to a TCP header.
     *
     * @param shift the shift count
     * @return the raw option
     */
    public static byte[] createWindowScaleOption(int shift) {
        return new byte[] {OPTION_NOP, OPTION_WINDOW_SCALE, OPTION_WINDOW_SCALE_LENGTH, (byte) shift};
    }

    @Override
    public int getSourcePort() {
        return sourcePort;
    }

    @Override
    public int getDestinationPort() {
        return destinationPort;
    }

    @Override
    public void setSourcePort(int sourcePort) {
        this.sourcePort = sourcePort;
        raw.putShort(0, (short) sourcePort);
    }

    @Override
    public void setDestinationPort(int destinationPort) {
        this.destinationPort = destinationPort;
        raw.putShort(2, (short) destinationPort);
    }

    public int getSequenceNumber() {
        return sequenceNumber;
    }

    public void setSequenceNumber(int sequenceNumber) {
        this.sequenceNumber = sequenceNumber;
        raw.putInt(4, sequenceNumber);
    }

    public int getAcknowledgementNumber() {
        return acknowledgementNumber;
    }

    public void setAcknowledgementNumber(int acknowledgementNumber) {
        this.acknowledgementNumber = acknowledgementNumber;
        raw.putInt(8, acknowledgementNumber);
    }

    @Override
    public int getHeaderLength() {
        return headerLength;
    }

    @Override
    public void setPayloadLength(int payloadLength) {
        // do nothing
    }

    public int getFlags() {
        return flags;
    }

    public void setFlags(int flags) {
        this.flags = flags;
        short dataOffsetAndFlags = raw.getShort(12);
        dataOffsetAndFlags = (short) (dataOffsetAndFlags & 0xfe00 | flags & 0x1ff);
        raw.putShort(12, dataOffsetAndFlags);
    }

    public void shrinkOptions() {
        setDataOffset(5);
        raw.limit(20);
    }

    private void setDataOffset(int dataOffset) {
        short dataOffsetAndFlags = raw.getShort(12);
        dataOffsetAndFlags = (short) (dataOffsetAndFlags & 0x0fff | (dataOffset << 12));
        raw.putShort(12, dataOffsetAndFlags);
        headerLength = dataOffset << 2;
    }

    public boolean isFin() {
        return (flags & FLAG_FIN) != 0;
    }

    public boolean isSyn() {
        return (flags & FLAG_SYN) != 0;
    }

    public boolean isRst() {
        return (flags & FLAG_RST) != 0;
    }

    public boolean isPsh() {
        return (flags & FLAG_PSH) != 0;
    }

    public boolean isAck() {
        return (flags & FLAG_ACK) != 0;
    }

    public boolean isUrg() {
        return (flags & FLAG_URG) != 0;
    }

    @Override
    public ByteBuffer getRaw() {
        raw.rewind();
        return raw.slice();
    }

    @Override
    public TCPHeader copyTo(ByteBuffer target) {
        raw.rewind();
        ByteBuffer slice = Binary.slice(target, target.position(), getHeaderLength());
        target.put(raw);
        return new TCPHeader(slice);
    }

    public TCPHeader copy() {
        return new TCPHeader(Binary.copy(raw));
    }

    @Override
    public void computeChecksum(IPv4Header ipv4Header, ByteBuffer payload) {
        // checksum computation is the most CPU-intensive task in gnirehtet
        // prefer optimization over readability
        byte[] rawArray = raw.array();
        int rawOffset = raw.arrayOffset();

        byte[] payloadArray = payload.array();
        int payloadOffset = payload.arrayOffset();

        // pseudo-header checksum (cf rfc793 section 3.1)

        int source = ipv4Header.getSource();
        int destination = ipv4Header.getDestination();
        int length = ipv4Header.getTotalLength() - ipv4Header.getHeaderLength();
        assert (length & ~0xffff) == 0 : "Length cannot take more than 16 bits"; // by design

        int sum = source >>> 16;
        sum += source & 0xffff;
        sum += destination >>> 16;
        sum += destination & 0xffff;
        sum += IPv4Header.Protocol.TCP.getNumber();
        sum += length;

        // reset checksum field
        setChecksum((short) 0);

        for (int i = 0; i < headerLength / 2; ++i) {
            // compute a 16-bit value from two 8-bit values manually
            sum += ((rawArray[rawOffset + 2 * i] & 0xff) << 8) | (rawArray[rawOffset + 2 * i + 1] & 0xff);
        }

        int payloadLength = length - headerLength;
        assert payloadLength == payload.limit() : "Payload length does not match";
        for (int i = 0; i < payloadLength / 2; ++i) {
            // compute a 16-bit value from two 8-bit values manually
            sum += ((payloadArray[payloadOffset + 2 * i] & 0xff) << 8) | (payloadArray[payloadOffset + 2 * i + 1] & 0xff);
        }
        if (payloadLength % 2 != 0) {
            sum += (payloadArray[payloadOffset + payloadLength - 1] & 0xff) << 8;
        }

        while ((sum & ~0xffff) != 0) {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        setChecksum((short) ~sum);
    }

    private void setChecksum(short checksum) {
        raw.putShort(16, checksum);
    }

    public short getChecksum() {
        return raw.getShort(16);
    }
}
