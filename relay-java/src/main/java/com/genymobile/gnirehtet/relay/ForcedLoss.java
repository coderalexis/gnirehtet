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

/**
 * Decide which data packets are deliberately not sent to the client, to test the retransmission.
 * <p>
 * One packet out of {@code interval} is lost, whether it is retransmitted or not, so that both a retransmission triggered by duplicate ACKs
 * and one triggered by a timeout (when the retransmitted packet is lost too) are tested.
 * <p>
 * However, all the packets following a lost one are sent again (go-back-N), so if their number is a multiple of the interval, the very same
 * packet would be lost on every retransmission, and the connection would be blocked forever. Therefore, the first packet which is not
 * acknowledged may be lost at most once when it is retransmitted: every second retransmission is guaranteed to make progress.
 */
public class ForcedLoss {

    private final int interval;
    // number of packets, including the lost ones
    private int packets;
    // sequence number of the last retransmitted packet which has been lost while it was the first one not acknowledged
    private Integer lostRetransmission;

    /**
     * Create an instance.
     *
     * @param interval the number of packets after which one is lost (0 to never lose any packet)
     */
    public ForcedLoss(int interval) {
        this.interval = interval;
    }

    /**
     * Indicate whether the next packet must be lost. It must be called exactly once per packet.
     *
     * @param sequenceNumber      the sequence number of the packet
     * @param firstRetransmission {@code true} if the packet is a retransmission of the first packet not acknowledged
     * @return {@code true} if the packet must not be sent
     */
    public boolean mustLose(int sequenceNumber, boolean firstRetransmission) {
        if (interval == 0) {
            return false;
        }
        ++packets;
        if (packets % interval != 0) {
            return false;
        }
        if (firstRetransmission) {
            if (lostRetransmission != null && lostRetransmission == sequenceNumber) {
                return false;
            }
            lostRetransmission = sequenceNumber;
        }
        return true;
    }
}
