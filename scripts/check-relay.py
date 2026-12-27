#!/usr/bin/env python3
"""Check a relay server built for a release, and record what has been checked.

Examples:
    scripts/check-relay.py --name linux64 --target x86_64-unknown-linux-musl --built native \\
        --run --info build-info.json ./gnirehtet
    scripts/check-relay.py --name java --target java --built native \\
        --run --info build-info.json java -jar gnirehtet.jar

The last argument is the file to check. Its header must match the target. With
--run, it is also executed: it must print its usage, then start a relay server
which accepts a client. Without --run, it is recorded as "not executed": only
use it if this computer cannot execute this architecture.

The version code of the application required by the relay server is read from
the output of "status --json" with --run, and from the sources otherwise.

scripts/package-release.py --report reads the resulting JSON file.
"""
import argparse
import hashlib
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zipfile

import release_info
from release_info import ReleaseError

START_TIMEOUT = 30  # seconds
STATUS_TIMEOUT = 60  # it waits for the answers of the DNS servers

ELF_MACHINES = {62: "x86_64", 183: "aarch64"}
PE_MACHINES = {0x8664: "x86_64", 0xAA64: "aarch64"}
MACHO_CPU_TYPES = {0x01000007: "x86_64", 0x0100000C: "aarch64"}
PT_INTERP = 3


def describe_elf(data):
    if data[4] != 2 or data[5] != 1:
        raise ReleaseError("Not a 64-bit little-endian ELF file")
    machine, = struct.unpack_from("<H", data, 18)
    offset, = struct.unpack_from("<Q", data, 32)
    entry_size, count = struct.unpack_from("<HH", data, 54)
    types = [struct.unpack_from("<I", data, offset + i * entry_size)[0] for i in range(count)]
    # a dynamically linked executable requires an interpreter (ld.so)
    return "ELF", ELF_MACHINES.get(machine, hex(machine)), PT_INTERP not in types


def describe_pe(data):
    offset, = struct.unpack_from("<I", data, 60)
    if data[offset:offset + 4] != b"PE\0\0":
        raise ReleaseError("Not a PE file")
    machine, = struct.unpack_from("<H", data, offset + 4)
    # the name of the DLL is in the import table if the C runtime is not statically linked
    return "PE", PE_MACHINES.get(machine, hex(machine)), b"vcruntime140" not in data.lower()


def describe_macho(data):
    cpu_type, = struct.unpack_from("<I", data, 4)
    return "Mach-O", MACHO_CPU_TYPES.get(cpu_type, hex(cpu_type)), None


def describe(data):
    """Return the format, the architecture, and whether the C runtime is statically linked."""
    if data[:4] == b"\x7fELF":
        return describe_elf(data)
    if data[:2] == b"MZ":
        return describe_pe(data)
    if data[:4] == b"\xcf\xfa\xed\xfe":
        return describe_macho(data)
    raise ReleaseError("Unknown executable format (it starts with %s)" % data[:4].hex())


def check_header(path, data, target):
    """Fail if the file is not an executable for the target, return its description."""
    if target == "java":
        with zipfile.ZipFile(path) as jar:
            if "Main-Class: com.genymobile.gnirehtet.Main" not in jar.read("META-INF/MANIFEST.MF").decode():
                raise ReleaseError("%s is not the Java relay server" % path)
        return "JAR"
    expected_format = "PE" if "-windows-" in target else "Mach-O" if "-apple-" in target else "ELF"
    expected_arch = target.split("-")[0]
    try:
        actual_format, actual_arch, static = describe(data)
    except struct.error:
        raise ReleaseError("The header of %s is truncated" % path)
    if (actual_format, actual_arch) != (expected_format, expected_arch):
        raise ReleaseError("%s is %s %s, but %s %s is expected for %s"
                           % (path, actual_format, actual_arch, expected_format, expected_arch, target))
    if static is False:
        raise ReleaseError("The C runtime is not statically linked in " + path)
    return "%s %s" % (actual_format, actual_arch)


def check_usage(command, arguments):
    result = subprocess.run(command + arguments, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            timeout=START_TIMEOUT)
    output = result.stdout.decode(errors="replace")
    if "Syntax: gnirehtet" not in output:
        raise ReleaseError("The usage is not printed by %s (exit code %d):\n%s"
                           % (command + arguments, result.returncode, output))


