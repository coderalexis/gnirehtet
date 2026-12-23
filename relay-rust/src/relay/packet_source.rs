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

use super::client::ClientChannel;
use super::selector::Selector;

/// Source that may produce packets.
///
/// When a `TcpConnection` cannot send a packet to the `Client` because its buffer is full, it
/// registers itself as a pending packet source. Once some space becomes available, the `Client`
/// asks every pending source to send its packets.
///
/// It is implemented by `TcpConnection`.
pub trait PacketSource {
    /// Send as many pending packets as possible to the client.
    ///
    /// If the client buffer becomes full again, the source must register itself again.
    fn send_pending(&mut self, selector: &mut Selector, client_channel: &mut ClientChannel);
}
