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

    private final ByteBuffer buffer = ByteBuffer.allocate(IPv4Packet.MAX_PACKET_LENGTH);

    public int readFrom(ReadableByteChannel channel) throws IOException {
        return channel.read(buffer);
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    private int getAvailablePacketLength() throws IOException {
        int version = IPv4Header.readVersion(buffer);
        if (version == 6) {
            throw new IOException("IPv6 packet received, but IPv6 requires the Rust relay");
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
     * Return the packet in front of the buffer.
     *
     * @return the packet, or {@code null} if it is not complete
     * @throws IOException if the buffer does not contain an IPv4 packet. In that case, the start of the next packet is unknown, so the
     *                     buffer must not be used anymore.
     */
    public IPv4Packet asIPv4Packet() throws IOException {
        buffer.flip();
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
