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

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.Channels;
import java.nio.channels.ReadableByteChannel;
import java.util.Arrays;

@SuppressWarnings("checkstyle:MagicNumber")
public class SendBufferTest {

    private static byte[] createData(int length) {
        byte[] data = new byte[length];
        for (int i = 0; i < length; ++i) {
            data[i] = (byte) (i * 7);
        }
        return data;
    }

    private static byte[] read(SendBuffer buffer, int offset, int length) {
        ByteBuffer slice = buffer.slice(offset, length);
        byte[] result = new byte[slice.remaining()];
        slice.get(result);
        return result;
    }

    @Test
    public void testAppendAndConsume() throws IOException {
        byte[] data = createData(10);
        ReadableByteChannel channel = Channels.newChannel(new ByteArrayInputStream(data));
        SendBuffer buffer = new SendBuffer(8);
        Assert.assertEquals(8, buffer.remaining());

        Assert.assertEquals(5, buffer.readFrom(channel, 5));
        Assert.assertEquals(5, buffer.size());
        Assert.assertArrayEquals(Arrays.copyOfRange(data, 0, 5), read(buffer, 0, 5));
        Assert.assertArrayEquals(Arrays.copyOfRange(data, 2, 5), read(buffer, 2, 3));

        // limited by the remaining space
        Assert.assertEquals(3, buffer.readFrom(channel, 100));
        Assert.assertEquals(0, buffer.remaining());
        Assert.assertArrayEquals(Arrays.copyOfRange(data, 0, 8), read(buffer, 0, 8));

        buffer.consume(6);
        Assert.assertEquals(2, buffer.size());
        Assert.assertEquals(6, buffer.remaining());
        Assert.assertArrayEquals(Arrays.copyOfRange(data, 6, 8), read(buffer, 0, 2));

        Assert.assertEquals(2, buffer.readFrom(channel, 100));
        Assert.assertArrayEquals(Arrays.copyOfRange(data, 6, 10), read(buffer, 0, 4));

        // EOF
        buffer.consume(1);
        Assert.assertEquals(-1, buffer.readFrom(channel, 100));

        buffer.consume(3);
        Assert.assertEquals(0, buffer.size());
        Assert.assertEquals(8, buffer.remaining());
    }

    @Test
    public void testGrowAndMoveKeepData() throws IOException {
        int capacity = 1024 * 1024;
        byte[] data = createData(8 * capacity);
        ReadableByteChannel channel = Channels.newChannel(new ByteArrayInputStream(data));
        SendBuffer buffer = new SendBuffer(capacity);
        int written = 0;
        int consumed = 0;
        // consume by chunks of a size which is not a divisor of the storage size
        while (consumed < data.length) {
            if (written < data.length && buffer.remaining() > 0) {
                written += buffer.readFrom(channel, 50_000);
            }
            int count = Math.min(buffer.size(), 33_333);
            Assert.assertArrayEquals(Arrays.copyOfRange(data, consumed, consumed + count), read(buffer, 0, count));
            buffer.consume(count);
            consumed += count;
            Assert.assertEquals(written - consumed, buffer.size());
            Assert.assertTrue(buffer.size() <= capacity);
        }
        Assert.assertEquals(0, buffer.size());
    }

    @Test(expected = IndexOutOfBoundsException.class)
    public void testSliceOutOfBounds() {
        new SendBuffer(8).slice(0, 1);
    }
}
