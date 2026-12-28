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

//! Internet checksum (RFC 1071).

use std::net::IpAddr;

/// Sum the 16-bit big-endian words (if the length is odd, the last byte is considered high-order).
///
/// The result is only significant modulo 0xFFFF. It is lower than 0x10000, so several ones may be
/// added.
pub fn sum(data: &[u8]) -> u32 {
    // The sum does not depend on the byte order, except that the bytes of the result are swapped
    // (RFC 1071, section 2), so the words do not have to be converted. The sum cannot overflow: a
    // packet contains at most 32788 words.
    debug_assert!(data.len() <= 0x1_0000 * 2);
    let (words, last) = data.as_chunks::<2>();
    let mut sum: u32 = words
        .iter()
        .map(|&word| u32::from(u16::from_ne_bytes(word)))
        .sum();
    if let [last] = *last {
        // it cannot overflow either, the sum is at most 0xFFFF * 0x10000
        sum += u32::from(u16::from_ne_bytes([last, 0]));
    }
    u32::from(u16::from_be(fold(sum)))
}

/// Reduce a sum to 16 bits.
pub fn fold(mut sum: u32) -> u16 {
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum as u16
}

/// Sum the words of the pseudo-header of a transport packet (RFC 9293, section 3.1, and RFC 8200,
/// section 8.1).
pub fn pseudo_header_sum(
    source: IpAddr,
    destination: IpAddr,
    protocol: u8,
    transport_length: usize,
) -> u32 {
    let address_sum = |address| match address {
        IpAddr::V4(address) => sum(&address.octets()),
        IpAddr::V6(address) => sum(&address.octets()),
    };
    // the length does not exceed 16 bits
    address_sum(source) + address_sum(destination) + u32::from(protocol) + transport_length as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sum_of_bytes() {
        assert_eq!(0, sum(&[]));
        assert_eq!(0x1200, sum(&[0x12]));
        assert_eq!(0x1234, sum(&[0x12, 0x34]));
        assert_eq!(0x1234 + 0x5600, sum(&[0x12, 0x34, 0x56]));
        // example of the RFC 1071
        let data = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(0xddf2, sum(&data));
    }

    #[test]
    fn maximum_sum() {
        assert_eq!(0xffff, sum(&[0xff; 65575 - 1]));
        assert_eq!(0xff00, sum(&[0xff; 65575]));
    }

    #[test]
    fn same_result_as_the_simple_algorithm() {
        let data: Vec<u8> = (0..1000u32).map(|i| ((i * i * 31) >> 3) as u8).collect();
        for length in 0..data.len() {
            let mut expected = 0;
            for word in data[..length].chunks(2) {
                expected += u32::from(word[0]) << 8 | word.get(1).map_or(0, |&b| u32::from(b));
            }
            assert_eq!(u32::from(fold(expected)), sum(&data[..length]));
        }
    }
}
