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

use super::ip_packet::{MAX_IPV4_PACKET_LENGTH, MAX_IPV6_PACKET_LENGTH};
use super::ipv4_header::{Ipv4Header, Ipv4HeaderData};
use super::ipv6_header::{Ipv6Header, Ipv6HeaderData};

/// IP header of any version.
pub enum IpHeader<'a> {
    V4(Ipv4Header<'a>),
    V6(Ipv6Header<'a>),
}

#[derive(Clone)]
pub enum IpHeaderData {
    V4(Ipv4HeaderData),
    V6(Ipv6HeaderData),
}

impl IpHeader<'_> {
    pub fn raw(&self) -> &[u8] {
        match *self {
            IpHeader::V4(ref header) => header.raw(),
            IpHeader::V6(ref header) => header.raw(),
        }
    }

    pub fn data_clone(&self) -> IpHeaderData {
        match *self {
            IpHeader::V4(ref header) => IpHeaderData::V4(header.data().clone()),
            IpHeader::V6(ref header) => IpHeaderData::V6(header.data().clone()),
        }
    }
}

impl IpHeaderData {
    /// Maximum length of a packet, including this header.
    pub fn max_packet_length(&self) -> usize {
        match *self {
            IpHeaderData::V4(_) => MAX_IPV4_PACKET_LENGTH,
            IpHeaderData::V6(_) => MAX_IPV6_PACKET_LENGTH,
        }
    }

    /// Swap the addresses, both in this instance and in the raw header.
    pub fn swap_source_and_destination(&mut self, raw: &mut [u8]) {
        match *self {
            IpHeaderData::V4(ref mut data) => data.bind_mut(raw).swap_source_and_destination(),
            IpHeaderData::V6(ref mut data) => data.bind_mut(raw).swap_source_and_destination(),
        }
    }

    /// Set the number of bytes following the IP header, both in this instance and in the raw header.
    pub fn set_transport_length(&mut self, raw: &mut [u8], transport_length: usize) {
        match *self {
            IpHeaderData::V4(ref mut data) => {
                let total_length = usize::from(data.header_length()) + transport_length;
                debug_assert!(total_length <= MAX_IPV4_PACKET_LENGTH);
                data.bind_mut(raw).set_total_length(total_length as u16);
            }
            IpHeaderData::V6(ref mut data) => {
                debug_assert!(transport_length <= usize::from(u16::MAX));
                data.bind_mut(raw)
                    .set_payload_length(transport_length as u16);
            }
        }
    }
}
