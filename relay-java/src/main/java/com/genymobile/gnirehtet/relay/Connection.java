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

public interface Connection {

    ConnectionId getId();
    void sendToNetwork(IPv4Packet packet);
    void disconnect();

    /**
     * Called periodically, to handle the timeouts.
     *
     * @param now the current time, as returned by {@link System#nanoTime()}
     */
    default void tick(long now) {
        // nothing to do by default
    }
    boolean isExpired();
}
