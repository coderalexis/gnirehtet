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
import java.nio.channels.ReadableByteChannel;

public class IPv4PacketBuffer {

    private static final String TAG = IPv4PacketBuffer.class.getSimpleName();

    private static final int IPV6_HEADER_LENGTH = 40;

    private final ByteBuffer buffer = ByteBuffer.allocate(IPv4Packet.MAX_PACKET_LENGTH);

    // Number of bytes of the current IPv6 packet which are not skipped yet. An IPv6 packet may be larger than the buffer, so it is skipped
    // progressively.
    private int remainingToSkip;
    private boolean ipv6Logged;

    public int readFrom(ReadableByteChannel channel) throws IOException {
        return channel.read(buffer);
    }

    /**
     * Skip the IPv6 packets in front of the buffer.
     * <p>
     * The client only sends IPv6 packets if it has been started with an IPv6 route, by the Rust relay. They cannot be relayed, but their
     * length is known, so the IPv4 packets following them can.
     */
    @SuppressWarnings("checkstyle:MagicNumber")
    private void skipIPv6Packets() {
        while (true) {
            if (remainingToSkip > 0) {
                int skipped = Math.min(remainingToSkip, buffer.remaining());
                remainingToSkip -= skipped;
                // the next packet must start at position 0
                buffer.position(skipped);
                buffer.compact().flip();
            }
            // the payload length is stored on 16 bits, at offset 4
            if (IPv4Header.readVersion(buffer) != 6 || buffer.remaining() < 6) {
                return;
            }
            remainingToSkip = IPV6_HEADER_LENGTH + Short.toUnsignedInt(buffer.getShort(4));
            if (!ipv6Logged) {
                Log.w(TAG, "Dropping the IPv6 packets of the client: IPv6 requires the Rust relay (logged only once)");
                ipv6Logged = true;
            }
        }
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    private int getAvailablePacketLength() throws IOException {
        int version = IPv4Header.readVersion(buffer);
        if (version == 6) {
            // not enough data to know its length
            return 0;
        }
        if (version != -1 && version != 4) {
            throw new IOException("Unsupported IP version: " + version);
        }
        int length = IPv4Header.readLength(buffer);
        if (length == -1) {
            // no packet
            return 0;
        }
        if (length < 20) {
            throw new IOException("Invalid IPv4 packet length: " + length);
        }
        if (length > buffer.remaining()) {
            // no full packet available
            return 0;
        }
        return length;
    }

    /**
     * Return the packet in front of the buffer. The IPv6 packets are ignored.
     *
     * @return the packet, or {@code null} if it is not complete
     * @throws IOException if the buffer does not contain an IP packet. In that case, the start of the next packet is unknown, so the
     *                     buffer must not be used anymore.
     */
    public IPv4Packet asIPv4Packet() throws IOException {
        buffer.flip();
        skipIPv6Packets();
        int length = getAvailablePacketLength();
        if (length == 0) {
            buffer.compact();
            return null;
        }
        int limit = buffer.limit();
        buffer.limit(length).position(0);
        ByteBuffer packetBuffer = buffer.slice();
        buffer.limit(limit).position(length);
        // In order to avoid copies, packetBuffer is shared with this IPv4Packet instance that is returned.
        // Don't use it after another call to next()!
        return new IPv4Packet(packetBuffer);
    }

    public void next() {
        buffer.compact();
    }
}
