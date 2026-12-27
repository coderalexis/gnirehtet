#!/usr/bin/env python3
"""Build the release archives of gnirehtet from already built artifacts.

Example:
    scripts/package-release.py --version v2.7.0 --out dist \\
        --apk app/build/outputs/apk/release/gnirehtet-release.apk \\
        --jar relay-java/build/libs/gnirehtet.jar \\
        --rust win64=gnirehtet.exe --rust linux64=gnirehtet

One archive is created for the Java relay server, and one for every Rust relay
server given by --rust NAME=PATH (the archive is named after NAME). Each of them
contains the license and the same application, which must have the version required
by the relay servers. The checksums of all the archives are written to SHA256SUMS.

With --report, a build-info.json file written by scripts/check-relay.py must be
present next to each relay server. They are used to write a table (in Markdown)
indicating what has been executed, and what has only been built.

The archives have the same layout as the releases of the original project. The
executable files keep their Unix permissions, even when built on Windows.

It requires ANDROID_HOME, to read the version of the application.
"""
import argparse
import hashlib
import json
import os
import sys
import time
import zipfile

import release_info
from release_info import ReleaseError

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# in the order of the report
PLATFORMS = {
    "win64": "Windows x86-64",
    "win-arm64": "Windows ARM64",
    "linux64": "Linux x86-64",
    "linux-arm64": "Linux ARM64",
    "macos-arm64": "macOS Apple Silicon",
    "macos-x86_64": "macOS Intel",
    "java": "Java 21 or later",
}

TEST_NOTICE = """\
NOT FOR DISTRIBUTION

This archive has been built to test the release workflow. The application is
signed with a temporary key: it cannot replace the application of a release,
and a release cannot replace it.

https://github.com/coderalexis/gnirehtet/releases
"""


def read(path):
    with open(path, "rb") as f:
        return f.read()


def read_text(relative_path, crlf):
    """Read a text file of the repository with the line endings of its target platform."""
    data = read(os.path.join(REPO, relative_path)).replace(b"\r\n", b"\n")
    return data.replace(b"\n", b"\r\n") if crlf else data


def build_archive(path, folder, entries):
    now = time.localtime()[:6]
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for name, data, mode in entries:
            info = zipfile.ZipInfo(folder + "/" + name, now)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3  # Unix, so that the permissions are restored
            info.external_attr = (0o100000 | mode) << 16
            archive.writestr(info, data)


def check_application(path, unsigned_test):
    """Fail if the application is not the one required by the relay servers, return its version code."""
    release_info.check_sources()
    apk = release_info.apk_info(path)
    for flavor in ("rust", "java"):
        required = release_info.required_version_code(flavor)
        if apk["version_code"] != required:
            raise ReleaseError("The %s relay server requires the version code %s, but %s has %s"
                               % (flavor, required, path, apk["version_code"]))
    if apk["version_name"] != release_info.app_version_name():
        raise ReleaseError("Unexpected version name in %s: %s" % (path, apk["version_name"]))
    if apk["debuggable"] and not unsigned_test:
        raise ReleaseError("%s is a debug application" % path)
    print("%s %s (version code %s)" % (apk["package"], apk["version_name"], apk["version_code"]))
    return apk["version_code"]


def read_build_info(name, path, version_code):
    """Read what check-relay.py recorded, and check that it is about this file and this application."""
    info_path = os.path.join(os.path.dirname(path), "build-info.json")
    try:
        info = json.loads(read(info_path))
    except (OSError, ValueError) as e:
        raise ReleaseError("Could not read the result of check-relay.py for %s: %s" % (name, e))
    if info["name"] != name:
        raise ReleaseError("%s is about %s, not %s" % (info_path, info["name"], name))
    if info["sha256"] != hashlib.sha256(read(path)).hexdigest():
        raise ReleaseError("%s is not the file which has been checked" % path)
    if info["required_apk_version_code"] != version_code:
        raise ReleaseError("The relay server %s requires the version code %s, but the application has %s"
                           % (name, info["required_apk_version_code"], version_code))
    return info


