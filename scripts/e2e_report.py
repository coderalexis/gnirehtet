#!/usr/bin/env python3
"""Record and summarize the results of scripts/e2e-test.

The results are stored in a file containing one JSON object per line.
"""
import argparse
import json
import math
import statistics
import sys


def add(args, **result):
    with open(args.results, "a", newline="\n") as f:
        f.write(json.dumps(result) + "\n")


def percentile(values, percent):
    """Nearest-rank percentile of sorted values."""
    return values[max(0, math.ceil(len(values) * percent / 100) - 1)]


def cmd_info(args):
    add(args, type="info", **dict(value.split("=", 1) for value in args.values))


def cmd_check(args):
    add(args, type="check", result=args.result, description=args.description)


def cmd_transfers(args):
    """Throughput of the transfers logged by the server after a given line."""
    transfers = {}
    with open(args.log) as f:
        for line in f.read().splitlines()[args.after:]:
            fields = line.split()
            if fields[1] == "ok":
                size = int(fields[2]) if fields[0] == "upload" else args.size
                speed, start, end = map(float, fields[-4:-1])
                transfers.setdefault(fields[0], []).append((size, speed, start, end))
    for direction, items in sorted(transfers.items()):
        duration = max(item[3] for item in items) - min(item[2] for item in items)
        total = sum(item[0] for item in items) / max(duration, 1e-6) / 1e6
        name = args.name if len(transfers) == 1 else "%s (%s)" % (args.name, direction)
        # the total is only meaningful if the transfers are simultaneous
        add(args, type="throughput", family=args.family, name=name, values=[item[1] for item in items],
            total=round(total, 2) if args.simultaneous else None)


def cmd_latency(args):
    """Loss and latency of datagrams, from the lines printed by e2e_device.sh."""
    replies = {}
    received = 0
    for line in sys.stdin:
        fields = line.split()
        if len(fields) == 4:
            received = max(received, int(fields[0]))
            replies[int(fields[1])] = (float(fields[3]) - float(fields[2])) * 1000
    values = sorted(replies.values())
    lost = args.sent - len(values)
    result = {"sent": args.sent, "lost": lost, "loss_percent": round(100 * lost / args.sent, 2)}
    if received:
        # at least, because the last reply may be one of those which are lost
        result["received_by_server"] = received
    if values:
        result.update(p50_ms=round(percentile(values, 50), 2), p95_ms=round(percentile(values, 95), 2),
                      p99_ms=round(percentile(values, 99), 2), max_ms=round(values[-1], 2))
    add(args, type="latency", family=args.family, name=args.name, **result)
    print("%d/%d lost%s" % (lost, args.sent,
                            ", p50 %(p50_ms)s ms, p95 %(p95_ms)s ms, max %(max_ms)s ms" % result if values else ""))
    sys.exit(0 if result["loss_percent"] <= args.max_loss else 1)


def netstat(path):
    """Parse the content of /proc/net/netstat and /proc/net/snmp."""
    values = {}
    with open(path) as f:
        lines = [line.split() for line in f if ":" in line]
    for names, numbers in zip(lines[0::2], lines[1::2]):
        values.update(zip((names[0] + name for name in names[1:]), numbers[1:]))
    return values


DROP_COUNTERS = {
    "TcpExt:TCPBacklogDrop": True,
    "TcpExt:TCPRcvQDrop": True,
    "TcpExt:TCPOFOQueue": True,
    # for information
    "TcpExt:TCPRcvCollapsed": False,
    "TcpExt:PruneCalled": False,
    "TcpExt:TCPZeroWindowDrop": False,
    "Tcp:RetransSegs": False,
    "Udp:RcvbufErrors": False,
}


def cmd_drops(args):
    before, after = netstat(args.before), netstat(args.after)
    counters = {}
    total = 0
    for key, is_drop in DROP_COUNTERS.items():
        # some counters do not exist on old kernels
        if key in before and key in after:
            counters[key.split(":")[1]] = delta = int(after[key]) - int(before[key])
            if is_drop:
                total += delta
    add(args, type="drops", name=args.name, counters=counters, readable=bool(counters))
    print(total if counters else "unknown")


def cmd_summary(args):
    with open(args.results) as f:
        results = [json.loads(line) for line in f]

    report = {"info": {}, "checks": [], "throughput": [], "latency": [], "drops": []}
    for result in results:
        kind = result.pop("type")
        if kind == "info":
            report["info"].update(result)
        else:
            report["checks" if kind == "check" else kind].append(result)

    if report["throughput"]:
        print("\n%-46s %3s %5s %8s %8s %8s %8s" % ("Throughput (MB/s)", "IP", "count", "min", "median", "max", "total"))
        for item in report["throughput"]:
            values = item["values"]
            print("%-46s %3s %5d %8.2f %8.2f %8.2f %8s" % (
                item["name"], item["family"], len(values), min(values), statistics.median(values), max(values),
                "" if item["total"] is None else "%.2f" % item["total"]))
    if report["latency"]:
        print("\n%-46s %3s %5s %8s %8s %8s %8s" % ("Datagrams (latency in ms)", "IP", "sent", "lost", "p50", "p95", "max"))
        for item in report["latency"]:
            print("%-46s %3s %5d %8d %8s %8s %8s" % (
                item["name"], item["family"], item["sent"], item["lost"],
                item.get("p50_ms", "-"), item.get("p95_ms", "-"), item.get("max_ms", "-")))
    for item in report["drops"]:
        counters = ", ".join("%s=%d" % counter for counter in item["counters"].items())
        print("\nKernel counters (%s): %s" % (item["name"], counters or "not readable"))

    if args.output:
        with open(args.output, "w", newline="\n") as f:
            json.dump(report, f, indent=2)
            f.write("\n")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("results")
    commands = parser.add_subparsers(required=True)

    command = commands.add_parser("info")
    command.add_argument("values", nargs="+", help="key=value")
    command.set_defaults(run=cmd_info)

    command = commands.add_parser("check")
    command.add_argument("result", choices=("ok", "fail", "skip"))
    command.add_argument("description")
    command.set_defaults(run=cmd_check)

    command = commands.add_parser("transfers")
    command.add_argument("--family", required=True)
    command.add_argument("--name", required=True)
    command.add_argument("--log", required=True)
    command.add_argument("--after", type=int, required=True, help="number of lines to ignore")
    command.add_argument("--size", type=int, required=True, help="size of a download, in bytes")
    command.add_argument("--simultaneous", action="store_true")
    command.set_defaults(run=cmd_transfers)

    command = commands.add_parser("latency")
    command.add_argument("--family", required=True)
    command.add_argument("--name", required=True)
    command.add_argument("--sent", type=int, required=True)
    command.add_argument("--max-loss", type=float, required=True, help="in percent")
    command.set_defaults(run=cmd_latency)

    command = commands.add_parser("drops")
    command.add_argument("--name", required=True)
    command.add_argument("before")
    command.add_argument("after")
    command.set_defaults(run=cmd_drops)

    command = commands.add_parser("summary")
    command.add_argument("--output")
    command.set_defaults(run=cmd_summary)

    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
