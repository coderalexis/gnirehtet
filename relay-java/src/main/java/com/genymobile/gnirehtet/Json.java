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

import java.util.Iterator;
import java.util.List;
import java.util.Map;

/**
 * Write values as JSON.
 * <p>
 * This is the subset which is necessary here: {@code null}, {@link Boolean}, {@link Integer}, {@link String}, {@link List} and
 * {@link Map} (whose keys are strings).
 */
final class Json {

    private static final String INDENT = "  ";

    private Json() {
        // not instantiable
    }

    static String write(Object value) {
        StringBuilder builder = new StringBuilder();
        write(builder, value, 0);
        return builder.toString();
    }

    private static void write(StringBuilder builder, Object value, int depth) {
        if (value instanceof String) {
            writeString(builder, (String) value);
        } else if (value instanceof List) {
            List<?> list = (List<?>) value;
            builder.append('[');
            Iterator<?> iterator = list.iterator();
            while (iterator.hasNext()) {
                newLine(builder, depth + 1);
                write(builder, iterator.next(), depth + 1);
                if (iterator.hasNext()) {
                    builder.append(',');
                }
            }
            if (!list.isEmpty()) {
                newLine(builder, depth);
            }
            builder.append(']');
        } else if (value instanceof Map) {
            Map<?, ?> map = (Map<?, ?>) value;
            builder.append('{');
            Iterator<? extends Map.Entry<?, ?>> iterator = map.entrySet().iterator();
            while (iterator.hasNext()) {
                Map.Entry<?, ?> entry = iterator.next();
                newLine(builder, depth + 1);
                writeString(builder, (String) entry.getKey());
                builder.append(": ");
                write(builder, entry.getValue(), depth + 1);
                if (iterator.hasNext()) {
                    builder.append(',');
                }
            }
            if (!map.isEmpty()) {
                newLine(builder, depth);
            }
            builder.append('}');
        } else {
            // null, boolean or integer
            builder.append(value);
        }
    }

    private static void newLine(StringBuilder builder, int depth) {
        // the same on every platform
        builder.append('\n').append(INDENT.repeat(depth));
    }

    // The output only contains ASCII characters, so that it does not depend on the encoding of the terminal.
    private static void writeString(StringBuilder builder, String value) {
        builder.append('"');
        for (char c : value.toCharArray()) {
            if (c == '"' || c == '\\') {
                builder.append('\\').append(c);
            } else if (c == '\n') {
                builder.append("\\n");
            } else if (c >= ' ' && c <= '~') {
                builder.append(c);
            } else {
                builder.append(String.format("\\u%04x", (int) c));
            }
        }
        builder.append('"');
    }
}
