#!/usr/bin/env python3
"""Observe a continuous connection of each device, for scripts/e2e-multi-device.

Each device keeps a TCP connection open and sends its name, then a line every 0.2
second. If its session is disturbed, then the connection is closed, or nothing is
received for a while.

    scripts/e2e_ticks.py serve --port 38780 --log ticks.log
    scripts/e2e_ticks.py mark
    scripts/e2e_ticks.py undisturbed --log ticks.log --name NAME --since TIME --max-gap 3
    scripts/e2e_ticks.py recovered --log ticks.log --name NAME --since TIME
    scripts/e2e_ticks.py interruptions --log ticks.log

The log contains a line per event: <time> <connection id> <name> open|tick|close.
"""
import argparse
import itertools
import socketserver
import sys
import threading
import time


def serve(args):
    lock = threading.Lock()
    ids = itertools.count(1)
    log = open(args.log, "w", newline="\n")

    def write(*fields):
        with lock:
            log.write("%.3f %s\n" % (time.time(), " ".join(map(str, fields))))
            log.flush()

    class Handler(socketserver.StreamRequestHandler):
        def handle(self):
            connection = next(ids)
            name = None
            try:
                for line in self.rfile:
                    if name is None:
                        name = line.decode(errors="replace").strip().replace(" ", "_")
                        write(connection, name, "open")
                    else:
                        write(connection, name, "tick")
            except OSError:
                pass
            if name is not None:
                write(connection, name, "close")

    class Server(socketserver.ThreadingTCPServer):
        daemon_threads = True

    with Server(("127.0.0.1", args.port), Handler) as server:
        print("ready", flush=True)
        server.serve_forever()


def read_ticks(args):
    """Return the time and the connection id of all the ticks of a device."""
    ticks = []
    with open(args.log) as f:
        for line in f:
            fields = line.split()
            if len(fields) == 4 and fields[2] == args.name and fields[3] == "tick":
                ticks.append((float(fields[0]), int(fields[1])))
    return ticks


def undisturbed(args):
    """Check that the connection is still the same, without any long interruption."""
    ticks = read_ticks(args)
    now = time.time()
    before = [tick for tick in ticks if tick[0] < args.since]
    after = [tick for tick in ticks if tick[0] >= args.since]
    if not before:
        print("no connection before")
        return 1
    connections = {connection for _, connection in before[-1:] + after}
    times = [before[-1][0]] + [t for t, _ in after] + [now]
    gap = max(b - a for a, b in zip(times, times[1:]))
    print("%s, longest interruption: %.1f s" % (
        "same connection" if len(connections) == 1 else "%d connections" % len(connections), gap))
    return 0 if len(connections) == 1 and gap <= args.max_gap else 1


def recovered(args):
    """Wait until the traffic is back, and print the longest interruption.

    Wait for a few seconds in any case: the interruption does not necessarily start immediately.
    """
    end = args.since + args.timeout
    while time.time() < end:
        time.sleep(0.2)
        now = time.time()
        times = [args.since] + [t for t, _ in read_ticks(args) if t >= args.since]
        last_second = [t for t in times if t >= now - 1]
        if now - args.since >= args.delay and len(last_second) >= 4 and last_second[-1] - last_second[0] >= 0.6:
            gap = max(b - a for a, b in zip(times, times[1:]))
            print("longest interruption: %.1f s" % gap)
            return 0
    print("no traffic after %d s" % args.timeout)
    return 1


def interruptions(args):
    """Print all the interruptions of every device longer than --max-gap."""
    with open(args.log) as f:
        names = sorted({fields[2] for fields in (line.split() for line in f) if len(fields) == 4})
    for args.name in names:
        ticks = read_ticks(args)
        for (start, before), (end, after) in zip(ticks, ticks[1:]):
            if end - start > args.max_gap:
                print("%s: no traffic during %.1f s, from %s to %s, then %s" % (
                    args.name, end - start, time.strftime("%H:%M:%S", time.localtime(start)),
                    time.strftime("%H:%M:%S", time.localtime(end)),
                    "same connection" if before == after else "new connection"))
        if ticks:
            print("%s: last traffic %.1f s ago" % (args.name, time.time() - ticks[-1][0]))
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("serve")
    command.add_argument("--port", type=int, required=True)
    command.add_argument("--log", required=True)
    commands.add_parser("mark", help="print the current time")
    for name in ("undisturbed", "recovered"):
        command = commands.add_parser(name)
        command.add_argument("--log", required=True)
        command.add_argument("--name", required=True)
        command.add_argument("--since", type=float, required=True)
        command.add_argument("--max-gap", type=float, default=3)
        command.add_argument("--timeout", type=float, default=60)
        command.add_argument("--delay", type=float, default=5)
    command = commands.add_parser("interruptions")
    command.add_argument("--log", required=True)
    command.add_argument("--max-gap", type=float, default=2)
    args = parser.parse_args()
    if args.command == "mark":
        print("%.3f" % time.time())
        return 0
    return {
        "serve": serve,
        "undisturbed": undisturbed,
        "recovered": recovered,
        "interruptions": interruptions,
    }[args.command](args)


if __name__ == "__main__":
    sys.exit(main())
