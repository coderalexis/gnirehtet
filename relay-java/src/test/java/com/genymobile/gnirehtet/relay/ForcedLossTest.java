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

import org.junit.Assert;
import org.junit.Test;

@SuppressWarnings("checkstyle:MagicNumber")
public class ForcedLossTest {

    /**
     * Simulate the transmission of packets (one unit of sequence number each) to a client which keeps the packets received out of order, by
     * a sender which sends again everything not acknowledged after a loss.
     *
     * @return the number of times the window has been sent, or {@code -1} if the packets are never all received
     */
    private static int simulate(int interval, int window, int count) {
        ForcedLoss forcedLoss = new ForcedLoss(interval);
        boolean[] received = new boolean[count];
        int acknowledged = 0;
        int sendMax = 0;
        for (int round = 1; round <= 4 * count; ++round) {
            for (int i = acknowledged; i < Math.min(acknowledged + window, count); ++i) {
                boolean firstRetransmission = i == acknowledged && i < sendMax;
                if (!forcedLoss.mustLose(i, firstRetransmission)) {
                    received[i] = true;
                }
                sendMax = Math.max(sendMax, i + 1);
            }
            while (acknowledged < count && received[acknowledged]) {
                ++acknowledged;
            }
            if (acknowledged == count) {
                return round;
            }
        }
        return -1;
    }

    @Test
    public void testNoPacketIsLostIfDisabled() {
        ForcedLoss forcedLoss = new ForcedLoss(0);
        for (int i = 0; i < 1000; ++i) {
            Assert.assertFalse(forcedLoss.mustLose(i, false));
        }
    }

    @Test
    public void testOnePacketOutOfInterval() {
        ForcedLoss forcedLoss = new ForcedLoss(7);
        for (int i = 1; i <= 100; ++i) {
            Assert.assertEquals(i % 7 == 0, forcedLoss.mustLose(i, false));
        }
    }

    @Test
    public void testRetransmissionIsLostAtMostOnce() {
        ForcedLoss forcedLoss = new ForcedLoss(1);
        Assert.assertTrue(forcedLoss.mustLose(42, false));
        // the retransmission may be lost too, but only once
        Assert.assertTrue(forcedLoss.mustLose(42, true));
        Assert.assertFalse(forcedLoss.mustLose(42, true));
        Assert.assertFalse(forcedLoss.mustLose(42, true));
        // this does not concern the other packets
        Assert.assertTrue(forcedLoss.mustLose(43, false));
        Assert.assertTrue(forcedLoss.mustLose(43, true));
        Assert.assertFalse(forcedLoss.mustLose(43, true));
    }

    @Test
    public void testNoPacketIsStarved() {
        // this window blocked a connection forever: its size is a multiple of the interval
        Assert.assertNotEquals(-1, simulate(7, 21, 1000));
        for (int interval = 1; interval <= 32; ++interval) {
            for (int window = 1; window <= 70; ++window) {
                Assert.assertNotEquals("interval=" + interval + ", window=" + window, -1, simulate(interval, window, 200));
            }
        }
    }
}
