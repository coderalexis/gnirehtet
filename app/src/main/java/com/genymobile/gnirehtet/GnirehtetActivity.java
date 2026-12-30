package com.genymobile.gnirehtet;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.VpnService;
import android.os.Build;
import android.os.Bundle;
import android.os.NetworkOnMainThreadException;
import android.util.Log;

import java.util.Arrays;

/**
 * This (invisible) activity receives the {@link #ACTION_GNIREHTET_START START} and
 * {@link #ACTION_GNIREHTET_STOP} actions from the command line.
 * <p>
 * Recent versions of Android refuse to directly start a {@link android.app.Service Service} or a
 * {@link android.content.BroadcastReceiver BroadcastReceiver}, so actions are always managed by
 * this activity.
 */
public class GnirehtetActivity extends Activity {

    private static final String TAG = GnirehtetActivity.class.getSimpleName();

    public static final String ACTION_GNIREHTET_START = "com.genymobile.gnirehtet.START";
    public static final String ACTION_GNIREHTET_STOP = "com.genymobile.gnirehtet.STOP";

    public static final String EXTRA_DNS_SERVERS = "dnsServers";
    public static final String EXTRA_ROUTES = "routes";

    private static final int VPN_REQUEST_CODE = 0;
    private static final int NOTIFICATIONS_REQUEST_CODE = 1;

    private VpnConfiguration requestedConfig;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        handleIntent(getIntent());
    }

    private void handleIntent(Intent intent) {
        String action = intent.getAction();
        Log.d(TAG, "Received request " + action);
        boolean finish = true;
        if (ACTION_GNIREHTET_START.equals(action)) {
            VpnConfiguration config = createConfig(intent);
            if (config == null) {
                Log.e(TAG, "Ignoring the START request");
            } else if (mustRequestNotificationsPermission()) {
                // the result is handled in onRequestPermissionsResult(), which starts gnirehtet in all cases
                requestNotificationsPermission(config);
                finish = false;
            } else {
                finish = startGnirehtet(config);
            }
        } else if (ACTION_GNIREHTET_STOP.equals(action)) {
            stopGnirehtet();
        }

        if (finish) {
            finish();
        }
    }

    /**
     * Create the configuration from the parameters of the intent.
     *
     * @param intent the intent
     * @return the configuration, or {@code null} if a parameter is invalid
     */
    private static VpnConfiguration createConfig(Intent intent) {
        String[] dnsServers = intent.getStringArrayExtra(EXTRA_DNS_SERVERS);
        if (dnsServers == null) {
            dnsServers = new String[0];
        }
        String[] routes = intent.getStringArrayExtra(EXTRA_ROUTES);
        if (routes == null) {
            routes = new String[0];
        }
        try {
            return new VpnConfiguration(Net.toInetAddresses(dnsServers), Net.toCIDRs(routes));
        } catch (IllegalArgumentException | NetworkOnMainThreadException e) {
            // the system tries to resolve what is not a numeric address, which is forbidden here
            Log.e(TAG, "Invalid configuration: DNS servers " + Arrays.toString(dnsServers) + ", routes " + Arrays.toString(routes), e);
            return null;
        }
    }

    private boolean mustRequestNotificationsPermission() {
        // POST_NOTIFICATIONS is a runtime permission since Android 13
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED;
    }

    private void requestNotificationsPermission(VpnConfiguration config) {
        Log.d(TAG, "Requesting the permission to post notifications...");
        this.requestedConfig = config;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            // if the user has already denied the permission, the system reports the denial immediately without any dialog
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, NOTIFICATIONS_REQUEST_CODE);
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode != NOTIFICATIONS_REQUEST_CODE) {
            return;
        }
        boolean granted = grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED;
        if (!granted) {
            // The notification is not mandatory: the foreground service works without it (it is just not visible in
            // the notification drawer), so the VPN must start anyway.
            Log.w(TAG, "Notifications are not authorized, the VPN notification will not be visible");
        }
        VpnConfiguration config = takeRequestedConfig();
        if (config == null || startGnirehtet(config)) {
            finish();
        }
    }

    private VpnConfiguration takeRequestedConfig() {
        VpnConfiguration config = requestedConfig;
        requestedConfig = null;
        if (config == null) {
            // The activity has been recreated in the meantime. In that case, the authorization may also have been
            // requested twice, so there are two results.
            config = createConfig(getIntent());
        }
        return config;
    }

    private boolean startGnirehtet(VpnConfiguration config) {
        Intent vpnIntent = VpnService.prepare(this);
        if (vpnIntent == null) {
            Log.d(TAG, "VPN was already authorized");
            // we got the permission, start the service now
            GnirehtetService.start(this, config);
            return true;
        }

        Log.w(TAG, "VPN requires the authorization from the user, requesting...");
        requestAuthorization(vpnIntent, config);
        return false; // do not finish now
    }

    private void stopGnirehtet() {
        GnirehtetService.stop(this);
    }

    private void requestAuthorization(Intent vpnIntent, VpnConfiguration config) {
        this.requestedConfig = config;
        startActivityForResult(vpnIntent, VPN_REQUEST_CODE);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        VpnConfiguration config = takeRequestedConfig();
        if (requestCode == VPN_REQUEST_CODE && resultCode == RESULT_OK && config != null) {
            GnirehtetService.start(this, config);
        }
        finish();
    }
}
