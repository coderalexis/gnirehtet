# Gnirehtet for developers


## Getting started

### Requirements

To build the Android application, you need the [Android SDK] (_Android Studio_) and a
JDK 21 or later (`openjdk-21-jdk`; the build is tested with JDK 21 and 25).

To build the relay server, you need the [Rust] environment:

```bash
wget https://sh.rustup.rs -O rustup-init
sh rustup-init
```

[Android SDK]: https://developer.android.com/studio/index.html
[Rust]: https://www.rust-lang.org/


### Build

#### Everything

If `gradle` is installed on your computer:

    gradle build

Otherwise, you can call the [gradle wrapper]:

    ./gradlew build

This will build the Android application and the relay server, both in debug and
release versions.

[gradle wrapper]: https://docs.gradle.org/current/userguide/gradle_wrapper.html


#### Specific parts

Several _gradle_ tasks are exposed in the root project:

 - `debugRust` and `releaseRust` build the Android application, the relay server and the
   [notification area icon](#notification-area-icon);
 - `checkAll` executes all their tests and checks (Checkstyle, Android lint, `cargo fmt`,
   `cargo clippy`). Any warning is an error, except from Android lint and the "info" level of
   Checkstyle.

Before pushing anything:

    ./gradlew debugRust checkAll

Even if the Rust build tasks are exposed through `gradle` (which wraps calls to
`cargo`), it is often more convenient to use `cargo` directly.

For instance, to build a release version of the relay server:

    cd relay-rust
    cargo build --release

It will generate the binary in `target/release/gnirehtet`.


#### End-to-end tests

The script [`scripts/e2e-test`](scripts/e2e-test) tests the whole chain with a
real device or an emulator: it installs the application, starts a relay server,
then checks that downloads and uploads (alone, in parallel and mixed) are
intact, that many consecutive downloads complete without any packet dropped by
the device, that UDP and DNS still work during TCP transfers, and that
everything stops properly. It also measures the throughput, the latency and the
loss.

    ./gradlew debugRust
    scripts/e2e-test app/build/outputs/apk/debug/gnirehtet-debug.apk \
        relay-rust/target/debug/gnirehtet

It requires `python3` on the computer. The device does not need to be rooted:
the commands it executes ([`scripts/e2e_device.sh`](scripts/e2e_device.sh)) only
use what Android provides. No Internet access is necessary.

If several devices are connected, select one with `ANDROID_SERIAL`. Other
environment variables change what is tested, for example:

    # with a physical device where the application is already installed and
    # authorized, write the results to a JSON file
    ANDROID_SERIAL=0123456789abcdef E2E_NO_INSTALL=1 E2E_REPORT=result.json \
        scripts/e2e-test app/build/outputs/apk/debug/gnirehtet-debug.apk \
        relay-rust/target/release/gnirehtet

    # make the relay server lose 2% of the packets, and check that it retransmits
    # some of them, for each IP version
    GNIREHTET_TEST_DROP_EVERY=50 E2E_VERBOSE=1 E2E_FAMILY=both scripts/e2e-test ...

Execute `scripts/e2e-test` without any argument to list them. `E2E_FAMILY`
selects the IP version (`4`, `6` or `both`). IPv6 does not require any IPv6
connectivity, because the device only exchanges data with the computer (`fd00::1` is
mapped to `::1`). The expected result of `-6` depends on the IPv6 connectivity of the
computer.

To compare the performance of two versions, use release builds, the same device,
the same cable and the same USB port, and repeat the tests to know the variation
between two executions. The reference results are in
[`docs/benchmarks`](docs/benchmarks).

On GitHub, the workflow _End-to-end tests_ runs it on an emulator; it must be
started manually from the _Actions_ tab.

Another script, [`scripts/e2e-multi-device`](scripts/e2e-multi-device), requires two
devices connected at the same time (for example a phone and an emulator). It executes
the commands on one of them, and checks that the connection of the other one is not
disturbed. It also restarts the adb server:

    E2E_SERIALS="0123456789abcdef emulator-5554" \
        scripts/e2e-multi-device relay-rust/target/release/gnirehtet

What cannot be tested automatically (unplugging the cable, suspending the computer...) is
listed in [`docs/benchmarks/pendiente-hardware.md`](docs/benchmarks/pendiente-hardware.md)
(in Spanish).


#### Releases

On GitHub, the workflow [_Release_](.github/workflows/release.yml) builds
everything: the application, and the relay server for Linux, Windows (x86-64 and
ARM64) and macOS (Apple Silicon and Intel). It is started by pushing a tag, which must
be the version of the sources:

    git tag -a v2.8.0 -m "Gnirehtet 2.8.0"
    git push origin v2.8.0

It then:

 1. checks that the tag and all the versions declared by the sources are
    consistent ([`scripts/release_info.py`](scripts/release_info.py));
 2. builds the relay servers, checks the format and the architecture of each
    binary, and executes it if the runner supports it
    ([`scripts/check-relay.py`](scripts/check-relay.py)): it must start, accept a
    client, and require the expected version of the application;
 3. waits for an approval, then signs the application with the release key;
 4. creates the archives (containing the relay server, the application, the
    [license](LICENSE) and, on Windows, the notification area icon) and `SHA256SUMS`, provided that the application has the
    version code required by the relay server
    ([`scripts/package-release.py`](scripts/package-release.py));
 5. creates a **draft** release, whose notes are `docs/releases/<tag>.md`,
    completed by the list of the archives and by what has been executed or only
    built.

The macOS binaries are [cross-compiled on Linux](#cross-compile-the-relay-server-from-linux-to-macos),
because GitHub often has no macOS runner available for this repository. Therefore, they
are checked but not executed, and the notes indicate it.

Before pushing the tag, and before publishing the draft, follow the checklist in
[`docs/releases`](docs/releases/README.md).


##### Test the workflow

From the _Actions_ tab (_Run workflow_), or with `gh`, the workflow may be started
for any branch. It never creates any tag or release in that case, the archives are
only attached to the run:

    # without the release key: the archives contain a debug application, signed with
    # a temporary key. They must not be distributed.
    gh workflow run release.yml --ref <branch> -f mode=unsigned-test

    # with the release key (requires the environment below)
    gh workflow run release.yml --ref master -f mode=signed-test

With `-f native-macos=true`, two additional jobs execute the cross-compiled macOS binaries
(without any phone) and `cargo test` on macOS runners. The other jobs never wait for them,
but if there is no available runner, GitHub cancels them after 15 minutes and reports the
whole run as failed: that is why they are never started for a release.


##### Release key

The application must be signed with a release key. Android only upgrades an
installed application if the new version is signed with the same key, so
create this key once, and keep the keystore and its passwords in a safe place (with
a backup: if it is lost, no installed application can be upgraded anymore):

    keytool -genkeypair -v -keystore gnirehtet-release.keystore \
        -alias gnirehtet -keyalg RSA -keysize 4096 -validity 10000

`keytool` asks for a single password, used for both the keystore and the key. Never
commit the keystore. To know the fingerprint of the certificate, which is not
secret:

    keytool -list -v -keystore gnirehtet-release.keystore -alias gnirehtet

The workflow reads the key from the secrets of an _environment_ named `release`.
Unlike the secrets of the repository, they are only available to the job which signs
the application, once it has been approved. **Create the environment before starting
the workflow with the key**: otherwise, GitHub creates it without any protection.

In the settings of the repository on GitHub:

 1. _Environments_ → _New environment_, named `release`;
 2. enable _Required reviewers_, add yourself, and keep _Prevent self-review_
    disabled (if you are alone, nobody else can approve);
 3. in _Deployment branches and tags_, choose _Selected branches and tags_, then add
    the branch `master` and the tag `v*`;
 4. _Save protection rules_.

Or with `gh`:

    gh api --method PUT repos/coderalexis/gnirehtet/environments/release --input - <<EOF
    {
      "reviewers": [{"type": "User", "id": $(gh api user --jq .id)}],
      "prevent_self_review": false,
      "deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}
    }
    EOF
    gh api --method POST -f name=master -f type=branch \
        repos/coderalexis/gnirehtet/environments/release/deployment-branch-policies
    gh api --method POST -f name='v*' -f type=tag \
        repos/coderalexis/gnirehtet/environments/release/deployment-branch-policies

Then add the secrets to this environment (_Add environment secret_, or the
following commands: `gh` asks for the passwords, so that they are not stored in the
history of the shell):

    base64 -w0 gnirehtet-release.keystore |
        gh secret set RELEASE_KEYSTORE_BASE64 --env release --repo coderalexis/gnirehtet
    gh secret set RELEASE_KEY_ALIAS --env release --repo coderalexis/gnirehtet --body gnirehtet
    gh secret set RELEASE_STORE_PASSWORD --env release --repo coderalexis/gnirehtet
    gh secret set RELEASE_KEY_PASSWORD --env release --repo coderalexis/gnirehtet

Do not define them in the secrets of the repository.

Finally, start the workflow with `mode=signed-test`, approve the job _Sign the
application_, and check that the fingerprint printed in the summary of the run is
the one of your certificate.

The releases up to v2.6.2 of this fork were signed with a development key: the
first release signed with the release key cannot replace them, so the
application must be uninstalled once (`gnirehtet uninstall`).


##### Local builds

To build a signed application locally, pass the values to gradle (or put them in
`~/.gradle/gradle.properties`):

    ./gradlew :app:assembleRelease \
        -PRELEASE_STORE_FILE=/path/to/gnirehtet-release.keystore \
        -PRELEASE_STORE_PASSWORD=... \
        -PRELEASE_KEY_ALIAS=gnirehtet \
        -PRELEASE_KEY_PASSWORD=...

The script `./release` builds the archives locally, for Linux and Windows x86-64
only. The binaries are not the ones of the workflow (the Linux one is not statically
linked, and the Windows one is [cross-compiled](#cross-compile-the-relay-server-from-linux-to-windows)),
so it is not used to make the releases.


#### Cross-compile the relay server from Linux to Windows

To build `gnirehtet.exe` from Linux, install the cross-compile toolchain (on
Debian):

    sudo apt install gcc-mingw-w64-x86-64
    rustup target add x86_64-pc-windows-gnu

Add the following lines to `~/.cargo/config.toml`:

    [target.x86_64-pc-windows-gnu]
    linker = "x86_64-w64-mingw32-gcc"
    ar = "x86_64-w64-mingw32-gcc-ar"

Then build:

    cargo build --release --target=x86_64-pc-windows-gnu

It will generate `target/x86_64-pc-windows-gnu/release/gnirehtet.exe`.


#### Cross-compile the relay server from Linux to macOS

This is how the macOS binaries of the releases are built, and the workflow _CI_ does it for
every push. On Linux x86-64:

    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    python3 -m venv zig-venv
    zig-venv/bin/pip install --require-hashes -r scripts/build-macos-requirements.txt
    PATH="$PWD/zig-venv/bin:$PATH" scripts/build-macos aarch64-apple-darwin x86_64-apple-darwin

It will generate `target/<target>/release/gnirehtet` in `relay-rust`.

The binaries are linked by [Zig], through [cargo-zigbuild]. The SDK of Apple, whose license
only allows to use it on a Mac, is not necessary: Zig contains the list of the functions
provided by the system library, and [`relay-rust/macos-stubs`](relay-rust/macos-stubs)
declares the other libraries used by the dependencies: _CoreFoundation_ (by `chrono`, to
know the time zone), _Foundation_ and _libobjc_ (requested by `ctrlc`, but no function is
used). These files only contain names: the actual libraries are the ones of the Mac which
executes the program. If the update of a dependency requires another function, the link
fails with an "undefined symbol": add it there, provided that it exists in macOS 11, the
oldest supported version.

The warning about `xcrun` (_find MacOSX.sdk failed_) is expected.

Apple Silicon only executes signed programs. Zig adds an _ad hoc_ signature, which does not
identify anybody: [`scripts/check-relay.py`](scripts/check-relay.py) verifies that it
matches the content of the file. The binaries are neither signed with a certificate of Apple nor
notarized, so the users must [authorize them manually](README.md#macos).

**These binaries have never been executed with a phone.**

[Zig]: https://ziglang.org/
[cargo-zigbuild]: https://github.com/rust-cross/cargo-zigbuild


### Android Studio

To import the project in _Android Studio_: File → Import…

From there, you can develop on the Android application. You can also execute any
_gradle_ tasks, and run the tests with visual results.


## Overview

The client registers itself as a [VPN], in order to intercept the whole device
network traffic.

It exchanges raw IP packets ([IPv4][IPv4 packets] and, optionally,
[IPv6][IPv6 packets]) as `byte[]` with the device:
 - it receives packets from the Android applications or system;
 - it must forge response packets.

The client (executed on the Android device) just maintains a TCP connection to
the relay server, and sends the raw packets to it.

This TCP connection is established over _adb_, after we started a reverse
port redirection:

    adb reverse localabstract:gnirehtet tcp:31416

This means that every connection initiated to `localhost:31416` from the device
will be redirected to the port `31416` on the computer, on which the relay
server is listening.

The relay server does all the hard work. It receives the IP packets from every
connected client and opens [standard sockets][berkeley] (which, of course, don't
require _root_) accordingly, then relays data in both directions. This requires
to translate packets between level 3 (on the device side) and level 5 (on the
network side) in the [OSI model].

In a sense, the relay server behaves like a [NAT] (more precisely a
[port-restricted cone NAT][portNAT]), in that it opens connections on behalf of
private peers. However, it differs from a standard NAT in the way it
communicates with the clients (the private peers), by using a very specific
(though simple) protocol, over a TCP connection.

[VPN]: https://developer.android.com/reference/android/net/VpnService.html
[IPv4 packets]: https://en.wikipedia.org/wiki/IPv4#Packet_structure
[IPv6 packets]: https://en.wikipedia.org/wiki/IPv6_packet
[OSI model]: https://en.wikipedia.org/wiki/OSI_model
[berkeley]: https://en.wikipedia.org/wiki/Berkeley_sockets
[NAT]: https://en.wikipedia.org/wiki/Network_address_translation
[portNAT]: https://en.wikipedia.org/wiki/Network_address_translation#Methods_of_translation


## Client

The client is an _Android_ project located in [`app/`](app/).

The [`VpnService`] is implemented by [`GnirehtetService`].

We control the application through intents to [`GnirehtetActivity`].

Some configuration options may be passed as extra parameters, converted to a
[`VpnConfiguration`] instance. Currently, the user can configure the DNS servers
and the routes to use.

The VPN always has the IPv4 address `10.0.0.2`. If at least one of the routes is
an IPv6 route, then it also has the address `fd00::2`, and the IPv6 packets are
forwarded to the relay server. Otherwise, they are dropped: the system sends some
IPv6 packets on the VPN interface even if it has no IPv6 address, but the relay
server may not support them.

The very first time, Android requests to the user the permission to enable the
VPN. In that case, the API requires to call [`startActivityForResult`]. This
authorization flow is handled in [`GnirehtetActivity`], which then starts
[`GnirehtetService`].

[`RelayTunnel`] manages one connection to the relay server.
[`PersistentRelayTunnel`] manages [`RelayTunnel`] instances to handle
reconnections, so that we can stop and start the relay while the client keeps
running.

Many applications check whether the device is connected by calling
`getActiveNetworkInfo()`. Behind a VPN, Android answers with the state of the
_underlying network_ declared by the VPN, or of the default network if nothing is
declared. Without Wi-Fi or mobile data, there is no default network, so these
applications would consider that they are offline. Therefore,
[`UnderlyingNetworkWatcher`] watches the networks of the device:
 - if there is a physical network, it declares nothing: Android follows it, so the
   VPN is metered only if this network is;
 - otherwise, it declares the VPN itself. In that case, the VPN is always metered.

The VPN network must be watched, because Android publishes it some time after
`establish()` returned. The choice is implemented in
[`UnderlyingNetworkSelector`], which does not depend on Android.

To send response packets to the system, we must write one packet at a time to
the VPN interface. Since we receive packets from the relay server over a TCP
connection, we have to split writes at packet boundaries: this is the purpose
of [`IPPacketOutputStream`]. If the tunnel is reconnected, or if the data are
invalid, the boundaries are lost, so it starts again from a new connection.

Each direction is handled by a thread ([`ForwardingTask`]). If one of them ends
unexpectedly, for example because the VPN interface cannot be written anymore, then
[`GnirehtetService`] stops the VPN and reports the error in a notification.
Otherwise, the device would not have any network until the VPN is stopped manually.

[`VpnService`]: https://developer.android.com/reference/android/net/VpnService.html
[`GnirehtetService`]: app/src/main/java/com/genymobile/gnirehtet/GnirehtetService.java
[`UnderlyingNetworkWatcher`]: app/src/main/java/com/genymobile/gnirehtet/UnderlyingNetworkWatcher.java
[`UnderlyingNetworkSelector`]: app/src/main/java/com/genymobile/gnirehtet/UnderlyingNetworkSelector.java
[`GnirehtetActivity`]: app/src/main/java/com/genymobile/gnirehtet/GnirehtetActivity.java
[`VpnConfiguration`]: app/src/main/java/com/genymobile/gnirehtet/VpnConfiguration.java
[`startActivityForResult`]: https://developer.android.com/reference/android/app/Activity.html#startActivityForResult%28android.content.Intent,%20int%29
[`Activity`]: https://developer.android.com/reference/android/app/Activity.html
[`RelayTunnel`]: app/src/main/java/com/genymobile/gnirehtet/RelayTunnel.java
[`PersistentRelayTunnel`]: app/src/main/java/com/genymobile/gnirehtet/PersistentRelayTunnel.java
[`ForwardingTask`]: app/src/main/java/com/genymobile/gnirehtet/ForwardingTask.java
[`IPPacketOutputStream`]: app/src/main/java/com/genymobile/gnirehtet/IPPacketOutputStream.java


## Relay server

The relay server is a _Rust_ project located in [`relay-rust/`](relay-rust/).

It is implemented using [asynchronous I/O] (through [mio]). As a consequence, it is
essentially monothreaded, so there is no need for synchronization to handle packets.

_Gnirehtet_ also had a relay server written in Java, the original one. It has been
removed from this fork: every change had to be implemented and tested twice, and it did
not support IPv6. v2.6.2 is the last release which includes it. The reports in
[`docs/benchmarks`](docs/benchmarks) compare both.

[asynchronous I/O]: https://en.wikipedia.org/wiki/Asynchronous_I/O
[mio]: https://docs.rs/mio/1/mio/


### Command line

The relay server and the commands which control the devices are in the same program.
[`main.rs`][rust/main] parses the arguments and executes a command of the table in
[`commands.rs`][rust/commands]. The commands are implemented by:

- [`client_commands.rs`][rust/client-commands]: `install`, `uninstall`, `reinstall`, `start`,
  `stop`, `restart` and `tunnel`;
- [`run_commands.rs`][rust/run-commands]: the ones which wait for the devices, `run`, `autorun`
  and `autostart`;
- [`relay_command.rs`][rust/relay-command]: `relay` (also started by `run` and `autorun`);
- [`status_command.rs`](relay-rust/src/status_command.rs),
  [`journal_command.rs`](relay-rust/src/journal_command.rs) and
  [`install_adb.rs`](relay-rust/src/install_adb.rs): `status`, `journal` and `install-adb`.

They execute `adb` by [`adb_commands.rs`][rust/adb-commands]. It is searched by
[`adb.rs`][rust/adb] (the locations are listed in the [README](README.md#adb)).

The macros `print!`, `println!`, `eprint!` and `eprintln!` are the ones of
[`output.rs`][rust/output]: those of the standard library panic if the program which reads the
output is terminated (`gnirehtet status | head -1`). On Unix, the program is then killed by
`SIGPIPE`, like the others. This signal is only restored at this moment, because it must remain
ignored for the sockets of the relay server. On Windows, there is no convention: the exit code is
3, the one of the execution errors, because the output is not complete. There are two exceptions:
after _Ctrl+C_ during `run`, the VPN is stopped anyway, and `install-adb` finishes the
installation once it is confirmed.

[rust/main]: relay-rust/src/main.rs
[rust/commands]: relay-rust/src/commands.rs
[rust/client-commands]: relay-rust/src/client_commands.rs
[rust/run-commands]: relay-rust/src/run_commands.rs
[rust/relay-command]: relay-rust/src/relay_command.rs
[rust/adb-commands]: relay-rust/src/adb_commands.rs
[rust/output]: relay-rust/src/output.rs
[rust/adb]: relay-rust/src/adb.rs


#### Detection of the devices

`run`, `autorun` and `autostart` are notified when a device is connected
([`adb_monitor.rs`][rust/adb-monitor]): they connect to the adb server (on the port
`ANDROID_ADB_SERVER_PORT`, or 5037) and send the request `host:track-devices`. The adb
server then sends the list of devices whenever it changes.

If the connection is lost, the adb server is started again, and the devices are considered
as new ones, even if they are the same as before: the tunnels do not survive to a restart of
the adb server. There is always a delay before a new attempt, from 1 to 30 seconds
depending on the number of consecutive failures. A connection which is lost less than 5
seconds after the first answer is a failure too: for example, if two versions of adb are used at
the same time, each one kills the server started by the other one.

`autostart` then waits for the end of the boot of the device, and for its first unlock:
no application can be started before. If the same device is detected again in the meantime,
then its client is not started twice at the same time: it is started again afterwards
([`starting_devices.rs`][rust/starting-devices]).

The application only writes to the logs of the device why it could not start the VPN, so
`run`, `autorun` and `autostart` check that it is active 10 seconds after having started a
client, and print a warning if it is not.

[rust/adb-monitor]: relay-rust/src/adb_monitor.rs
[rust/starting-devices]: relay-rust/src/starting_devices.rs


#### Status as JSON

`gnirehtet status --json` prints a JSON object on the standard output (the logs are printed
on the standard error). It only contains ASCII characters. For example:

```json
{
  "schema": 1,
  "relay_type": "rust",
  "ok": false,
  "problems": [],
  "adb": {
    "found": true,
    "path": "/usr/bin/adb",
    "source": "path",
    "version": "1.0.41",
    "platform_tools_version": "36.0.2-14143358",
    "error": null
  },
  "relay": {
    "port": 31416,
    "listening": true
  },
  "required_apk_version_code": 15,
  "dns": {
    "source": "detected",
    "servers": [
      {
        "address": "192.168.0.1",
        "answers": true
      }
    ]
  },
  "ipv6": {
    "supported": true,
    "connectivity": false,
    "error": "Network is unreachable (os error 101)"
  },
  "devices": [
    {
      "serial": "0123456789abcdef",
      "name": "Samsung SM-G780G",
      "state": "device",
      "ok": true,
      "problems": [],
      "apk": {
        "installed": true,
        "version_code": 15,
        "compatible": true
      },
      "tunnel": {
        "present": true,
        "port": 31416
      },
      "vpn": {
        "active": true,
        "families": [
          "ipv4"
        ],
        "dns": [
          "192.168.0.1"
        ]
      }
    },
    {
      "serial": "emulator-5554",
      "name": null,
      "state": "offline",
      "ok": false,
      "problems": [
        {
          "id": "device_state",
          "message": "The state of the device is 'offline'",
          "hint": "unplug it and plug it back",
          "code": "device_offline",
          "args": []
        }
      ],
      "apk": null,
      "tunnel": null,
      "vpn": null
    }
  ]
}
```

All the fields are always present, possibly `null`:

| Field | Type | Description |
|---|---|---|
| `schema` | number | version of this format, see below |
| `relay_type` | string | always `rust` |
| `ok` | boolean | the relay server listens, there is at least one device, and all the reported ones are `ok` |
| `problems[]` | array | the checks which failed, except the ones about a device: `adb`, `device` (there is none), `relay`, `dns` (this one does not change `ok`) |
| `problems[].id` | string | identifier of the check |
| `problems[].message` | string | what is wrong |
| `problems[].hint` | string or null | how to fix it |
| `problems[].code` | string | what is wrong, more precisely than `id`, to translate the message and the hint: see below |
| `problems[].args` | array of strings | the values contained in the message, in the same order |
| `adb.found` | boolean | adb has been found |
| `adb.path` | string or null | path of adb |
| `adb.source` | string or null | how it has been found: `adb_variable`, `program_directory`, `path`, `android_home`, `android_sdk_root` or `default_sdk` |
| `adb.version` | string or null | version of adb (`null` if it could not be executed) |
| `adb.platform_tools_version` | string or null | version of the platform tools (`null` if it is not printed by this version of adb) |
| `adb.error` | string or null | why adb is not found or not usable |
| `relay.port` | number | the port given by `-p`, or the default one |
| `relay.listening` | boolean | something listens on this port of this computer |
| `required_apk_version_code` | number | version code of the application required by this relay server |
| `dns.source` | string | `detected` (the DNS servers of this computer), `option` (`-d`) or `default` (8.8.8.8, because they could not be detected) |
| `dns.servers[].address` | string | IP address |
| `dns.servers[].answers` | boolean | it answers to a query sent by this computer |
| `ipv6.supported` | boolean | this relay server supports IPv6 (always `true`) |
| `ipv6.connectivity` | boolean | this computer has IPv6 connectivity, so `-6` can be used |
| `ipv6.error` | string or null | why IPv6 is not available |
| `devices[]` | array | all the devices listed by adb, or only the one given by its serial |
| `devices[].serial` | string | serial of the device |
| `devices[].name` | string or null | manufacturer and model (`null` if they are not known). The name chosen by the user is not reported, because it often contains their own name |
| `devices[].state` | string | state reported by adb: `device` (usable), `unauthorized`, `offline`, `no permissions`... or `not_found` if the requested serial is not listed |
| `devices[].ok` | boolean | the application is compatible, the tunnel targets `relay.port` and the VPN is active |
| `devices[].problems[]` | array | same as `problems[]`, for this device: `device_state`, `device_answer`, `client`, `tunnel`, `vpn` |
| `devices[].apk` | object or null | the application |
| `devices[].apk.installed` | boolean | it is installed |
| `devices[].apk.version_code` | number or null | version code of the installed application |
| `devices[].apk.compatible` | boolean | this is the required version code |
| `devices[].tunnel` | object or null | the `adb reverse` tunnel |
| `devices[].tunnel.present` | boolean | it is set up |
| `devices[].tunnel.port` | number or null | port of this computer targeted by the tunnel |
| `devices[].vpn` | object or null | the VPN of the application |
| `devices[].vpn.active` | boolean | it is active |
| `devices[].vpn.families` | array of strings | IP versions redirected by the VPN: `ipv4`, `ipv6` |
| `devices[].vpn.dns` | array of strings or null | DNS servers used by the VPN (`null` if it is not active, or if they could not be read on this version of Android) |

`apk`, `tunnel` and `vpn` are `null` if the state of the device is not `device`, or if the
information could not be retrieved.

`schema` is incremented if a field is removed or if its meaning changes, but not if a field or
a possible value of `state`, `source`, `id` or `code` is added: ignore the unknown ones. The exit code is 0
if the report has been printed, whatever it contains (see the
[exit codes](README.md#exit-codes)).

The messages and the hints are in [`checks.rs`](relay-rust/src/checks.rs), used by the text and
JSON reports. They may be reworded, so never compare them. The codes do not change:

| `id` | `code` | `args` |
|---|---|---|
| `adb` | `adb_not_found` | |
| `adb` | `adb_variable_invalid` | the value of the environment variable `ADB` |
| `adb` | `adb_failed` | the error |
| `adb`, `device_answer` | `adb_timeout` | the number of seconds |
| `device` | `no_device` | |
| `device_state` | `device_unauthorized` | |
| `device_state` | `device_offline` | |
| `device_state` | `device_no_permissions` | |
| `device_state` | `device_not_found` | |
| `device_state` | `device_state` (any other state) | the state |
| `device_answer` | `device_no_answer` | |
| `client` | `client_not_installed` | |
| `client` | `client_version` | the version code of the installed application, the expected one |
| `tunnel` | `tunnel_missing` | |
| `tunnel` | `tunnel_port` | the port of the tunnel, the expected one |
| `relay` | `relay_not_listening` | the port |
| `vpn` | `vpn_inactive` | |
| `dns` | `dns_no_answer` | the address of the server |

They are also listed, with the number of their arguments, in
[`problem-codes.txt`](testdata/status/problem-codes.txt). A test of the relay checks that this
file is complete, and a test of the icon checks that it translates all of them.

`status` gives up after 10 seconds if adb does not answer to a command (`adb_timeout`): it kills
it, then continues with the other checks. The commands of the JSON report are executed at the
same time, so that these delays are not added. The other commands of `gnirehtet` wait for adb as
long as necessary.

The parsers are tested with outputs of real devices, and the reports are compared with the files
of [`testdata/status`](testdata).


#### Live statistics

With `--live-stats`, `run`, `autorun` and `relay` also print a line every second on the
standard output, for a program which displays the traffic. It is a flat JSON object, among
the logs (which never start with `{`):

```json
{"e":"stats","schema":1,"uptime_ms":61005,"down_bytes":5000000000,"down_packets":4210000,"up_bytes":93000000,"up_packets":1700000,"clients":1,"tcp_active":5,"udp_active":2}
```

| Key | Description |
|---|---|
| `uptime_ms` | time since the first line, from a clock which never goes back |
| `down_bytes`, `down_packets` | IP packets sent to the devices, including their headers and the retransmissions |
| `up_bytes`, `up_packets` | IP packets received from the devices |
| `clients`, `tcp_active`, `udp_active` | current number of clients, of TCP connections and of UDP ones |

The counters are totals since the start, for all the clients: to get a speed, divide the
difference between two lines by the one of `uptime_ms`. So a missing line does not matter. As
for the journal, a line never contains any address or name, and `schema` is only incremented if
a key is removed or if its meaning changes.

These are the counters of the usage journal ([`relay/stats.rs`](relay-rust/src/relay/stats.rs)),
which are always updated. They are read by a separate thread
([`live_stats.rs`](relay-rust/src/live_stats.rs)), so nothing is added to the relay loop. No cost
could be [measured](docs/benchmarks/ventana-2026-12-29.md) on an emulator.


#### Ignored devices

`autorun` and `autostart` accept `--ignore-devices FILE`, a text file containing one serial per
line. It is read again whenever a device is detected, and just before starting its client, so it
may be changed at any time without starting `autorun` again. A missing file is an empty one.
It only prevents the automatic start: `gnirehtet start` and `gnirehtet stop` still work on
these devices.


#### Check the options

`autorun --check-options`, with the same other options, only checks them: nothing is printed and the
exit code is 0 if they are valid, otherwise the error is printed as usual and the exit code
is 2. It neither executes `adb` nor listens on the port. The notification area icon uses it, so
that the rules are not duplicated.


#### Usage journal

If it is requested (by `--journal` or by the variable `GNIREHTET_JOURNAL`), the relay server
writes events and counters to a local file. The user documentation, including the
directories, is in the [README](README.md#usage-journal).

**The journal must never contain any address, port, host name, serial or user name.** To
guarantee it, the functions of [`journal.rs`][rust/journal] do not accept any text: an
event only contains numbers and constants. A test (`journal_content` in
[`tests/packets.rs`](relay-rust/tests/packets.rs)) checks the result.

There is one file per month (UTC), `journal-YYYY-MM.jsonl`. Every line is a flat JSON
object, ended by a line feed, for example:

```json
{"t":"2026-12-28T10:00:00Z","e":"start","schema":1,"version":"2.8.0","command":"run","ipv6":false,"os":"windows","arch":"x86_64"}
{"t":"2026-12-28T10:00:03Z","e":"client_connected","client":0}
{"t":"2026-12-28T10:30:00Z","e":"client_disconnected","client":0,"duration_s":1797}
{"t":"2026-12-28T10:30:01Z","e":"error","category":"tunnel"}
```

All the lines contain `t`, the time (UTC, RFC 3339), and `e`, the event:

| Event | Key | Description |
|---|---|---|
| `start` | | the relay server is about to start (first line of a session) |
| | `schema` | version of this format, see below |
| | `version` | version of gnirehtet |
| | `command` | `run`, `autorun` or `relay` |
| | `ipv6` | the user requested to redirect IPv6 by `-6` or `-r`, even if this computer does not support it (absent for `relay`, which does not know it) |
| | `os`, `arch` | system and architecture of the program |
| `stop` | | last line of a session, see below |
| | `reason` | `interrupted` (_Ctrl+C_) or `error` |
| | `duration_s` | duration of the session, in seconds |
| `client_connected` | `client` | number of the client: a new one is assigned to each connection of the application |
| `client_disconnected` | `client` | number of the client |
| | `duration_s` | how long it was connected, in seconds |
| `device_connected`, `device_disconnected` | `device` | number of the device, in the order of their first detection. Only written by `run` and `autorun`, for all the devices usable via adb (`run` only handles one of them). If the connection to the adb server is lost, all the devices are considered as disconnected |
| `error` | `category` | see below |
| `minute` | | counters, see below |

| Category of error | Description |
|---|---|
| `adb_not_found` | adb is not found |
| `adb_server` | the devices are not monitored anymore (only written for the first one of several consecutive failures) |
| `tunnel` | `run` could not set up the tunnel again |
| `start_client` | the client could not be installed or started (including its tunnel) |
| `vpn_inactive` | the VPN is not active 10 seconds after having started the client |
| `client_connection` | an error, and not a normal end, closed the connection to a client. On Windows, this is the case when the adb server is stopped |
| `client_data` | a client sent something which is not an IP packet |
| `relay` | the relay server failed |

The event `minute` is written every minute, unless none of the counters changed. The counters
are relative to the previous line:

| Key | Description |
|---|---|
| `down_bytes`, `down_packets` | IP packets sent to the clients (including the headers, and the retransmitted packets) |
| `up_bytes`, `up_packets` | IP packets received from the clients (including the headers) |
| `tcp_opened` | TCP connections established with their destination |
| `tcp_closed` | the same ones, once they are closed |
| `tcp_failed` | TCP connections which could not be established (they are not in `tcp_opened`) |
| `data_packets` | TCP packets containing data sent to the clients, including the retransmitted ones |
| `resent_fast` | data packets retransmitted because the client reported that they are missing |
| `resent_timeout` | data packets retransmitted because the client did not acknowledge anything for too long |
| `bad_checksum` | packets of the clients rejected because of their checksum |
| `ignored` | other packets of the clients which are malformed, not supported (for example, ICMPv6) or sent to a link-local address |
| `reassembled` | packets of the clients reassembled from their fragments |
| `pings` | echo requests relayed |
| `buffer_drops` | packets lost because the buffer of a client was full (the TCP data are never lost, they are deferred) |
| `clients` | clients connected at this time |
| `tcp_active`, `udp_active` | TCP and UDP connections at this time |

`schema` is incremented if a key is removed or if its meaning changes, but not if a key, an
event or a category is added: ignore the unknown ones.

The counters are global atomic variables ([`stats.rs`][rust/stats]), always incremented,
even if the journal is disabled. The relay server writes the journal in its event loop. On
any error, a warning is printed, and the journal is disabled until the end of the program.

`stop` and the counters of the last minute are written on _Ctrl+C_, when the program is
asked to terminate (`SIGTERM`, `SIGHUP`) and when the relay server fails. They are not if
the program is killed or if the computer is turned off; closing the window of the terminal on
Windows may be too fast for them too. Consequently, the end of a session may be missing, and
the last line may be truncated: the next session starts on a new line. If the port is not
available, then nothing is written, because another relay server may be using the same file. The
journal does not support several relay servers at the same time (on different ports):
use different directories.

The command `journal` ([`journal_report.rs`][rust/journal-report]) reads all the files.
It has no dependency to parse JSON: [`json.rs`][rust/json] only reads flat objects. The
invalid lines are ignored, but counted. If the end of a session is missing, then it ends at its
last event. A client disconnected after less than one second (`duration_s` is 0) is ignored:
`gnirehtet status` opens such a connection to check that the relay server is listening. A
reconnection is a `client_connected` which follows a `client_disconnected` in the same
session, whatever its reason is: a client stopped then started by the user is one of them.
With several devices, it is associated to the last disconnection.

`journal --json` prints the same values as one object:

| Field | Type | Description |
|---|---|---|
| `schema` | number | version of this format |
| `directory` | string | directory of the journal |
| `last_days` | number or null | value of `--days` |
| `invalid_lines` | number | lines ignored in all the files |
| `from`, `to` | string or null | period covered |
| `sessions` | number | executions of the relay server |
| `connected_s` | number | time with at least one client connected, in seconds |
| `reconnections` | number | |
| `median_gap_s`, `max_gap_s` | number or null | time between a disconnection and the next connection, in seconds |
| `down_bytes`, `up_bytes` | number | |
| `peak_down_bytes_per_s`, `peak_up_bytes_per_s` | number | maximum over one minute |
| `tcp_opened`, `tcp_failed`, `data_packets`, `resent_fast`, `resent_timeout`, `bad_checksum`, `buffer_drops` | number | same as in the event `minute` |
| `resent_packets` | number | `resent_fast` + `resent_timeout` |
| `resent_percent` | number | percentage of `data_packets` |
| `errors[]` | array | `category` and `count` |
| `days[]` | array | `date` (UTC), and the same fields as above from `from` to `errors[]`, for each day containing something |

[rust/journal]: relay-rust/src/journal.rs
[rust/stats]: relay-rust/src/relay/stats.rs
[rust/journal-report]: relay-rust/src/journal_report.rs
[rust/json]: relay-rust/src/json.rs


#### Installation of adb

`install-adb` ([`install_adb.rs`][rust/install-adb]) downloads the archive of the platform
tools published by Google for the current system, and only extracts adb, the files it
requires and its notices. They are written to the directory `platform-tools` next to the
program: this is where the program itself is, so the user knows about it and can remove it
easily, and it is one of the first locations searched.

The archive has no published checksum (this is always the latest version), so its
authenticity only relies on HTTPS. The checksum of each extracted file is verified, and
nothing is written to the destination if the archive is not the expected one. An archive
containing the same file several times is refused.

HTTPS is mandatory, even after a redirection. The option `--https-only` of `wget` does
not guarantee it, so the redirections are handled by the program in that case. The size of the
archive and of each extracted file is limited to 100 MB, and the duration of the download to 30
minutes.

The files are written to a temporary directory (`platform-tools.tmp*`, next to the program), deleted
at the end, even on error or on _Ctrl+C_. If the program has been killed, then it is deleted by the
next execution.

The download is delegated to `curl`, provided by Windows and macOS (or to `wget`, on the
Linux distributions which do not install `curl`), because an implementation of TLS would be far bigger than the rest of the
program. The archive is read by [`zip.rs`][rust/zip], and decompressed by `miniz_oxide`: there
is no common tool to extract a ZIP file on every system. All of this adds about 80 KB to the
executable.

For the tests, `GNIREHTET_TEST_ADB_URL` replaces the URL of the directory containing the
archives, so that nothing is downloaded from the Internet (an empty value is ignored). Do not use
it for anything else: it also allows HTTP. A warning is always printed in that case.

[rust/install-adb]: relay-rust/src/install_adb.rs
[rust/zip]: relay-rust/src/zip.rs


### Selector

There are different _socket channels_ registered to a unique _selector_:
 - one for the server socket, listening on port 31416;
 - one for each _client_, accepted by the server socket;
 - one for each _TCP connection_ to the network;
 - one for each _UDP connection_ to the network.

Initially, only the server socket _channel_ is registered.

Our own [`Selector`][rust/selector] class wraps the
[`Poll`][mio/Poll] from _mio_ to expose an API accepting event handlers instead
of low-level [tokens][mio/Token]. The _selector_ instance is created in
[`Relay`][rust/relay]. The _channels_ are called _"event sources"_ in _mio_; they are
simply the socket instances themselves ([`TcpListener`][mio/TcpListener],
[`TcpStream`][mio/TcpStream] and [`UdpSocket`][mio/UdpSocket]). A
[`Client`][rust/client] is created for every accepted _client_.

[mio/Poll]: https://docs.rs/mio/1/mio/struct.Poll.html
[mio/Token]: https://docs.rs/mio/1/mio/struct.Token.html
[mio/TcpListener]: https://docs.rs/mio/1/mio/net/struct.TcpListener.html
[mio/TcpStream]: https://docs.rs/mio/1/mio/net/struct.TcpStream.html
[mio/UdpSocket]: https://docs.rs/mio/1/mio/net/struct.UdpSocket.html
[rust/selector]: relay-rust/src/relay/selector.rs
[rust/relay]: relay-rust/src/relay/relay.rs
[rust/client]: relay-rust/src/relay/client.rs

![archi](assets/archi.png)

### Client

Each _client_ manages a TCP socket, used to transmit raw IP packets from and to
the _Gnirehtet_ Android client. Thus, these IP packets are encapsulated into TCP
(they are transmitted as the TCP payload).

When a client connects, the relay server assigns an integer id to it, which it
writes to the TCP socket. The client considers itself connected to the relay
server only once it has received this number. This allows to detect any
end-to-end connection issue immediately. For instance, a TCP _connect_ initiated
by a client succeeds whenever a port redirection is enabled (typically through
`adb reverse`), even if the relay server is not listening. In that case, the
first _read_ will fail.


The raw packets are sent one after the other, in both directions, without any
delimiter or additional header: the length of every packet is read from its IP
header. The packets of both IP versions may be interleaved, the version is stored
in the first 4 bits.

This is implemented by [`IpPacketBuffer`][rust/ip-packet-buffer]. If
the version or the length is invalid, then the start of the next packet is
unknown. In that case, the relay server disconnects the client, which connects
again a few seconds later. It does not search for the next valid header, because a
part of a payload may look like a header. If only the content of a packet is
malformed, then this packet is dropped.

[rust/ip-packet-buffer]: relay-rust/src/relay/ip\_packet\_buffer.rs

The packets to send to the device are stored in a buffer of about 1 MiB. The TCP data
may only use 64 KiB of it: they are always available, so they would fill the whole
buffer during a download, and every packet (including the DNS responses) would have to
wait for all of them. The remaining part is for the datagrams, which would be dropped
otherwise, and for the TCP control packets.


### Packets

A class representing an _IPv4 packet_ ([`Ipv4Packet`][rust/ipv4-packet]) provides a
structured view to read and write packet data, which is physically stored in the
buffers (the little squares on the schema). Since we handle one packet at a time
with asynchronous I/O, there is no need to copy or synchronize access to the
packets data: the packets just point to the buffer where they are stored.

[rust/ipv4-packet]: relay-rust/src/relay/ipv4\_packet.rs

Each packet contains an instance of _IPv4 headers_ and _transport headers_
(which might be _TCP_ or _UDP_ headers).

The borrowing rules prevent to share a mutable reference.
Therefore, _header data_ classes (`*HeaderData`) are used to store the fields,
and lifetime-bound views (`*Header<'a>` and `*HeaderMut<'a>`) reference both
the raw array and the _header data_:

 - [`ipv4_header`][rust/ipv4-header]:
   - data: `Ipv4HeaderData`
   - view: `Ipv4Header<'a>`
   - mutable view: `Ipv4HeaderMut<'a>`
 - [`ipv6_header`][rust/ipv6-header]:
   - data: `Ipv6HeaderData`
   - view: `Ipv6Header<'a>`
   - mutable view: `Ipv6HeaderMut<'a>`
 - [`tcp_header`][rust/tcp-header]:
   - data: `TcpHeaderData`
   - view: `TcpHeader<'a>`
   - mutable view: `TcpHeaderMut<'a>`
 - [`udp_header`][rust/udp-header]:
   - data: `UdpHeaderData`
   - view: `UdpHeader<'a>`
   - mutable view: `UdpHeaderMut<'a>`

In addition, we use [enums][rust-enums] for _transport headers_ to statically
dispatch calls to _UDP_ and _TCP_ header classes:

 - [`transport_header`][rust/transport-header]:
   - data: `TransportHeaderData`
   - view: `TransportHeader<'a>`
   - mutable view: `TransportHeaderMut<'a>`

In the same way, [`IpPacket`][rust/ip-packet] and [`IpHeader`][rust/ip-header]
are either an IPv4 or an IPv6 packet or header. The router and the connections only
use them, so they do not depend on the IP version.

[rust/ip-packet]: relay-rust/src/relay/ip\_packet.rs
[rust/ip-header]: relay-rust/src/relay/ip\_header.rs
[rust/ipv4-header]: relay-rust/src/relay/ipv4\_header.rs
[rust/ipv6-header]: relay-rust/src/relay/ipv6\_header.rs
[rust/tcp-header]: relay-rust/src/relay/tcp\_header.rs
[rust/udp-header]: relay-rust/src/relay/udp\_header.rs
[rust/transport-header]: relay-rust/src/relay/transport\_header.rs
[rust-enums]: https://doc.rust-lang.org/book/first-edition/enums.html


### Router

Each _client_ holds a _router_ ([`Router`][rust/router]), responsible for sending the
packets to the right _connection_, identified by these 5 properties available in
the IP and transport headers:

 - protocol
 - source address
 - source port
 - destination address
 - destination port

These identifiers are stored in a _connection id_
([`ConnectionId`][rust/connection]), used as a key to find or create the associated _connection_.

If a TCP connection to the destination cannot be opened, even if the error is
immediate (typically because there is no route), then the relay server replies
with a RST, so that the applications know it without waiting for a timeout. In
particular, they may fall back to the other IP version.

[rust/Router]: relay-rust/src/relay/router.rs
[rust/connection]: relay-rust/src/relay/connection.rs


### Connections

A _connection_ ([`Connection`][rust/connection]) is either a _TCP connection_
([`TcpConnection`][rust/tcp-connection]) or a _UDP connection_
([`UdpConnection`][rust/udp-connection]) to the requested destination. It
registers its own _channel_ to the _selector_.

[rust/connection]: relay-rust/src/relay/connection.rs
[rust/tcp-connection]: relay-rust/src/relay/tcp\_connection.rs
[rust/udp-connection]: relay-rust/src/relay/udp\_connection.rs

The connection is responsible for converting data from level 3 to level 5 for
device-to-network packets, and from level 5 to level 3 for network-to-device
packets. For _UDP connections_, it consists essentially in removing or
adding IP and transport headers. For _TCP connections_, however, it
requires to respond to the client according to the TCP protocol ([RFC 793]),
in such a way as to ensure a correct end-to-end communication.

[RFC 793]: https://tools.ietf.org/html/rfc793

A _packetizer_ ([`Packetizer`][rust/packetizer]) converts from level 5 to level 3 by
appending correct IP and transport headers.

[rust/packetizer]: relay-rust/src/relay/packetizer.rs


#### UDP connection

When the first packet for a specific UDP connection is received from the device,
a new `UdpConnection` is created. It keeps a copy of the IP and UDP headers
of this first packet, swapping the source and the destination, in order to use
them as headers for all response packets.

The relaying is simple for UDP: each packet received from one side must be sent
to the other side, without any splitting or merging (datagram boundaries must be
preserved for UDP).

Since UDP is not a connected protocol, a UDP connection is never "closed".
Therefore, the _selector_ wakes up once per minute (using a timeout) to clean
expired (in practice, unused for more than 2 minutes) UDP connections.


#### TCP connection

`TcpConnection` also keeps, as a reference, a copy of the IP and TCP headers
of the first packet received.

However, contrary to UDP, TCP must provide reliable delivery. In particular,
lost packets have to be retransmitted. Nonetheless, we can take advantage of the
two TCP we are proxifying, so that we can provide reliability by delegating the
retransmission mechanism to them, as long as **we do not lose packets from network
to device**.

Indeed, any packet written to a TCP channel is safe, since it will be managed by
the TCP implementation from the system. Losing a raw IP packet received from the
device is also safe: the device TCP implementation will follow the TCP protocol
to retransmit it. Therefore, **dropping packets from device to network does not
break the connection**.

On the other hand, once we retrieved a packet from a TCP channel from the
network, we are responsible for it.

As far as I know, there are only two possible causes of packet loss for which we
are responsible:

 1. When **our buffers are full**, we won't resize them indefinitely, so we have to
drop packets. Typically, this may happen if the data from the network is
received at a higher rate than that they can be sent to the device.

 2. When **a raw packet is considered invalid** by the device, it is rejected.
This may happen for example if the checksum is invalid or if the TCP sequence
number is [out-of-the-window][flow control].

[flow control]: https://en.wikipedia.org/wiki/Transmission_Control_Protocol#Flow_control

Therefore, we never retrieve a packet that we won't be able to store, we provide a
valid checksum and we respect the client TCP window.

However, this is not sufficient: the device may also drop valid packets, for example
if it receives too many of them in a burst. So the data are stored (in `SendBuffer`)
until the device acknowledges them, and [`Retransmission`][rust/retransmission] decides
what must be sent again:

 - The device reports the data received after a missing packet ([SACK]). The tunnel
   neither loses nor reorders the packets, so if some data have been received, then
   everything sent before and not received has been dropped by the device. Only
   that is sent again, without waiting for several duplicate ACKs.
 - If the device does not support SACK, the first missing packet is sent again after 3
   duplicate ACKs. Once it is acknowledged, if something sent before it is not, then the
   next packet is missing too: it is sent again, and so on (like [NewReno]).
 - If nothing is acknowledged for 500 ms (doubled on every consecutive timeout, up to
   8 seconds), everything not received is sent again (only the first missing packet
   without SACK).

Sending again data that the device already has must be avoided: it replies by duplicate
ACKs, which look like a new loss. There is no congestion control: the tunnel already
limits the throughput, and at most 1 MiB is in transit per connection.

[rust/retransmission]: relay-rust/src/relay/retransmission.rs
[SACK]: https://tools.ietf.org/html/rfc2018
[NewReno]: https://tools.ietf.org/html/rfc6582

The other packets may be lost too. If the device sends its SYN again, so is the SYN/ACK.
If some data sent by the device are missing, the relay server replies with duplicate
ACKs. If the window of the device is closed while some data are waiting, the relay
server probes it, at the same intervals as the retransmissions: the packet opening it
may have been lost.

The packets received from the device are verified: an altered one is ignored, as if it
were lost. A RST which is in the window but does not have the expected sequence number
is not trusted: the relay server replies with an ACK, and the device confirms the RST if
it closed the connection ([RFC 5961]).

[RFC 5961]: https://tools.ietf.org/html/rfc5961#section-3

To prevent retrieving a packet while our buffers are full, we indicate that we
are not interested in reading ([`interest`][mio/reregister]) the TCP channel when some
pending data remain to be written to the client buffer. Once some space becomes available, the client
then _pulls_ the available packets from the `TcpConnection`s, which are _packet
sources_ ([`PacketSource`][rust/packet-source]).

[mio/reregister]: https://docs.rs/mio/1/mio/struct.Registry.html#method.reregister
[rust/packet-source]: relay-rust/src/relay/packet\_source.rs

Each side of a connection is closed separately: if the client closes its side, the end
of the stream is forwarded to the server, which may still send its response.

A connection is removed once it is closed by both sides, or reset. If only one side
closes it, or if the client never acknowledges the SYN/ACK, then the relay server
could wait forever. Therefore, such a connection is reset if nothing is
received from the client for 2 hours and 4 minutes: it is a bit more than the default
interval between two keep-alive packets ([RFC 5382]). The established connections never
expire.

[RFC 5382]: https://tools.ietf.org/html/rfc5382#section-5


### Fragments and ping

A packet larger than the MTU of the VPN interface (16384 bytes) is fragmented by the
device. The [`Reassembler`][rust/reassembler] stores the fragments until the packet is
complete, then it is handled like any other one. The memory is bounded: at most 16
incomplete packets per client, for 30 seconds. The fragments which overlap are dropped,
with their packet ([RFC 5722]).

An unprivileged program may not send ICMP packets, but the systems allow it to send
echo requests. So [`ping.rs`][rust/ping] sends a new request to the actual destination,
and generates the reply for the device once it receives its own one:

 - on Windows, by `IcmpSendEcho()`;
 - on Linux and macOS, by an ICMP datagram socket. Some distributions (Debian, Ubuntu)
   do not allow it by default (see `net.ipv4.ping_group_range`): in that case, the
   command `ping` is executed, which adds a few milliseconds.

These calls are blocking, so every request has its own thread (at most 32 per client),
which wakes up the event loop once it is complete. The errors (for example, an
unreachable host) are not reported to the device: it only sees that there is no reply.
The TTL is not forwarded either, so `traceroute` does not work.

[rust/reassembler]: relay-rust/src/relay/reassembler.rs
[rust/ping]: relay-rust/src/relay/ping.rs
[RFC 5722]: https://tools.ietf.org/html/rfc5722


### IPv6

The client enables IPv6 only if it receives an IPv6 route, so the protocol between
the client and the relay server is the same as before, and nothing changes if IPv6
is not requested. The option `-6` adds `::/0` to the routes, unless this computer
has no route to the IPv6 Internet. This is checked by connecting a UDP socket, which
does not send anything (see [`ipv6.rs`][rust/ipv6]).

[rust/ipv6]: relay-rust/src/ipv6.rs

The differences with IPv4 are:

 - The length field does not include the header, so a packet may contain
   40 + 65535 = 65575 bytes: its length must not be stored on 16 bits, and every
   buffer containing packets must take it into account (`MAX_PACKET_LENGTH`).
 - The maximum segment size of TCP is the MTU minus 60 bytes, instead of 40.
 - The IP header has no checksum. The checksum of UDP, which is optional over IPv4
   (the relay server does not compute it), is mandatory.
 - `fd00::1` is mapped to `::1`, like `10.0.2.2` to `127.0.0.1`.

The scope is the same as for IPv4: TCP and UDP connections and `ping`, initiated by the
device, through the sockets of the computer. The following packets are dropped, and
logged at the debug level (`-v`):

 - the other protocols, in particular the other ICMPv6 packets, that the system
   regularly sends on the VPN interface;
 - the packets having an extension header, except the fragments;
 - the packets to multicast, link-local or unspecified addresses.


#### Origin of the IPv6 support

It reuses a part of [Gnirehtet Community Edition][ce] v2.7.1, by David MANZI, which
integrates the pull request [Genymobile/gnirehtet#609][pr609], by Jelson Rodrigues,
and a fix by André Stein. All of them are published under the same license. The
files keep their copyright notices.

| File | Original commits | Changes |
|---|---|---|
| `relay-rust/src/relay/ipv6_packet.rs` | `571244c`, `9ab3922` | almost none |
| `relay-rust/src/relay/ipv6_header.rs` | `571244c`, `9ab3922` | addresses as `Ipv6Addr` |
| `relay-rust/src/relay/ip_packet.rs` | `d6b3ce8`, `a67e6f1`, `9ab3922` | more methods, so that the callers do not depend on the version |
| `relay-rust/src/relay/ip_packet_buffer.rs` | `d6b3ce8`, `9ab3922` | invalid data are an error, instead of skipping bytes |
| checksums in `tcp_header.rs`, `udp_header.rs` and `transport_header.rs` | `571244c` | small adaptations |
| `relay-rust/src/relay/connection.rs`, `udp_connection.rs` | `a67e6f1` | only the idea and a few lines; `fd00::1` added |
| `app/…/IPPacketOutputStream.java` and its test | `72c456a`, `9ab3922` | invalid data are an error |
| `app/…/Forwarder.java`, `TestForwarder.java` | `3395fd8`, `c6e1b3e`, `5585623` | IPv6 packets forwarded only if IPv6 is enabled |
| `app/…/GnirehtetService.java`, `CIDR.java` | `3395fd8`, `ac8fe20` | no hard-coded IPv6 DNS server |

`3395fd8`, `72c456a`, `571244c`, `d6b3ce8` and `a67e6f1` are by Jelson Rodrigues,
`9ab3922`, `ac8fe20` and `5585623` by David MANZI, `c6e1b3e` by André Stein.

The packetizer, the TCP connections and the command line have been written again.
The Community Edition has two packetizers, and its TCP connections do not support
the retransmission of the lost packets; here, both IP versions share the same code.

[ce]: https://github.com/DavidMANZI-093/gnirehtet
[pr609]: https://github.com/Genymobile/gnirehtet/pull/609


## Notification area icon

The directory [`tray`](tray) contains a separate program, `gnirehtet-tray.exe`. **It never
handles the network, and does not check anything itself**: it executes `gnirehtet.exe`
(which must be in the same directory) and displays the result of
[`status --json`](#status-as-json). The relay server does not know it.

| File | Role |
|---|---|
| `machine.rs` | what to do and what to display, without executing anything nor reading the clock |
| `controller.rs` | thread executing what the machine decides |
| `supervisor.rs` | process executing `gnirehtet autorun`, see below |
| `cli.rs`, `status.rs`, `json.rs` | execution of the commands and report of `status --json` |
| `log_events.rs` | detection of the changes from the logs of `autorun` |
| `guide.rs` | current step of the setup guide, from the report of `status` |
| `journal.rs` | report of `journal --json` |
| `pages.rs` | current page of the window, what the user is writing, and the commands of the controls |
| `reason.rs` | why something does not work: it is converted to a text only to be displayed |
| `traffic.rs` | speeds and totals, from the [live statistics](#live-statistics) |
| `window_model.rs` | content of the window, as a list of items |
| `texts.rs` | all the texts, in English and Spanish |
| `settings.rs`, `ignored_devices.rs`, `autostart.rs` | settings, devices switched off, command started with the session |
| `notification_icon.rs` | how to add the icon to the notification area |
| `icon.rs`, `canvas.rs` | drawing of the icons, of the buttons and of the switches |
| `platform/` | what depends on the system: consoles, jobs, interruption |
| `windows_ui.rs`, `windows_ui/*.rs` | icon, menu, notifications, window, registry, language and time zone, only on Windows |

Everything except the last line is also compiled and tested on Linux, to make another user
interface possible.


### Stop properly

On _Ctrl+C_, `autorun` only writes the end of its journal: contrary to `run`, it does not
stop the clients. In addition, a program without any console cannot receive _Ctrl+C_. So
the program starts another instance of itself, the _supervisor_:

    gnirehtet-tray.exe  ->  gnirehtet-tray.exe --supervise  ->  gnirehtet.exe autorun

The options of `autorun` are [`--live-stats`](#live-statistics),
[`--ignore-devices`](#ignored-devices), and the ones of the [settings](#settings-of-the-icon),
which the supervisor reads when it starts.

Closing the standard input of the supervisor is the only way to stop it. It does not matter
whether the user chose _Disconnect_ or _Quit_, or whether the first process crashed or was
killed: the system closes the pipe in all the cases. Then, the supervisor:

 1. attaches itself to the (invisible) console of `gnirehtet.exe` and sends _Ctrl+Break_ to
    its process group. Unlike _Ctrl+C_, it can be sent to a single group, and `gnirehtet`
    handles it in the same way. If it is still running after 5 seconds, it is killed;
 2. executes `gnirehtet status --json`, then `gnirehtet stop -s SERIAL` for each device whose
    tunnel targets this relay server or whose VPN is active. If something still listens on
    the port, then this is another relay server: nothing is stopped;
 3. checks that the VPN is not active anymore, tries again if necessary, and reports a
    failure.

It does the same if `autorun` fails. A lock file prevents a new supervisor from starting
before the end of the previous one, which would stop the new clients.

`gnirehtet.exe` belongs to a _job_, so Windows kills it if the supervisor is killed. The adb
server does not (`JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK`), because other programs may use it.

What is not covered: the VPN of a device stays active if the device is unplugged, if both
processes are killed (for example, by `taskkill /IM gnirehtet-tray.exe /F`), or if the
computer is turned off abruptly. If only the supervisor is killed, `gnirehtet` is started
again a few seconds later. At the end of the session, Windows only gives 5 seconds to the
programs, and may refuse to execute new ones, so this is only a best effort.


### Window

`window_model.rs` converts the state to a list of items (text, button, switch...), each one
having a key. `window.rs` compares it with the previous one, and only creates, changes or
deletes the controls which differ. It knows neither the devices nor the problems.

The controls are the standard ones (`STATIC`, `BUTTON` and `EDIT`), so that the keyboard and the screen
readers can use them. The buttons and the switches are drawn by the program. The window is drawn
in memory first (`WS_EX_COMPOSITED`), to avoid flickering when the speeds change. It follows the
scale of its screen, the light or dark mode of the applications and the high contrast. If it is
higher than the screen, then it scrolls.

The window is updated every second while it is connected, so nothing must be read from the
registry at this time. The theme is only read when Windows announces a change, and _Start with
Windows_ when the window is opened or activated (it may have been changed elsewhere) and when it is
changed by the program.

If `adb` does not work, the list of the devices in the report of `status` is empty, but this does not mean
that no device is connected: the window displays that they cannot be checked.

The speeds are always received while it is connected, because the totals are necessary as soon
as the window is opened. If the window is closed, they are not displayed.

The problems which are expected are hidden: the ones that _Connect_ fixes while it is
disconnected, the ones of a device during the 20 seconds necessary to connect it, and the ones of
the devices which are switched off.


### Icon after a restart of the taskbar

When Windows announces a new taskbar (message `TaskbarCreated`), the icon must be added again. But
it may still exist, for example if only the scale of the screen changed. In that case, adding it always
fails. So `notification_icon.rs` first tries to modify it, then to add it, and the program only tries
again 2 seconds later if both fail.


### Setup guide

The guide never asks the user whether a step is done: `guide.rs` finds the first condition which is
not met in the report of `status --json`, for the device which is the most advanced. While
the guide is displayed and not finished, the status is checked every 4 seconds: some changes, like
the authorization of the computer, do not always cause an event. It is displayed when the program
starts, until a device has been connected once (`guide-done` in the settings).

To install `adb`, the program executes `gnirehtet install-adb`, displays all what it prints
until its question, and only writes `y` to its standard input if the user clicks the button which
accepts. If the user cancels, the input is closed, which is a refusal.

The names of the menus of the phones come from these pages. When a page could not be read, or when
the names depend on the version, the text of the guide is deliberately less precise:

| Phones | Source |
|---|---|
| Google Pixel, others | [Configure on-device developer options](https://developer.android.com/studio/debug/dev-options), and the resources of the Android 15 emulator for the names in Spanish |
| Samsung | the same page, [Developer options](https://www.samsung.com/ca/support/mobile-devices/galaxy-phone-developer-options/) and [Auto Blocker](https://www.samsung.com/us/support/answer/ANS10003636/) |
| Xiaomi | [How to enable the developer options](https://www.mi.com/global/support/article/KA-06515/), only read through a search engine. The option which allows to install by USB is only described by users |

The names in Spanish have not been checked on the phones of Samsung and Xiaomi.

There is no equivalent in a terminal (like a command `gnirehtet setup`): `gnirehtet status` already
tells what is missing and how to fix it, and the relay server does not share any code with this
program, so the steps would have been written twice.


### Settings of the icon

`settings.txt`, in the directory of the settings, contains one `key=value` per line:

| Key | Default | Value |
|---|---|---|
| `connect` | `false` | the user left it connected |
| `reconnect` | `true` | connect when the program starts if `connect` is `true` |
| `guide-done` | `false` | a device has been connected once |
| `language` | `auto` | `auto` (the one of Windows), `en` or `es` |
| `ipv6` | `false` | pass `--ipv6` |
| `journal` | `true` | pass `--journal` |
| `dns`, `port`, `routes` | absent | values of `-d`, `-p` and `-r` |

The first version of the file only contained `connect`: the other keys have their default value,
except that the guide is considered as done if `connect` is `true`. The unknown lines are kept.

The first group of settings of the window is used immediately. The options of the connection are
only saved by a button, after having been accepted by
[`autorun --check-options`](#check-the-options), whose error is displayed as is. If it is connected
and if they are different, then the user chooses between saving and reconnecting, saving for the next
connection, or cancelling. Until the next connection, the previous options are still used to
check and stop the current one.


### Languages of the icon

Each line of the table of `texts.rs` contains a text in all the languages, so a missing one
does not compile. A test checks that the values to insert (`{0}`, `{1}`...) are the same, and that
no text has been left untranslated. The state of the program contains reasons instead of texts (see
`reason.rs`), so another language is used as soon as it is chosen.

`gnirehtet` itself is not translated, but the icon translates the problems and the hints of `status
--json`. The translations are in the table `PROBLEMS` of `texts.rs`, found by the
[`code`](#status-as-json) of the problem, with its `args`: the English text is never compared. In
English, the original texts are displayed. If the `code` is not known (`gnirehtet` is more recent
than the icon), then the program displays its own summary, found by the `id`, then the original
message, introduced as such.

The two programs do not share any code, so the possible codes are listed in
[`problem-codes.txt`](testdata/status/problem-codes.txt). To add a problem to `checks.rs`, add
it to this file and to `PROBLEMS`: otherwise, the tests of one of them fail.

The other messages of `gnirehtet` are displayed as is, introduced by a text of the program: the
errors of the logs and of the commands, the validation of the options, the conditions and the errors of
`install-adb`, why IPv6 is not available, and the details of the errors of adb.

The days of the usage journal are in UTC, and their statistics cannot be split. So the window
displays when each one started and ended in local time, instead of its date.


### Devices switched off

Their serials are written to `ignored-devices.txt`, in the directory of the settings, which is
given to `autorun` by [`--ignore-devices`](#ignored-devices). To switch off a device, the program
writes the file, _then_ executes `gnirehtet stop -s SERIAL`, so `autorun` cannot start it
again. As it may have been starting it at the same time, the device is stopped again if its VPN is
still active at the next checks, during one minute. Later, the VPN has been started by something
else: this is displayed, but it is not stopped.

To switch it on, it writes the file, then executes `gnirehtet start -s SERIAL`. While it is
disconnected, it only writes the file.


### Check the status

`gnirehtet status --json` takes about 3 seconds with a phone. It executes several commands on
it, and opens a connection to the relay server, which writes two lines (150 bytes) to the
[usage journal](#usage-journal). Therefore, it is not executed at a short fixed interval, but:

 - 2 seconds after an event: a client connected or disconnected, a message about a device
   printed by `autorun`, a USB device plugged or unplugged (`WM_DEVICECHANGE`);
 - when the menu or the window is opened, if the last report is older than 10 seconds;
 - otherwise after 10, 20, 40, 80, 160, then every 300 seconds, as long as nothing changes.
   This is about 2 KB per hour in the journal, which grows by about 25 KB per hour of use;
 - every 4 seconds while the user follows the [setup guide](#setup-guide);
 - never if it is disconnected, unless the window is open, because it displays the devices.

The logs are only used to know _when_ to execute it, and to display the last error: if their
format changes, a change is just detected later. The connections of `status` itself are
ignored, as in the journal (they are shorter than one second). The logs contain the
addresses of the connections, so they are never stored.

If `autorun` fails (for example, if the port is not available), it is started again after 5
seconds, then less and less often, up to every 2 minutes.


### Dependencies

The user interface directly calls Win32, with [`windows-sys`][windows-sys]. For the icon, the main
alternative was the crate [`tray-icon`][tray-icon]:

| | `windows-sys` | `tray-icon` 0.29 |
|---|---|---|
| Crates on Windows | 2, already used by the relay server | about 15 |
| Crates on Linux | - | about 90, and the libraries of GTK |
| Size | the whole program was 0.6 MB before the window | adds about 0.2 MB to an empty program |
| License | MIT or Apache 2.0 | MIT or Apache 2.0 |
| Code to maintain | about 700 lines for the icon and the registry | less, but the messages of Windows (end of session, USB devices), the notifications and the registry still require Win32 |

The size does not matter, but `tray-icon` would not avoid the specific code and would add many
dependencies to update. It remains a good candidate for a version for Linux or macOS.

For the window, the alternatives were [`eframe`][egui] (egui), a toolkit written in Rust, and
[`native-windows-gui`][nwg], which wraps the controls of Windows:

| | `windows-sys` | `eframe` 0.38 | `native-windows-gui` 1.0 |
|---|---|---|---|
| Size of the whole program | 0.8 MB (+0.2 MB), and 1.0 MB with the guide, the settings and the journal | 13.6 MB for a window with a text and a check box | not measured |
| Crates on Windows | 2, no new one | 175 | 12 |
| License | MIT or Apache 2.0 | MIT or Apache 2.0 | MIT |
| Code to maintain | about 1200 lines in `window.rs` | less | less, but the switches would still have to be drawn |
| Other systems | no | yes | no |

`eframe` would be a better choice for a complex interface, or for several systems, but it is out of
proportion for one small window: the program would be 16 times bigger, with 175 crates to
update. The content of the window does not depend on Win32, so this can be changed later.

[windows-sys]: https://github.com/microsoft/windows-rs
[tray-icon]: https://github.com/tauri-apps/tray-icon
[egui]: https://github.com/emilk/egui
[nwg]: https://github.com/gabdube/native-windows-gui


### Test the icon

    cd tray
    cargo test

[`tests/supervisor.rs`](tray/tests/supervisor.rs) executes the real program, without its icon,
with a [fake `gnirehtet`](tray/examples/fake-gnirehtet.rs). To try the program without changing
your settings, set `GNIREHTET_TRAY_DIR` to another directory. The archives of the
releases contain a build which does not depend on the C runtime DLLs:

    RUSTFLAGS="-C target-feature=+crt-static" cargo build --release


## Hack

For more details, go read the code!

If you find a bug, or have an awesome idea to implement, please discuss and
contribute ;-)
