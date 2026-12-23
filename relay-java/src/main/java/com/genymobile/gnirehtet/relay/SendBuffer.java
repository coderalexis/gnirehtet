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
import java.util.Arrays;

/**
 * Buffer storing the data sent to the client until they are acknowledged, so that they can be retransmitted.
 * <p>
 * The data are appended at the end, and consumed from the beginning. They may be read (without being consumed) from any offset.
 */
public class SendBuffer {

    private static final int INITIAL_SIZE = 64 * 1024;

    private final int capacity;
    private byte[] data;
    // the data are stored in [start, end)
    private int start;
    private int end;

    public SendBuffer(int capacity) {
        this.capacity = capacity;
        data = new byte[Math.min(INITIAL_SIZE, capacity)];
    }

    /**
     * Return the number of bytes stored.
     *
     * @return the number of bytes stored
     */
    public int size() {
        return end - start;
    }

    /**
     * Return the number of bytes which may still be stored.
     *
     * @return the number of bytes which may still be stored
     */
    public int remaining() {
        return capacity - size();
    }

    /**
     * Append at most {@code maxChunkSize} bytes read from the channel (limited by the remaining space).
     *
     * @param channel      the channel to read from
     * @param maxChunkSize the maximum number of bytes to read
     * @return the number of bytes read, or {@code -1} on EOF
     * @throws IOException if an I/O error occurs
     */
    public int readFrom(ReadableByteChannel channel, int maxChunkSize) throws IOException {
        int chunkSize = Math.min(maxChunkSize, remaining());
        if (chunkSize <= 0) {
            throw new IllegalStateException("SendBuffer is full, check remaining() first");
        }
        ensureWritable(chunkSize);
        int r = channel.read(ByteBuffer.wrap(data, end, chunkSize));
        if (r > 0) {
            end += r;
        }
        return r;
    }

    // Make sure that chunkSize bytes can be written at the end of the storage.
    private void ensureWritable(int chunkSize) {
        if (data.length - end >= chunkSize) {
            return;
        }
        int size = size();
        int required = size + chunkSize;
        if (required > data.length) {
            // grow (the capacity is never exceeded, because chunkSize <= remaining())
            int newLength = (int) Math.min(capacity, Math.max(required, 2L * data.length));
            data = Arrays.copyOfRange(data, start, start + newLength);
        } else {
            // move the data to the beginning of the storage
            System.arraycopy(data, start, data, 0, size);
        }
        start = 0;
        end = size;
    }

    /**
     * Return a view of {@code length} bytes stored from {@code offset} (the data are not copied).
     *
     * @param offset the offset of the first byte, relative to the first byte stored
     * @param length the number of bytes
     * @return a buffer wrapping the requested data
     */
    public ByteBuffer slice(int offset, int length) {
        if (offset < 0 || length < 0 || offset + length > size()) {
            throw new IndexOutOfBoundsException("offset=" + offset + ", length=" + length + ", size=" + size());
        }
        return ByteBuffer.wrap(data, start + offset, length);
    }

    /**
     * Remove the {@code count} first bytes.
     *
     * @param count the number of bytes to remove
     */
    public void consume(int count) {
        if (count < 0 || count > size()) {
            throw new IllegalArgumentException("count=" + count + ", size=" + size());
        }
        start += count;
        if (start == end) {
            // empty: restart from the beginning without any copy
            start = 0;
            end = 0;
        }
    }
}
