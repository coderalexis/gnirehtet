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

import org.junit.Assert;
import org.junit.Test;

public class TestUnderlyingNetworkSelector {

    private static final String WIFI = "wifi";
    private static final String MOBILE = "mobile";
    private static final String VPN = "vpn";

    private final UnderlyingNetworkSelector<String> selector = new UnderlyingNetworkSelector<>();

    private String update() {
        selector.setDeclared(selector.select());
        return selector.getDeclared();
    }

    @Test
    public void testNothingDeclaredBeforeTheVpnIsPublished() {
        Assert.assertNull(update());
    }

    @Test
    public void testDeclareVpnWithoutPhysicalNetwork() {
        selector.addVpnNetwork(VPN);
        Assert.assertEquals(VPN, update());
    }

    @Test
    public void testFollowPhysicalNetwork() {
        selector.addPhysicalNetwork(WIFI);
        selector.addVpnNetwork(VPN);
        Assert.assertNull(update());
    }

    @Test
    public void testPhysicalNetworkComesAndGoes() {
        selector.addVpnNetwork(VPN);
        Assert.assertEquals(VPN, update());
        selector.addPhysicalNetwork(WIFI);
        Assert.assertNull(update());
        selector.removePhysicalNetwork(WIFI);
        Assert.assertEquals(VPN, update());
    }

    @Test
    public void testSeveralPhysicalNetworks() {
        selector.addVpnNetwork(VPN);
        selector.addPhysicalNetwork(WIFI);
        selector.addPhysicalNetwork(MOBILE);
        selector.removePhysicalNetwork(WIFI);
        Assert.assertNull(update());
        selector.removePhysicalNetwork(MOBILE);
        Assert.assertEquals(VPN, update());
    }

    @Test
    public void testVpnReplaced() {
        selector.addVpnNetwork(VPN);
        Assert.assertEquals(VPN, update());
        // the previous VPN may be lost after the new one is available
        selector.addVpnNetwork("vpn2");
        Assert.assertEquals("vpn2", update());
        selector.removeVpnNetwork(VPN);
        Assert.assertEquals("vpn2", update());
    }

    @Test
    public void testVpnLostKeepsTheDeclaration() {
        selector.addVpnNetwork(VPN);
        Assert.assertEquals(VPN, update());
        selector.removeVpnNetwork(VPN);
        Assert.assertEquals(VPN, update());
    }
}
