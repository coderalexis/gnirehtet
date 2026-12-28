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

package com.genymobile.gnirehtet;

import java.util.LinkedHashSet;
import java.util.Set;

/**
 * Select the network to declare as the underlying network of the VPN.
 * <p>
 * For the applications behind a VPN, the legacy API (<code>getActiveNetworkInfo()</code>) returns the state of the
 * first underlying network declared by the VPN, or of the default network of the device if nothing is declared:
 * <ul>
 * <li>with a physical network, nothing must be declared, so that Android follows it (including its metered state);</li>
 * <li>without any physical network, there is no default network, so many applications consider that they are offline.
 * The relay is accessed via adb, which is not an Android network, so the VPN is declared as its own underlying
 * network.</li>
 * </ul>
 * <p>
 * This class is not thread-safe.
 *
 * @param <T> the type of the networks (it does not depend on the Android framework, so that it can be tested)
 */
final class UnderlyingNetworkSelector<T> {

    // several networks may be available at the same time (Wi-Fi and mobile data, or the previous VPN on restart)
    private final Set<T> physicalNetworks = new LinkedHashSet<>();
    private final Set<T> vpnNetworks = new LinkedHashSet<>();

    // the network currently declared, null if the VPN follows the default network (this is the initial state)
    private T declared;

    void addPhysicalNetwork(T network) {
        physicalNetworks.add(network);
    }

    void removePhysicalNetwork(T network) {
        physicalNetworks.remove(network);
    }

    void addVpnNetwork(T network) {
        vpnNetworks.add(network);
    }

    void removeVpnNetwork(T network) {
        vpnNetworks.remove(network);
    }

    T getDeclared() {
        return declared;
    }

    void setDeclared(T network) {
        declared = network;
    }

    /**
     * Return the network to declare.
     *
     * @return the network to declare, or <code>null</code> to follow the default network
     */
    T select() {
        if (!physicalNetworks.isEmpty()) {
            return null;
        }
        // the last one is the most recent; if the VPN is not published yet, do not change anything
        T selected = declared;
        for (T vpnNetwork : vpnNetworks) {
            selected = vpnNetwork;
        }
        return selected;
    }
}
