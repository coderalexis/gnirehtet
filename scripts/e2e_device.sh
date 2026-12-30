#!/system/bin/sh
# Commands executed on the device by scripts/e2e-test and scripts/e2e-multi-device,
# which push this file to /data/local/tmp.
#
# They only require what Android provides (its shell, mksh, and toybox), and no
# root access, so that they work both on emulators and on physical devices.
#
# In particular, only mksh supports |& (coprocess) and EPOCHREALTIME (used to
# measure latencies without starting any process).

# Used to keep the standard input of nc open: otherwise, it would close its
# side of the connection immediately. (A fifo would be simpler, but they are
# forbidden to the shell user on some devices.)
KEEP_OPEN='sleep 600'

download() { # <host> <port>: print the checksum of the downloaded data
    $KEEP_OPEN |&
    nc "$1" "$2" <&p | md5sum
    kill $!
}

download_null() { # <host> <port>: download, without the cost of a checksum
    $KEEP_OPEN |&
    nc "$1" "$2" <&p > /dev/null
    kill $!
}

upload() { # <host> <port> <file>
    nc "$1" "$2" < "$3" > /dev/null
}

parallel() { # <count> <command...>
    local count=$1 i=0
    shift
    while [ $i -lt "$count" ]; do
        "$@" &
        i=$((i + 1))
    done
    wait
}

mixed() { # <host> <download port> <upload port> <file>: 3 downloads and 3 uploads
    parallel 3 download "$1" "$2" &
    parallel 3 upload "$1" "$3" "$4" &
    wait
}

repeat_while() { # <flag file> <command...>
    local flag=$1
    shift
    while [ -e "$flag" ]; do
        "$@"
    done
}

# Generate traffic until the flag file is deleted. The current transfers are
# then completed, so that no connection is aborted.
load() { # <flag file> <downloads> <uploads> <host> <download port> <upload port> <file>
    parallel "$2" repeat_while "$1" download_null "$4" "$5" &
    parallel "$3" repeat_while "$1" upload "$4" "$6" "$7" &
    wait
}

# Send small datagrams regularly, on a single connection.
# Print one line per reply: <received by the server> <sequence> <sent> <received>
udp() { # <host> <port> <count> <temporary file>
    local i=0 padding=0123456789012345678901234567890123456789012345678901234567890123456789
    while [ $i -lt "$3" ]; do
        echo "$i $EPOCHREALTIME $padding"
        i=$((i + 1))
        sleep 0.01
    done | nc -u -q 3 "$1" "$2" | while read -r total sequence sent ignored; do
        echo "$total $sequence $sent $EPOCHREALTIME"
    done > "$4"
    # do not print the result immediately, to avoid additional traffic over adb
    cat "$4"
    rm -f "$4"
}

dns_query() { # <host> <port> <query file> <sequence>
    local sent=$EPOCHREALTIME
    nc -u -q 3 "$1" "$2" < "$3" | {
        if [ "$(head -c 12 | wc -c)" -eq 12 ]; then
            echo "0 $4 $sent $EPOCHREALTIME"
        fi
    }
}

# Send DNS queries, each one on a new connection (like a real resolver).
# Print one line per reply, like udp().
dns() { # <host> <port> <count> <temporary file>
    local i=0
    # A query of type A for "e2e.test". It must be read from a file: printf may
    # write it byte by byte, so nc could split it into several datagrams.
    printf '\022\064\001\000\000\001\000\000\000\000\000\000\003e2e\004test\000\000\001\000\001' > "$4"
    while [ $i -lt "$3" ]; do
        dns_query "$1" "$2" "$4" $i &
        i=$((i + 1))
        sleep 0.2
    done
    wait
    rm -f "$4"
}

resolve_name() { # <name> <sequence>
    local sent=$EPOCHREALTIME
    # Resolve the name, but do not send anything. nc then waits 1 second before
    # exiting (this is the minimum), so ignore this delay. (ping would be more
    # natural, but it does not print anything before it exits.)
    if timeout 10 nc -u -q 1 "$1" 9 < /dev/null 2> /dev/null; then
        echo "0 $2 $((${sent%.*} + 1)).${sent#*.} $EPOCHREALTIME"
    fi
}

# Resolve names with the resolver of the system, so with the DNS servers of the
# VPN. The names are never in cache.
# Print one line per resolved name, like udp().
resolve() { # <domain> <count>
    local i=0
    while [ $i -lt "$2" ]; do
        resolve_name "e2e-$$-$i.$1" $i &
        i=$((i + 1))
        sleep 0.2
    done
    wait
}

send_ticks() { # <flag file> <name>
    echo "$2"
    while [ -e "$1" ]; do
        echo tick
        sleep 0.2
    done
}

# Keep a connection open and send a line regularly, until the flag file is
# deleted. If the connection is closed, then open another one.
ticks() { # <flag file> <host> <port> <name>
    while [ -e "$1" ]; do
        send_ticks "$1" "$4" | nc "$2" "$3" > /dev/null
        sleep 0.5
    done
}

"$@"