def write_report(path, version, rows):
    """Write the table of the archives, to be included in the release notes."""
    lines = [
        "| Archive | Platform | Checked format | Built | Executed? | Size |",
        "|---|---|---|---|---|---|",
    ]
    for name, platform in PLATFORMS.items():
        if name not in rows:
            continue
        archive, info = rows[name]
        built = "once" if name == "java" else "natively" if info["built"] == "native" else "cross-compiled"
        if info["runner"]:
            built += " (%s)" % info["runner"]
        executed = "yes" if info["executed"] else "**built, not executed**"
        lines.append("| `%s` | %s | %s | %s | %s | %.1f MB |" % (
            os.path.basename(archive), platform, info["format"], built, executed, os.path.getsize(archive) / 1e6))
    missing = [platform for name, platform in PLATFORMS.items() if name not in rows]
    lines += [
        "",
        "\"Executed\" is about the automatic test of these files: the relay server starts and",
        "accepts a client on a computer having this architecture. It does not include the",
        "traffic of a phone.",
    ]
    if missing:
        lines += ["", "Not included in %s, because it could not be built: %s." % (version, ", ".join(missing))]
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", required=True, help="version in the archive names, like v2.7.0")
    parser.add_argument("--apk", required=True, help="signed APK")
    parser.add_argument("--jar", required=True, help="Java relay server")
    parser.add_argument("--rust", action="append", default=[], metavar="NAME=PATH",
                        help="Rust relay server (may be repeated), for instance linux64=path/to/gnirehtet")
    parser.add_argument("--out", required=True, help="output directory")
    parser.add_argument("--report", metavar="FILE", help="write what has been checked for each archive")
    parser.add_argument("--unsigned-test", action="store_true",
                        help="accept a debug application, and add a notice to the archives: not for distribution")
    args = parser.parse_args()

    rust = []
    for item in args.rust:
        name, _, path = item.partition("=")
        if not name or not path:
            parser.error("invalid --rust value: " + item)
        if name not in PLATFORMS or name == "java":
            parser.error("unknown platform: " + name)
        rust.append((name, path))

    version_code = check_application(args.apk, args.unsigned_test)
    infos = {}
    if args.report:
        for name, path in rust + [("java", args.jar)]:
            infos[name] = read_build_info(name, path, version_code)

    os.makedirs(args.out, exist_ok=True)
    common = [
        ("gnirehtet.apk", read(args.apk), 0o644),
        ("LICENSE", read_text("LICENSE", crlf=False), 0o644),
    ]
    if args.unsigned_test:
        common.append(("NOT-FOR-DISTRIBUTION.txt", TEST_NOTICE.replace("\n", "\r\n").encode(), 0o644))
    archives = {}

    for name, path in rust:
        folder = "gnirehtet-rust-" + name
        if path.lower().endswith(".exe"):
            entries = [
                ("gnirehtet.exe", read(path), 0o755),
                ("gnirehtet-run.cmd", read_text("relay-rust/scripts/gnirehtet-run.cmd", crlf=True), 0o644),
            ]
        else:
            entries = [
                ("gnirehtet", read(path), 0o755),
            ]
        archive = os.path.join(args.out, "%s-%s.zip" % (folder, args.version))
        build_archive(archive, folder, common + entries)
        archives[name] = archive

    folder = "gnirehtet-java"
    archive = os.path.join(args.out, "%s-%s.zip" % (folder, args.version))
    build_archive(archive, folder, common + [
        ("gnirehtet.jar", read(args.jar), 0o644),
        ("gnirehtet", read_text("relay-java/scripts/gnirehtet", crlf=False), 0o755),
        ("gnirehtet.cmd", read_text("relay-java/scripts/gnirehtet.cmd", crlf=True), 0o644),
        ("gnirehtet-run.cmd", read_text("relay-java/scripts/gnirehtet-run.cmd", crlf=True), 0o644),
    ])
    archives["java"] = archive

    with open(os.path.join(args.out, "SHA256SUMS"), "w", newline="\n") as sums:
        for archive in archives.values():
            digest = hashlib.sha256(read(archive)).hexdigest()
            name = os.path.basename(archive)
            sums.write("%s  %s\n" % (digest, name))
            print(digest, name)

    if args.report:
        write_report(args.report, args.version, {name: (archives[name], infos[name]) for name in archives})


if __name__ == "__main__":
    try:
        main()
    except ReleaseError as e:
        sys.exit("ERROR: %s" % e)
