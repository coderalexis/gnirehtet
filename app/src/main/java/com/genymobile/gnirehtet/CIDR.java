/*
 * Copyright (C) 2018 Genymobile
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

import android.os.Parcel;
import android.os.Parcelable;
import android.util.Log;

import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.UnknownHostException;

public class CIDR implements Parcelable {

    private static final String TAG = CIDR.class.getSimpleName();

    private InetAddress address;
    private int prefixLength;

    public CIDR(InetAddress address, int prefixLength) {
        this.address = address;
        this.prefixLength = prefixLength;
    }

    private CIDR(Parcel source) {
        try {
            address = InetAddress.getByAddress(source.createByteArray());
        } catch (UnknownHostException e) {
            throw new AssertionError("Invalid address", e);
        }
        prefixLength = source.readInt();
    }


    @SuppressWarnings("checkstyle:MagicNumber")
    public static CIDR parse(String cidr) throws InvalidCIDRException {
        int slashIndex = cidr.indexOf('/');
        InetAddress address;
        int prefix;
        try {
            if (slashIndex != -1) {
                address = Net.toInetAddress(cidr.substring(0, slashIndex));
                prefix = Integer.parseInt(cidr.substring(slashIndex + 1));
            } else {
                address = Net.toInetAddress(cidr);
                // a single address
                prefix = address instanceof Inet6Address ? 128 : 32;
            }
            checkRoute(address, prefix);
            return new CIDR(address, prefix);
        } catch (IllegalArgumentException e) {
            Log.e(TAG, e.getMessage(), e);
            throw new InvalidCIDRException(cidr, e);
        } catch (Throwable e) {
            Log.e(TAG, e.getMessage(), e);
            throw e;
        }
    }

    /**
     * Refuse the same routes as {@link android.net.VpnService.Builder#addRoute(InetAddress, int)}.
     * <p>
     * An IPv4-mapped IPv6 address is parsed as an IPv4 address, so its prefix length may not exceed 32.
     *
     * @param address      the address of the network
     * @param prefixLength the prefix length
     * @throws IllegalArgumentException if the route is invalid
     */
    @SuppressWarnings("checkstyle:MagicNumber")
    private static void checkRoute(InetAddress address, int prefixLength) {
        byte[] raw = address.getAddress();
        if (prefixLength < 0 || prefixLength > 8 * raw.length) {
            throw new IllegalArgumentException("Invalid prefix length: " + prefixLength);
        }
        if (address.isLoopbackAddress()) {
            throw new IllegalArgumentException("Loopback address: " + address.getHostAddress());
        }
        for (int i = prefixLength; i < 8 * raw.length; ++i) {
            if ((raw[i / 8] & 0x80 >> i % 8) != 0) {
                throw new IllegalArgumentException("Not the address of a network: " + address.getHostAddress() + "/" + prefixLength);
            }
        }
    }

    public InetAddress getAddress() {
        return address;
    }

    public int getPrefixLength() {
        return prefixLength;
    }

    public boolean isIPv6() {
        return address instanceof Inet6Address;
    }

    @Override
    public String toString() {
        return address.getHostAddress() + "/" + prefixLength;
    }

    @Override
    public int describeContents() {
        return 0;
    }

    @Override
    public void writeToParcel(Parcel dest, int flags) {
        dest.writeByteArray(address.getAddress());
        dest.writeInt(prefixLength);
    }

    public static final Creator<CIDR> CREATOR = new Creator<CIDR>() {
        @Override
        public CIDR createFromParcel(Parcel source) {
            return new CIDR(source);
        }

        @Override
        public CIDR[] newArray(int size) {
            return new CIDR[size];
        }
    };
}