def read_required_version_code(command):
    """Ask the relay server for the version code of the application it requires."""
    # adb is not necessary: do not start it
    env = dict(os.environ, ADB=os.path.join(tempfile.gettempdir(), "gnirehtet-missing-adb"))
    result = subprocess.run(command + ["status", "--json"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            env=env, timeout=STATUS_TIMEOUT)
    try:
        return str(int(json.loads(result.stdout)["required_apk_version_code"]))
    except (ValueError, KeyError, TypeError) as e:
        raise ReleaseError("Could not read the output of status --json (exit code %d): %r\n%s"
                           % (result.returncode, e, result.stdout.decode(errors="replace")))


def kill_tree(process):
    """Kill a process and its children: java may be a launcher which starts the actual one."""
    if os.name == "nt" and process.poll() is None:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], stdout=subprocess.DEVNULL, check=False)
    # harmless if it is already terminated
    process.kill()
    process.wait()


def connect(process, port):
    """Connect as the Android application does, and return the client id sent by the relay server."""
    deadline = time.monotonic() + START_TIMEOUT
    while True:
        if process.poll() is not None:
            raise ReleaseError("The relay server stopped (exit code %d)" % process.returncode)
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=5) as client:
                data = b""
                while len(data) < 4:
                    chunk = client.recv(4 - len(data))
                    if not chunk:
                        raise ReleaseError("The relay server closed the connection")
                    data += chunk
                return struct.unpack(">I", data)[0]
        except OSError as e:
            if time.monotonic() > deadline:
                raise ReleaseError("Could not connect to the relay server: %s" % e)
            time.sleep(0.2)


def check_relay(command):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    with tempfile.TemporaryFile() as log:
        process = subprocess.Popen(command + ["relay", "-p", str(port)], stdout=log, stderr=subprocess.STDOUT)
        try:
            client_id = connect(process, port)
            time.sleep(1)
            if process.poll() is not None:
                raise ReleaseError("The relay server stopped (exit code %d)" % process.returncode)
            print("The relay server accepted the client #%d" % client_id)
        finally:
            kill_tree(process)
            log.seek(0)
            print(log.read().decode(errors="replace"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True, help="name of the archive, for instance linux64")
    parser.add_argument("--target", required=True, help="Rust target, or java")
    parser.add_argument("--built", required=True, choices=["native", "cross"])
    parser.add_argument("--run", action="store_true", help="also execute it")
    parser.add_argument("--info", required=True, help="JSON file to write")
    parser.add_argument("command", nargs=argparse.REMAINDER, help="command, ending with the file to check")
    args = parser.parse_args()
    if not args.command:
        parser.error("the file to check is missing")

    path = args.command[-1]
    with open(path, "rb") as f:
        data = f.read()
    description = check_header(path, data, args.target)
    print("%s: %s, %d bytes" % (path, description, len(data)))

    required_version_code = release_info.required_version_code("java" if args.target == "java" else "rust")
    if args.run:
        command = args.command[:-1] + [os.path.abspath(path)]
        check_usage(command, [])
        check_usage(command, ["--help"])
        actual = read_required_version_code(command)
        if actual != required_version_code:
            raise ReleaseError("%s requires the version code %s, but the sources declare %s: it is not up to date"
                               % (path, actual, required_version_code))
        check_relay(command)

    info = {
        "name": args.name,
        "target": args.target,
        "built": args.built,
        "format": description,
        "executed": args.run,
        "runner": " ".join(filter(None, (os.environ.get("RUNNER_OS"), os.environ.get("RUNNER_ARCH")))),
        "commit": os.environ.get("GITHUB_SHA", ""),
        "required_apk_version_code": required_version_code,
        "required_apk_version_code_source": "binary" if args.run else "sources",
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
    }
    with open(args.info, "w", newline="\n") as f:
        json.dump(info, f, indent=2)
        f.write("\n")
    print(json.dumps(info, indent=2))


if __name__ == "__main__":
    try:
        main()
    except ReleaseError as e:
        sys.exit("ERROR: %s" % e)
