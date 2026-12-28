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

import android.annotation.SuppressLint;
import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.VpnService;
import android.os.Handler;
import android.util.Log;

/**
 * Keep the underlying network of the VPN up-to-date while the networks of the device change.
 * <p>
 * The VPN network is published asynchronously by Android, some time after <code>establish()</code> returned, so it must
 * be watched: searching it immediately does not work.
 * <p>
 * All the methods must be called from the thread of the handler.
 */
final class UnderlyingNetworkWatcher {

    private static final String TAG = UnderlyingNetworkWatcher.class.getSimpleName();

    private final VpnService vpnService;
    private final ConnectivityManager connectivityManager;
    private final Handler handler;

    private final UnderlyingNetworkSelector<Network> selector = new UnderlyingNetworkSelector<>();
    private final ConnectivityManager.NetworkCallback physicalNetworkCallback = new Callback(false);
    private final ConnectivityManager.NetworkCallback vpnNetworkCallback = new Callback(true);
    private boolean started;

    UnderlyingNetworkWatcher(VpnService vpnService, Handler handler) {
        this.vpnService = vpnService;
        this.handler = handler;
        connectivityManager = (ConnectivityManager) vpnService.getSystemService(Context.CONNECTIVITY_SERVICE);
    }

    /**
     * Start watching. The networks already available are also notified, so it may be called once the VPN is established.
     */
    void start() {
        started = true;
        // by default, a request excludes the VPNs
        NetworkRequest physicalNetworkRequest = new NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .build();
        NetworkRequest vpnNetworkRequest = new NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_VPN)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                .build();
        try {
            // the physical networks first, not to declare the VPN needlessly
            connectivityManager.registerNetworkCallback(physicalNetworkRequest, physicalNetworkCallback);
            connectivityManager.registerNetworkCallback(vpnNetworkRequest, vpnNetworkCallback);
        } catch (RuntimeException e) {
            // for example if there are too many callbacks; the VPN works, but some applications may appear offline
            Log.e(TAG, "Cannot watch the networks", e);
            stop();
        }
    }

    void stop() {
        started = false;
        unregister(physicalNetworkCallback);
        unregister(vpnNetworkCallback);
    }

    private void unregister(ConnectivityManager.NetworkCallback callback) {
        try {
            connectivityManager.unregisterNetworkCallback(callback);
        } catch (IllegalArgumentException e) {
            Log.d(TAG, "Network callback not registered");
        }
    }

    private void onNetworkChanged(Network network, boolean vpn, boolean available) {
        if (!started) {
            // ignore obsolete events
            return;
        }
        if (vpn) {
            if (available) {
                selector.addVpnNetwork(network);
            } else {
                selector.removeVpnNetwork(network);
            }
        } else if (available) {
            selector.addPhysicalNetwork(network);
        } else {
            selector.removePhysicalNetwork(network);
        }
        update();
    }

    @SuppressLint("NewApi") // the service uses this class only if setUnderlyingNetworks() exists (API 22)
    private void update() {
        Network selected = selector.select();
        Network declared = selector.getDeclared();
        if (selected == null ? declared == null : selected.equals(declared)) {
            return;
        }
        String description = selected == null ? "the default network" : "the VPN itself (" + selected + ")";
        if (vpnService.setUnderlyingNetworks(selected == null ? null : new Network[] {selected})) {
            selector.setDeclared(selected);
            Log.i(TAG, "Underlying network: " + description);
        } else {
            Log.w(TAG, "Android refused the underlying network: " + description);
        }
    }

    private final class Callback extends ConnectivityManager.NetworkCallback {

        private final boolean vpn;

        private Callback(boolean vpn) {
            this.vpn = vpn;
        }

        @Override
        public void onAvailable(Network network) {
            post(network, true);
        }

        @Override
        public void onLost(Network network) {
            post(network, false);
        }

        private void post(final Network network, final boolean available) {
            // the callbacks are called from another thread
            handler.post(new Runnable() {
                @Override
                public void run() {
                    onNetworkChanged(network, vpn, available);
                }
            });
        }
    }
}
