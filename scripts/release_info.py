#!/usr/bin/env python3
"""Read the versions declared by the sources and by an APK.

A relay server reinstalls the application if its version code is not exactly the
one it requires, so both must always be released together.

Executed as a script, check that all the versions declared by the sources are
consistent, and print the version name:
    scripts/release_info.py [--tag v2.7.0]
"""
import argparse
import os
import re
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

APP_GRADLE = "app/build.gradle"
CARGO_TOML = "relay-rust/Cargo.toml"
TRAY_CARGO_TOML = "tray/Cargo.toml"
RUST_MAIN = "relay-rust/src/main.rs"


class ReleaseError(Exception):
    pass


def find(relative_path, pattern):
    """Return the group matched by a pattern which must appear exactly once in a source file."""
    with open(os.path.join(REPO, relative_path), encoding="utf-8") as f:
        values = re.findall(pattern, f.read(), re.MULTILINE)
    if len(values) != 1:
        raise ReleaseError("%s: expected exactly one match for %s, found %d" % (relative_path, pattern, len(values)))
    return values[0]


def app_version_name():
    return find(APP_GRADLE, r'^\s*versionName\s*=\s*"([^"]+)"')


def app_version_code():
    return find(APP_GRADLE, r"^\s*versionCode\s*=\s*(\d+)")


def required_version_code():
    """Return the version code of the application required by the relay server."""
    return find(RUST_MAIN, r'const REQUIRED_APK_VERSION_CODE: &str = "(\d+)";')


def check_sources():
    """Fail if the versions declared by the sources are not consistent, return the version name."""
    name = app_version_name()
    cargo = find(CARGO_TOML, r'^version = "([^"]+)"')
    if cargo != name:
        raise ReleaseError("The version of the relay server (%s) is not the one of the application (%s)"
                           % (cargo, name))
    tray = find(TRAY_CARGO_TOML, r'^version = "([^"]+)"')
    if tray != name:
        raise ReleaseError("The version of the notification area icon (%s) is not the one of the application (%s)"
                           % (tray, name))
    code = app_version_code()
    required = required_version_code()
    if required != code:
        raise ReleaseError("The relay server requires the version code %s, but the application has %s"
                           % (required, code))
    return name


def find_aapt2():
    sdk = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
    if not sdk:
        raise ReleaseError("ANDROID_HOME must be set, to read the version of the APK")
    executable = "aapt2.exe" if os.name == "nt" else "aapt2"
    build_tools = os.path.join(sdk, "build-tools")
    versions = os.listdir(build_tools) if os.path.isdir(build_tools) else []
    for version in sorted(versions, key=lambda v: [int(n) for n in re.findall(r"\d+", v)], reverse=True):
        path = os.path.join(build_tools, version, executable)
        if os.path.isfile(path):
            return path
    raise ReleaseError("aapt2 not found in " + build_tools)


def apk_info(path):
    """Read the version of a built APK (not of its sources)."""
    process = subprocess.run([find_aapt2(), "dump", "badging", path], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             encoding="utf-8", errors="replace")
    match = re.search(r"^package: name='([^']+)' versionCode='(\d+)' versionName='([^']+)'", process.stdout,
                      re.MULTILINE)
    if process.returncode != 0 or not match:
        raise ReleaseError("Could not read the version of %s: %s" % (path, process.stderr.strip()))
    return {
        "package": match.group(1),
        "version_code": match.group(2),
        "version_name": match.group(3),
        "debuggable": re.search(r"^application-debuggable", process.stdout, re.MULTILINE) is not None,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tag", help="also check that this tag designates the version of the sources")
    args = parser.parse_args()
    name = check_sources()
    if args.tag and args.tag != "v" + name:
        raise ReleaseError("The tag is %s, but the version of the sources is %s" % (args.tag, name))
    print(name)


if __name__ == "__main__":
    try:
        main()
    except ReleaseError as e:
        sys.exit("ERROR: %s" % e)
