#!/usr/bin/env python3
"""Build the release archives of gnirehtet from already built artifacts.

Example:
    scripts/package-release.py --version v2.7.0 --out dist \\
        --apk app/build/outputs/apk/release/gnirehtet-release.apk \\
        --jar relay-java/build/libs/gnirehtet.jar \\
        --rust win64=gnirehtet.exe --rust linux64=gnirehtet

One archive is created for the Java relay server, and one for every Rust relay
server given by --rust NAME=PATH (the archive is named after NAME). The
checksums are written to SHA256SUMS.txt.

The archives have the same layout as the releases of the original project. The
executable files keep their Unix permissions, even when built on Windows.
"""
import argparse
import hashlib
import os
import time
import zipfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def read(path):
    with open(path, "rb") as f:
        return f.read()


def read_script(relative_path, crlf):
    """Read a script of the repository with the line endings of its target platform."""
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


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", required=True, help="version in the archive names, like v2.7.0")
    parser.add_argument("--apk", required=True, help="signed APK")
    parser.add_argument("--jar", required=True, help="Java relay server")
    parser.add_argument("--rust", action="append", default=[], metavar="NAME=PATH",
                        help="Rust relay server (may be repeated), for instance linux64=path/to/gnirehtet")
    parser.add_argument("--out", required=True, help="output directory")
    args = parser.parse_args()

    os.makedirs(args.out, exist_ok=True)
    apk = read(args.apk)
    archives = []

    for item in args.rust:
        name, _, path = item.partition("=")
        if not name or not path:
            parser.error("invalid --rust value: " + item)
        folder = "gnirehtet-rust-" + name
        if path.lower().endswith(".exe"):
            entries = [
                ("gnirehtet.apk", apk, 0o644),
                ("gnirehtet.exe", read(path), 0o755),
                ("gnirehtet-run.cmd", read_script("relay-rust/scripts/gnirehtet-run.cmd", crlf=True), 0o644),
            ]
        else:
            entries = [
                ("gnirehtet.apk", apk, 0o644),
                ("gnirehtet", read(path), 0o755),
            ]
        archive = os.path.join(args.out, "%s-%s.zip" % (folder, args.version))
        build_archive(archive, folder, entries)
        archives.append(archive)

    folder = "gnirehtet-java"
    archive = os.path.join(args.out, "%s-%s.zip" % (folder, args.version))
    build_archive(archive, folder, [
        ("gnirehtet.apk", apk, 0o644),
        ("gnirehtet.jar", read(args.jar), 0o644),
        ("gnirehtet", read_script("relay-java/scripts/gnirehtet", crlf=False), 0o755),
        ("gnirehtet.cmd", read_script("relay-java/scripts/gnirehtet.cmd", crlf=True), 0o644),
        ("gnirehtet-run.cmd", read_script("relay-java/scripts/gnirehtet-run.cmd", crlf=True), 0o644),
    ])
    archives.append(archive)

    with open(os.path.join(args.out, "SHA256SUMS.txt"), "w", newline="\n") as sums:
        for archive in archives:
            digest = hashlib.sha256(read(archive)).hexdigest()
            name = os.path.basename(archive)
            sums.write("%s  %s\n" % (digest, name))
            print(digest, name)


if __name__ == "__main__":
    main()
