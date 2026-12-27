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

import java.time.LocalDateTime;
import java.time.ZoneId;

@SuppressWarnings("checkstyle:MagicNumber")
public class LogTest {

    private static long toTimestamp(LocalDateTime dateTime) {
        // the dates are logged in the local time zone
        return dateTime.atZone(ZoneId.systemDefault()).toInstant().toEpochMilli();
    }

    @Test
    public void testDateFormat() {
        LocalDateTime dateTime = LocalDateTime.of(2026, 7, 8, 9, 10, 11, 12_000_000);
        Assert.assertEquals("2026-07-08 09:10:11.012", Log.formatDate(toTimestamp(dateTime)));
    }

    @Test
    public void testYearOfTheLastAndFirstDays() {
        // these days belong to a week of another year (in most locales)
        Assert.assertEquals("2025-12-31 12:00:00.000", Log.formatDate(toTimestamp(LocalDateTime.of(2025, 12, 31, 12, 0))));
        Assert.assertEquals("2026-12-27 12:00:00.000", Log.formatDate(toTimestamp(LocalDateTime.of(2026, 12, 27, 12, 0))));
        Assert.assertEquals("2027-01-01 12:00:00.000", Log.formatDate(toTimestamp(LocalDateTime.of(2027, 1, 1, 12, 0))));
    }
}
