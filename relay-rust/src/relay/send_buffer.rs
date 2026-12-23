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

use std::io;

/// Once this number of bytes has been consumed, the remaining data are moved to the beginning of
/// the storage.
const COMPACT_THRESHOLD: usize = 64 * 1024;

/// Buffer storing the data sent to the client until they are acknowledged, so that they can be
/// retransmitted.
///
/// The data are appended at the end, and consumed from the beginning. They may be read (without
/// being consumed) from any offset.
pub struct SendBuffer {
    data: Vec<u8>,
    // index of the first non-consumed byte in data
    start: usize,
    capacity: usize,
}

impl SendBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            data: Vec::new(),
            start: 0,
            capacity,
        }
    }

    /// Number of bytes stored.
    pub fn len(&self) -> usize {
        self.data.len() - self.start
    }

    /// Number of bytes which may still be stored.
    pub fn free(&self) -> usize {
        self.capacity - self.len()
    }

    /// Append at most `max_chunk_size` bytes read from the source (limited by the free space).
    ///
    /// Return the number of bytes read (0 means EOF, so the buffer must not be full).
    pub fn read_from<R: io::Read>(
        &mut self,
        source: &mut R,
        max_chunk_size: usize,
    ) -> io::Result<usize> {
        let chunk_size = max_chunk_size.min(self.free());
        assert!(chunk_size > 0, "SendBuffer is full, check free() first");
        let previous_len = self.data.len();
        self.data.resize(previous_len + chunk_size, 0);
        let result = source.read(&mut self.data[previous_len..]);
        let read = *result.as_ref().unwrap_or(&0);
        self.data.truncate(previous_len + read);
        result
    }

    /// Return the data stored from `offset`.
    pub fn slice_from(&self, offset: usize) -> &[u8] {
        &self.data[self.start + offset..]
    }

    /// Remove the `count` first bytes.
    pub fn consume(&mut self, count: usize) {
        assert!(count <= self.len());
        self.start += count;
        if self.start == self.data.len() {
            // empty: restart from the beginning without any copy
            self.data.clear();
            self.start = 0;
        } else if self.start >= COMPACT_THRESHOLD && self.start >= self.len() {
            // the remaining data are smaller than the hole, so the copy is cheap (amortized)
            self.data.drain(..self.start);
            self.start = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn create_data(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7) as u8).collect()
    }

    #[test]
    fn append_and_consume() {
        let data = create_data(10);
        let mut cursor = Cursor::new(&data);
        let mut buffer = SendBuffer::new(8);
        assert_eq!(8, buffer.free());

        assert_eq!(5, buffer.read_from(&mut cursor, 5).unwrap());
        assert_eq!(5, buffer.len());
        assert_eq!(&data[..5], buffer.slice_from(0));
        assert_eq!(&data[2..5], buffer.slice_from(2));

        // limited by the free space
        assert_eq!(3, buffer.read_from(&mut cursor, 100).unwrap());
        assert_eq!(0, buffer.free());
        assert_eq!(&data[..8], buffer.slice_from(0));

        buffer.consume(6);
        assert_eq!(2, buffer.len());
        assert_eq!(6, buffer.free());
        assert_eq!(&data[6..8], buffer.slice_from(0));

        assert_eq!(2, buffer.read_from(&mut cursor, 100).unwrap());
        assert_eq!(&data[6..10], buffer.slice_from(0));

        buffer.consume(4);
        assert_eq!(0, buffer.len());
        assert_eq!(8, buffer.free());
    }

    #[test]
    fn eof() {
        let mut cursor = Cursor::new(Vec::<u8>::new());
        let mut buffer = SendBuffer::new(8);
        assert_eq!(0, buffer.read_from(&mut cursor, 5).unwrap());
        assert_eq!(0, buffer.len());
    }

    #[test]
    fn compaction_keeps_data() {
        let capacity = 4 * COMPACT_THRESHOLD;
        let data = create_data(8 * COMPACT_THRESHOLD);
        let mut buffer = SendBuffer::new(capacity);
        let mut written = 0;
        let mut consumed = 0;
        // consume by chunks of a size which is not a divisor of the threshold
        while consumed < data.len() {
            if written < data.len() && buffer.free() > 0 {
                let mut source = &data[written..];
                written += buffer.read_from(&mut source, 50_000).unwrap();
            }
            let count = buffer.len().min(33_333);
            assert_eq!(
                &data[consumed..consumed + count],
                &buffer.slice_from(0)[..count]
            );
            buffer.consume(count);
            consumed += count;
            assert_eq!(written - consumed, buffer.len());
            assert!(buffer.len() <= capacity);
        }
        assert_eq!(0, buffer.len());
    }
}
