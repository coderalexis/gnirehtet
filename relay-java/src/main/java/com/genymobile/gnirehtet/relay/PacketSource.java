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

/**
 * Source that may produce packets.
 * <p>
 * When a {@link TCPConnection} cannot send a packet to the {@link Client} because its buffer is full, it registers itself as a pending packet
 * source. Once some space becomes available, the {@link Client} asks every pending source to send its packets.
 * <p>
 * It is implemented by {@link TCPConnection}.
 */
public interface PacketSource {

    /**
     * Send as many pending packets as possible to the client.
     * <p>
     * If the client buffer becomes full again, the source must register itself again.
     */
    void sendPending();
}
