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

import java.net.Inet4Address;
import java.util.Arrays;
import java.util.List;

public class SystemDnsTest {

    private static Inet4Address ip(String value) {
        Inet4Address address = SystemDns.parseIpv4(value);
        Assert.assertNotNull(address);
        return address;
    }

    @Test
    public void testParseIpv4() {
        Assert.assertEquals("192.168.1.1", ip("192.168.1.1").getHostAddress());
        Assert.assertNull(SystemDns.parseIpv4("192.168.1"));
        Assert.assertNull(SystemDns.parseIpv4("192.168.1.256"));
        Assert.assertNull(SystemDns.parseIpv4("192.168.1.1.1"));
        Assert.assertNull(SystemDns.parseIpv4("fe80::1"));
        Assert.assertNull(SystemDns.parseIpv4("example.com"));
        Assert.assertNull(SystemDns.parseIpv4(""));
    }

    @Test
    public void testParseResolvConf() {
        String content = "# This is a comment\n"
                + "domain example.org\n"
                + "nameserver 192.168.1.1\n"
                + "nameserver\t10.0.0.53  # with a comment\n"
                + "nameserver fe80::1%eth0\n"
                + "nameserver not-an-address\n"
                + "#nameserver 1.2.3.4\n"
                + "options edns0\n";
        List<Inet4Address> expected = Arrays.asList(ip("192.168.1.1"), ip("10.0.0.53"));
        Assert.assertEquals(expected, SystemDns.parseResolvConf(content));
    }

    @Test
    public void testParseAddressLines() {
        String content = "192.168.1.1\r\n  8.8.4.4  \r\n\r\nfe80::1\r\ngarbage\r\n";
        List<Inet4Address> expected = Arrays.asList(ip("192.168.1.1"), ip("8.8.4.4"));
        Assert.assertEquals(expected, SystemDns.parseAddressLines(content));
    }

    @Test
    public void testParseIpconfig() {
        // Spanish and English outputs, with IPv6 servers and several servers per interface
        String content = "Adaptador de Ethernet Ethernet:\r\n"
                + "   Sufijo DNS espec\u00edfico para la conexi\u00f3n. . : home\r\n"
                + "   Direcci\u00f3n IPv4. . . . . . . . . . . . . . : 192.168.0.23(Preferido)\r\n"
                + "   Puerta de enlace predeterminada . . . . . : 192.168.0.1\r\n"
                + "   Servidores DNS. . . . . . . . . . . . . . : fe80::1%12\r\n"
                + "                                       192.168.0.1\r\n"
                + "                                       fec0:0:0:ffff::1%1\r\n"
                + "                                       192.168.0.2\r\n"
                + "   NetBIOS sobre TCP/IP. . . . . . . . . . . : habilitado\r\n"
                + "Wireless LAN adapter Wi-Fi:\r\n"
                + "   Connection-specific DNS Suffix  . : lan\r\n"
                + "   IPv4 Address. . . . . . . . . . . : 10.1.2.3(Preferred)\r\n"
                + "   DNS Servers . . . . . . . . . . . : 10.1.2.1\r\n"
                + "   Primary WINS Server . . . . . . . : 10.9.9.9\r\n";
        List<Inet4Address> expected = Arrays.asList(ip("192.168.0.1"), ip("192.168.0.2"), ip("10.1.2.1"));
        Assert.assertEquals(expected, SystemDns.parseIpconfig(content));
        Assert.assertTrue(SystemDns.parseIpconfig("").isEmpty());
    }

    @Test
    public void testLoopbackIsNotUsable() {
        Assert.assertFalse(SystemDns.isUsable(ip("127.0.0.53")));
        Assert.assertFalse(SystemDns.isUsable(ip("0.0.0.0")));
        Assert.assertFalse(SystemDns.isUsable(ip("255.255.255.255")));
        Assert.assertTrue(SystemDns.isUsable(ip("192.168.1.1")));
        Assert.assertTrue(SystemDns.isUsable(ip("8.8.8.8")));
    }

    @Test
    public void testJoin() {
        Assert.assertEquals("192.168.1.1,8.8.8.8", SystemDns.join(Arrays.asList(ip("192.168.1.1"), ip("8.8.8.8"))));
    }
}
