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

import android.content.Context;
import android.content.Intent;
import android.net.VpnService;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.os.ParcelFileDescriptor;
import android.util.Log;

import java.io.IOException;
import java.net.InetAddress;

public class GnirehtetService extends VpnService {

    public static final boolean VERBOSE = false;

    private static final String ACTION_START_VPN = "com.genymobile.gnirehtet.START_VPN";
    private static final String ACTION_CLOSE_VPN = "com.genymobile.gnirehtet.CLOSE_VPN";
    private static final String EXTRA_VPN_CONFIGURATION = "vpnConfiguration";

    private static final String TAG = GnirehtetService.class.getSimpleName();

    private static final InetAddress VPN_ADDRESS = Net.toInetAddress(new byte[] {10, 0, 0, 2});
    // only used if IPv6 is enabled
    private static final InetAddress VPN_ADDRESS_IPV6 = Net.toInetAddress("fd00::2");
    // magic value: higher (like 0x8000 or 0xffff) or lower (like 1500) values show poorer performances
    private static final int MTU = 0x4000;

    // If the VPN is revoked, the system also shuts down its interface, so the forwarding may fail before onRevoke() is handled: wait a
    // bit, in order not to report an error
    private static final int FORWARDING_FAILURE_DELAY_MS = 1000;

    private final Notifier notifier = new Notifier(this);
    private final Handler handler = new RelayTunnelConnectionStateHandler(this);

    // Whether a VPN is currently established by this service (the activity runs in the same process)
    private static volatile boolean running;

    private ParcelFileDescriptor vpnInterface = null;
    private Forwarder forwarder;
    private UnderlyingNetworkWatcher underlyingNetworkWatcher;

