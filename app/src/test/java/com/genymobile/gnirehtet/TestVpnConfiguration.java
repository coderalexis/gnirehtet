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

import org.junit.Assert;
import org.junit.Test;

import java.net.InetAddress;

@SuppressWarnings("checkstyle:MagicNumber")
public class TestVpnConfiguration {

    private static void assertCIDR(String address, int prefixLength, boolean ipv6, String cidr) throws Exception {
        CIDR result = CIDR.parse(cidr);
        Assert.assertEquals(InetAddress.getByName(address), result.getAddress());
        Assert.assertEquals(prefixLength, result.getPrefixLength());
        Assert.assertEquals(ipv6, result.isIPv6());
    }

    private static VpnConfiguration createConfig(String... routes) {
        return new VpnConfiguration(new InetAddress[0], Net.toCIDRs(routes));
    }

    @Test
    public void testParseCIDR() throws Exception {
        assertCIDR("0.0.0.0", 0, false, "0.0.0.0/0");
        assertCIDR("192.168.1.0", 24, false, "192.168.1.0/24");
        assertCIDR("::", 0, true, "::/0");
        assertCIDR("fd00::", 64, true, "fd00::/64");
        assertCIDR("2001:db8::2", 127, true, "2001:db8::2/127");
    }

    @Test
    public void testParseCIDRWithoutPrefix() throws Exception {
        assertCIDR("192.168.1.42", 32, false, "192.168.1.42");
        assertCIDR("fd00::1", 128, true, "fd00::1");
    }

    // VpnService.Builder.addRoute() throws for each one of them
    @Test
    public void testParseInvalidCIDR() {
        String[] invalid = {
            // prefix length
            "fd00::/abc", "fd00::/", "fd00::/-1", "fd00::/129", "10.0.0.0/33",
            // not the address of the network
            "10.0.0.1/8", "1.2.3.5/31", "1.2.3.4/0", "fd00::1/64", "2001:db8::1/127", "2001:db8:8000::/32",
            // converted to an IPv4 address
            "::ffff:10.0.0.1/128", "::ffff:0:0/96",
            // loopback (an empty address designates it)
            "127.0.0.0/8", "127.0.0.1", "::1", "", "/0",
        };
        for (String cidr : invalid) {
            try {
                CIDR.parse(cidr);
            } catch (InvalidCIDRException e) {
                Assert.assertEquals(cidr, e.getCIDR());
                continue;
            }
            Assert.fail("This route is invalid: \"" + cidr + "\"");
        }
    }

    @Test
    public void testIPv4MappedAddressIsAnIPv4Address() throws Exception {
        assertCIDR("10.0.0.1", 32, false, "::ffff:10.0.0.1");
    }

    @Test
    public void testIPv6RequiresAnIPv6Route() {
        Assert.assertFalse(new VpnConfiguration().isIPv6Enabled());
        Assert.assertFalse(createConfig("0.0.0.0/0").isIPv6Enabled());
        Assert.assertFalse(createConfig("10.0.0.0/8", "192.168.1.42").isIPv6Enabled());
        Assert.assertTrue(createConfig("::/0").isIPv6Enabled());
        Assert.assertTrue(createConfig("0.0.0.0/0", "fd00::/64").isIPv6Enabled());
        Assert.assertTrue(createConfig("fd00::1", "0.0.0.0/0").isIPv6Enabled());
    }
}