    public static void start(Context context, VpnConfiguration config) {
        Intent intent = new Intent(context, GnirehtetService.class);
        intent.setAction(ACTION_START_VPN);
        intent.putExtra(GnirehtetService.EXTRA_VPN_CONFIGURATION, config);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.startForegroundService(intent);
        } else {
            context.startService(intent);
        }
    }

    public static void stop(Context context) {
        if (!running) {
            // Do not start the service only to stop it: a service started by startForegroundService() must call
            // startForeground(), which is rejected on Android 14+ for the "systemExempted" type if the application is
            // not an authorized VPN (never authorized, or revoked), so it would crash.
            Log.d(TAG, "VPN not running, ignore STOP request");
            return;
        }
        // The service is running (in foreground), so a plain startService() is always allowed, and unlike
        // startForegroundService(), it does not require the service to call startForeground() again.
        context.startService(createStopIntent(context));
    }

    static Intent createStopIntent(Context context) {
        Intent intent = new Intent(context, GnirehtetService.class);
        intent.setAction(ACTION_CLOSE_VPN);
        return intent;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent.getAction();
        Log.d(TAG, "Received request " + action);
        if (ACTION_START_VPN.equals(action)) {
            if (isRunning()) {
                Log.d(TAG, "VPN already running, ignore START request");
            } else {
                VpnConfiguration config = getVpnConfiguration(intent);
                if (config == null) {
                    config = new VpnConfiguration();
                }
                startVpn(config);
            }
        } else if (ACTION_CLOSE_VPN.equals(action)) {
            close();
        }
        return START_NOT_STICKY;
    }

    @SuppressWarnings("deprecation")
    private static VpnConfiguration getVpnConfiguration(Intent intent) {
        // the type-safe method exists since API 33, but it is buggy on that version
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return intent.getParcelableExtra(EXTRA_VPN_CONFIGURATION, VpnConfiguration.class);
        }
        return intent.getParcelableExtra(EXTRA_VPN_CONFIGURATION);
    }

    private boolean isRunning() {
        return vpnInterface != null;
    }

    private void startVpn(VpnConfiguration config) {
        notifier.start();
        if (setupVpn(config)) {
            startForwarding(config.isIPv6Enabled());
        } else {
            // do not keep a foreground service running without any VPN
            notifier.stop();
            stopSelf();
        }
    }

    @Override
    public void onRevoke() {
        Log.d(TAG, "VPN revoked");
        // onRevoke() is called on a binder thread, but the VPN state must only be accessed from the main thread
        handler.post(new Runnable() {
            @Override
            public void run() {
                close();
            }
        });
        super.onRevoke();
    }

    @Override
    public void onDestroy() {
        releaseResources();
        super.onDestroy();
    }

    private boolean setupVpn(VpnConfiguration config) {
        try {
            vpnInterface = createBuilder(config).establish();
        } catch (IllegalArgumentException | IllegalStateException e) {
            // the system refuses an address, a route or a DNS server
            Log.e(TAG, "Invalid VPN configuration", e);
            return false;
        }
        if (vpnInterface == null) {
            Log.w(TAG, "VPN starting failed, please retry");
            // establish() may return null if the application is not prepared or is revoked
            return false;
        }

        running = true;
        watchUnderlyingNetwork();
        return true;
    }

    @SuppressWarnings("checkstyle:MagicNumber")
    private Builder createBuilder(VpnConfiguration config) {
        Builder builder = new Builder();
        builder.addAddress(VPN_ADDRESS, 32);
        if (config.isIPv6Enabled()) {
            builder.addAddress(VPN_ADDRESS_IPV6, 128);
        }
        builder.setSession(getString(R.string.app_name));

        CIDR[] routes = config.getRoutes();
        if (routes.length == 0) {
            // no routes defined, redirect the whole IPv4 traffic
            builder.addRoute("0.0.0.0", 0);
        } else {
            for (CIDR route : routes) {
                builder.addRoute(route.getAddress(), route.getPrefixLength());
            }
        }

        InetAddress[] dnsServers = config.getDnsServers();
        if (dnsServers.length == 0) {
            // no DNS server defined, use Google DNS
            builder.addDnsServer("8.8.8.8");
        } else {
            for (InetAddress dnsServer : dnsServers) {
                builder.addDnsServer(dnsServer);
            }
        }

        // non-blocking by default, but FileChannel is not selectable, that's stupid!
        // so switch to synchronous I/O to avoid polling
        builder.setBlocking(true);
        builder.setMtu(MTU);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            // by default, a VPN is always metered; instead, use the metered state of the underlying network
            builder.setMetered(false);
        }
        return builder;
    }

    private void watchUnderlyingNetwork() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP_MR1) {
            // so that applications know that network is available
            underlyingNetworkWatcher = new UnderlyingNetworkWatcher(this, handler);
            underlyingNetworkWatcher.start();
        } else {
            Log.w(TAG, "Cannot set underlying network, API version " + Build.VERSION.SDK_INT + " < 22");
        }
    }

    private void startForwarding(boolean ipv6) {
        final Forwarder newForwarder = new Forwarder(this, vpnInterface.getFileDescriptor(), new RelayTunnelListener(handler), ipv6);
        forwarder = newForwarder;
        newForwarder.forward(new Runnable() {
            @Override
            public void run() {
                // called from a forwarding thread, but the VPN state must only be accessed from the main thread
                handler.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        onForwardingFailed(newForwarder);
                    }
                }, FORWARDING_FAILURE_DELAY_MS);
            }
        });
    }

    /**
     * Stop the VPN if the packets are not forwarded anymore: otherwise, the device would not have any network until the VPN is
     * stopped manually.
     *
     * @param failedForwarder the forwarder which does not forward the packets anymore
     */
    private void onForwardingFailed(Forwarder failedForwarder) {
        if (forwarder != failedForwarder) {
            // it has already been stopped (and the VPN has possibly been started again since)
            return;
        }
        Log.e(TAG, "The packets are not forwarded anymore, stopping the VPN");
        close();
        notifier.notifyStoppedOnError();
    }

    private void close() {
        releaseResources();
        notifier.stop();
        stopSelf();
    }

    private void releaseResources() {
        if (underlyingNetworkWatcher != null) {
            underlyingNetworkWatcher.stop();
            underlyingNetworkWatcher = null;
        }
        if (forwarder != null) {
            forwarder.stop();
            forwarder = null;
        }
        if (vpnInterface != null) {
            try {
                vpnInterface.close();
            } catch (IOException e) {
                Log.w(TAG, "Cannot close VPN file descriptor", e);
            } finally {
                // whatever happens, the VPN must not be considered running anymore
                vpnInterface = null;
                running = false;
            }
        }
    }

    private static final class RelayTunnelConnectionStateHandler extends Handler {

        private final GnirehtetService vpnService;

        private RelayTunnelConnectionStateHandler(GnirehtetService vpnService) {
            super(Looper.getMainLooper());
            this.vpnService = vpnService;
        }

        @Override
        public void handleMessage(Message message) {
            if (!vpnService.isRunning()) {
                // if the VPN is not running anymore, ignore obsolete events
                return;
            }
            switch (message.what) {
                case RelayTunnelListener.MSG_RELAY_TUNNEL_CONNECTED:
                    Log.d(TAG, "Relay tunnel connected");
                    vpnService.notifier.setFailure(false);
                    break;
                case RelayTunnelListener.MSG_RELAY_TUNNEL_DISCONNECTED:
                    Log.d(TAG, "Relay tunnel disconnected");
                    vpnService.notifier.setFailure(true);
                    break;
                default:
            }
        }
    }
}
