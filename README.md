# Gnirehtet (v2.6.2)

> **This repository is a fork of [Genymobile/gnirehtet].**
>
> _Gnirehtet_ was created by [Romain Vimont] at [Genymobile]: the tool, its
> design and its code are their work, and all the credit goes to them. Thank you
> very much for creating it and for sharing it as free software!
>
> In this fork, I am only trying to improve the tool a little (keeping it
> building and working with recent versions of Android, Java and Rust). The
> changes are listed in the [commit history], and the project remains under the
> same [Apache 2.0 license](LICENSE).
>
> The archives in the [Download](#download) section below are the releases of
> this fork (v2.6.2). The official releases of the original project (v2.5.1) are
> available [on its own releases page][upstream-releases].

[Genymobile/gnirehtet]: https://github.com/Genymobile/gnirehtet
[Romain Vimont]: https://github.com/rom1v
[Genymobile]: https://github.com/Genymobile
[commit history]: https://github.com/coderalexis/gnirehtet/commits/master
[upstream-releases]: https://github.com/Genymobile/gnirehtet/releases

This project provides **reverse tethering** over `adb` for Android: it
allows devices to use the internet connection of the computer they are plugged
on. It does not require any _root_ access (neither on the device nor on the
computer). It works on _GNU/Linux_, _Windows_ and _Mac OS_.

It relays [TCP] and [UDP] traffic over [IPv4] and, with the Rust version, over
[IPv6] (on demand, see [IPv6](#ipv6)).

[TCP]: https://en.wikipedia.org/wiki/Transmission_Control_Protocol
[UDP]: https://fr.wikipedia.org/wiki/User_Datagram_Protocol
[IPv4]: https://en.wikipedia.org/wiki/IPv4
[IPv6]: https://en.wikipedia.org/wiki/IPv6

_**The original project is not actively maintained anymore, only major blockers
(like build issues) are fixed. This fork is a personal, best-effort attempt to
keep it working; it comes without any guarantee.**_


## Flavors

Two implementations of _Gnirehtet_ are available:
 - one in **Java**;
 - one in **Rust**.


### Which one to choose?

Use the **Rust** implementation. The native binary consumes less CPU and memory,
and does not require a _Java_ runtime environment. It is also the only one which
supports [IPv6](#ipv6).

The relay server of _Gnirehtet_ was initially only implemented in Java. As a
benefit, the same "binary" runs on every platform having _Java 21_ runtime
installed. It is still maintained to provide a working alternative in case of
problems with the Rust version.


## Requirements

The Android application requires at least API 21 (Android 5.0). It targets
Android 14 (API 34), and this fork has been tested on Android 15.

The _Rust_ version does not require anything else on your computer.

For the _Java_ version only, _Java 21_ or later (JRE) is required on your
computer (the official v2.5.1 release only required _Java 8_). On Debian-based
distros, install a package like `openjdk-21-jre`.

To build the project from sources, you need a JDK 21 or later, the Android SDK
and, for the Rust version, a recent stable Rust toolchain (see
[Build this fork](#build-this-fork)).

### adb

You need a recent version of [adb] (where `adb reverse` is implemented, it
works with 1.0.36).

It is available in the [Android SDK platform tools][platform-tools].

On Debian-based distros, you can alternatively install the package
`android-tools-adb`.

If you need `adb` only for this application, _gnirehtet_ can download it for you
(on Windows, on MacOS and on Linux x86-64):

    ./gnirehtet install-adb

It is never downloaded automatically. This command displays the URL (the
[platform-tools] published by Google), the license, the files and the directory
where they will be installed (`platform-tools`, next to _gnirehtet_), then asks for a
confirmation. In scripts, add `--yes`: this implies that you accept the license.

To do it manually on Windows, download the [platform-tools][platform-tools-windows]
and extract the following files to the _gnirehtet_ directory:
 - `adb.exe`
 - `AdbWinApi.dll`
 - `AdbWinUsbApi.dll`

_Gnirehtet_ uses the first `adb` found in these locations:

 1. the environment variable `ADB`: the path of the executable, or a simple name which
    is only searched in `PATH` (use `./name` for the current directory). If it is
    defined but invalid, this is an error;
 2. the directory of _gnirehtet_, and its subdirectory `platform-tools`;
 3. the directories of `PATH`;
 4. the subdirectory `platform-tools` of `ANDROID_HOME`, then of `ANDROID_SDK_ROOT`;
 5. the default directory of the Android SDK: `%LOCALAPPDATA%\Android\Sdk` on
    Windows, `~/Library/Android/sdk` on MacOS, `~/Android/Sdk` on Linux.

`./gnirehtet status --json` indicates which one is used.

Make sure you [enabled adb debugging][enable-adb] on your device(s).

[adb]: https://developer.android.com/studio/command-line/adb.html
[enable-adb]: https://developer.android.com/studio/command-line/adb.html#Enabling
[platform-tools]: https://developer.android.com/studio/releases/platform-tools.html
[platform-tools-windows]: https://dl.google.com/android/repository/platform-tools-latest-windows.zip


## Get the app

### Download

Download the [latest release][latest] of this fork in the flavor you want.

_The source code contains changes which are not released yet (retransmission of
lost packets, `status` command, automatic DNS servers, IPv6, `install-adb`...). To
use them, [build the project from sources](#build-this-fork)._

[latest]: https://github.com/coderalexis/gnirehtet/releases/latest

If the official application is already installed on your device, uninstall it
first (`./gnirehtet uninstall`, or
`adb uninstall com.genymobile.gnirehtet`): the application of this fork is not
signed with the same key, so it cannot replace it. Note that it is signed with
a development key, not with a dedicated release key.

The next releases will be signed with a dedicated release key. For the same
reason, you will have to uninstall the application of v2.6.2 (or older) once.

Do not mix the relay server of an official release with the application of
this fork (or the reverse): the relay server reinstalls the application version
it expects.

The official releases of the original project (v2.5.1, and an old MacOS build)
are still available [on its own releases page][upstream-releases].


#### Which archive?

| Computer | v2.6.2 | Next releases |
|---|---|---|
| Windows (x86-64) | `gnirehtet-rust-win64` | `gnirehtet-rust-win64` |
| Windows (ARM64) | - | `gnirehtet-rust-win-arm64` |
| Linux (x86-64) | `gnirehtet-rust-linux64` | `gnirehtet-rust-linux64` |
| Linux (ARM64) | - | `gnirehtet-rust-linux-arm64` |
| MacOS (Apple Silicon) | `gnirehtet-rust-macos-arm64` | `gnirehtet-rust-macos-arm64` (if available) |
| MacOS (Intel) | - | `gnirehtet-rust-macos-x86_64` (if available) |
| Any other one, with _Java 21_ | `gnirehtet-java` | `gnirehtet-java` |

If there is no archive for your computer yet, use the _Java_ version or
[build the project from sources](#build-this-fork).

Each archive contains both the relay server and the application (and, from the next
releases, the license), and the release also contains the SHA-256 of all the archives. To check a downloaded file:

    sha256sum gnirehtet-rust-linux64-v2.6.2.zip      # Linux
    shasum -a 256 gnirehtet-rust-macos-arm64-v2.6.2.zip      # MacOS
    Get-FileHash gnirehtet-rust-win64-v2.6.2.zip     # Windows (PowerShell)


#### Google Play Protect

When the application is installed, _Google Play Protect_ may display a warning on
the device, or ask to scan the application. This is expected: it is not
installed from the Play Store, and it requests the permission to create a VPN (which is
how it redirects the traffic to your computer).

If you downloaded it from the releases of this repository (check the SHA-256 above)
or built it yourself, choose to install it anyway (it may be hidden behind _More
details_), or to keep it if the warning appears later. The exact words depend on the
device. There is no need to disable Play Protect. If the application comes from
anywhere else, do not install it.


#### Rust

 - **Linux:** [`gnirehtet-rust-linux64-v2.6.2.zip`][direct-rust-linux64]  
   (SHA-256: _a60943b22c5a44ed96b1e4e2b4881f1ee96cba1c4c248830cd838d1651560d87_)
 - **Windows:** [`gnirehtet-rust-win64-v2.6.2.zip`][direct-rust-win64]  
   (SHA-256: _693666d7e377a124beb5278f982e763b6a04fe23281b682cb288935ff02d1efb_)
 - **MacOS (Apple Silicon):**
   [`gnirehtet-rust-macos-arm64-v2.6.2.zip`][direct-rust-macos-arm64]  
   (SHA-256: _a78a511a3d3b56c0231bbaac00cc29905545a34621b349d90aba1ee4899e5b34_)

[direct-rust-linux64]: https://github.com/coderalexis/gnirehtet/releases/download/v2.6.2/gnirehtet-rust-linux64-v2.6.2.zip
[direct-rust-win64]: https://github.com/coderalexis/gnirehtet/releases/download/v2.6.2/gnirehtet-rust-win64-v2.6.2.zip
[direct-rust-macos-arm64]: https://github.com/coderalexis/gnirehtet/releases/download/v2.6.2/gnirehtet-rust-macos-arm64-v2.6.2.zip

Then extract it.

The Linux and MacOS archives contain:
 - `gnirehtet.apk`
 - `gnirehtet`

The Windows archive contains:
 - `gnirehtet.apk`
 - `gnirehtet.exe`
 - `gnirehtet-run.cmd`

##### MacOS

This fork is developed and tested on Windows only: **nothing is tested on
MacOS**. If something does not work, please report it.

The MacOS binary above is built for Apple Silicon (arm64) by GitHub, and it has
never been run on a real Mac. Since it is not signed by an identified
developer, MacOS refuses to open a downloaded copy until its quarantine
attribute is removed:

    xattr -d com.apple.quarantine gnirehtet

On an Intel Mac (the next releases may contain a binary for it, depending on the
availability of the GitHub runners), or if this binary does not work, there are two
alternatives:

 - use the _Java_ version (it only requires Java 21 or later, for instance
   `brew install openjdk@21`);
 - build the Rust version on your Mac (`brew install rust`), then copy
   `gnirehtet.apk` from one of the archives above next to the binary:

       cd relay-rust
       cargo build --release
       # the binary is target/release/gnirehtet

You also need `adb` (`brew install android-platform-tools`).


#### Java

 - **All platforms:** [`gnirehtet-java-v2.6.2.zip`][direct-java]  
   (SHA-256: _8cfd3494b34ac3cb6c16ef9533329a0be37e5a5ea35974cab1877287f09328f8_)

[direct-java]: https://github.com/coderalexis/gnirehtet/releases/download/v2.6.2/gnirehtet-java-v2.6.2.zip

It requires _Java 21_ or later.

Then extract it. The archive contains:
 - `gnirehtet.apk`
 - `gnirehtet.jar`
 - `gnirehtet`
 - `gnirehtet.cmd`
 - `gnirehtet-run.cmd`


### Build this fork

Instead of downloading a release, you can build the project from sources. With a
JDK 21+, the Android SDK and Rust installed:

    ./gradlew debugRust    # Android application + Rust relay server
    ./gradlew debugJava    # Android application + Java relay server

Then copy the application next to the relay server, with the name
`gnirehtet.apk`:

 - the Android application is generated in
   `app/build/outputs/apk/debug/gnirehtet-debug.apk`;
 - the Rust relay server is generated in `relay-rust/target/debug/gnirehtet`
   (`gnirehtet.exe` on Windows);
 - the Java relay server is generated in `relay-java/build/libs/gnirehtet.jar`
   (the scripts to run it are in `relay-java/scripts/`).

See [DEVELOP.md](DEVELOP.md) for more details (release builds, signing…).

An application built on another computer is not signed with the same key as the
one of the releases: uninstall the installed application first
(`./gnirehtet uninstall`).


### Homebrew

If you use [Homebrew](https://brew.sh/), getting up and running is very quick.
To install the Rust version of the original project (not this fork):

```
brew install gnirehtet
```


## Run (simple)

_Note: On Windows, replace `./gnirehtet` by `gnirehtet` in the following
commands._

The application has no UI, and is intended to be controlled from the computer
only.

If you want to activate reverse tethering for exactly one device, just execute:

    ./gnirehtet run

Reverse tethering remains active until you press _Ctrl+C_.

On Windows, for convenience, you can double-click on `gnirehtet-run.cmd`
instead (it just executes `gnirehtet run`, without requiring to open a
terminal).

The very first start should open a popup to request permission:

![request](assets/request.jpg)

On Android 13 and later, the device first asks whether _Gnirehtet_ may send
notifications:

![notifications](assets/notifications.png)

This permission is only used to show the notification which indicates that
reverse tethering is active (and provides a button to stop it): if you deny it,
reverse tethering works anyway.

A "key" logo appears in the status bar whenever _Gnirehtet_ is active:

![key](assets/key.png)

Alternatively, you can enable reverse tethering for all connected devices
(present and future) by calling:

    ./gnirehtet autorun

It handles each device independently: it sets up its connection again if it is
unplugged and plugged back, or if `adb` is restarted. If a device is restarted, then
it waits until you unlock it.


## Run

You can execute the actions separately.

Start the relay server and keep it open:

    ./gnirehtet relay

Install the `apk` on your Android device:

    ./gnirehtet install

In another terminal, for each client, execute:

    ./gnirehtet start

To stop a client:

    ./gnirehtet stop

To reset the tunnel (useful to get the connection back when a device is
unplugged and plugged back while gnirehtet is active):

    ./gnirehtet tunnel

With `gnirehtet run` and `gnirehtet autorun`, this is done automatically.

If something does not work, check every link of the chain (device, client,
tunnel, relay server, VPN, DNS servers):

    ./gnirehtet status

It reports what is wrong, and how to fix it. For more details about what
happens, add `-v` (or `-vv`) to any command to print debug logs.

To use the result in a program, call `./gnirehtet status --json`. It reports the
state of all the devices, in a [documented format](DEVELOP.md#status-as-json).

By default, the device uses the DNS servers of the computer (or `8.8.8.8` if
they cannot be detected). To use other ones:

    ./gnirehtet run -d 1.1.1.1,8.8.8.8

They must be IP addresses, separated by commas (without spaces). To use a DNS server
running on the computer, pass `10.0.2.2`.

For advanced options, call `./gnirehtet` without arguments to get more details.


### Several devices

If `adb devices` outputs more than one device, then select one by its serial with
`-s` (or without: `./gnirehtet start 0123456789abcdef`):

    ./gnirehtet start -s 0123456789abcdef

This does not change anything on the other devices. `run` always handles a single
device: without any serial, it fails if there are several ones.

A single relay server handles all the devices. To reverse tether several ones, either
execute `./gnirehtet autorun`, or start the relay server once, then start each client:

    ./gnirehtet relay
    ./gnirehtet start -s 0123456789abcdef      # in another terminal
    ./gnirehtet start -s emulator-5554

Several relay servers may also be executed at the same time, but on different ports,
for example `./gnirehtet run -s 0123456789abcdef` and
`./gnirehtet run -s emulator-5554 -p 31417`.


### Exit codes

| Exit code | Meaning |
|---|---|
| 0 | success (also after _Ctrl+C_ during `run`, with the Rust version) |
| 1 | the command does not exist |
| 2 | the arguments are invalid |
| 3 | the execution failed (`adb` is not found or fails, the port is not available, `install-adb` is cancelled...), or an unexpected error occurred |

`status` and `status --json` return 0 whenever they have printed their report, even
if something does not work: read the report to know it.

These codes are the same for the Rust and Java versions (in the releases up to v2.6.2, the
Java version returns 0 instead of 1 or 2, and 1 instead of 3).


### IPv6

By default, only the IPv4 traffic of the device is redirected. To also redirect
its IPv6 traffic, add `-6` (or `--ipv6`) to `run`, `autorun`, `start`,
`autostart` or `restart`:

    ./gnirehtet run -6

This requires:
 - the **Rust** version of _Gnirehtet_ (the Java version only supports IPv4, so it
   reports an error);
 - **IPv6 connectivity on the computer** (with a global address: a unique local
   one, `fd…`, is not sufficient). Otherwise, the applications of the
   device would try to use IPv6 and wait for timeouts, so an error is printed,
   and only the IPv4 traffic is redirected. `./gnirehtet status` indicates
   whether the computer has IPv6 connectivity.

`-6` redirects everything: it adds the route `::/0` to the ones sent to the
device. To redirect only some IPv6 networks, use `-r` instead (it replaces the
default route, so repeat it to keep the IPv4 traffic). This does not require any
IPv6 connectivity:

    ./gnirehtet run -r 0.0.0.0/0,2001:db8::/32

In the same way as `10.0.2.2`, the address `fd00::1` is mapped to the computer:
the device can access a server listening on `[::1]:8080` on the computer at
`[fd00::1]:8080`, with `-6` or with the route `fd00::/64`.

IPv6 DNS servers may be passed by `-d`, but they are only used if there is an
IPv6 route to them. They are not necessary: the IPv4 ones resolve IPv6 addresses
too.

What works is the same as for IPv4: TCP and UDP connections initiated by the
device, without any public address on the device (it has the private address
`fd00::2`). In particular, the following packets are dropped (they are logged
with `-v`):
 - ICMPv6 (so `ping` does not work, as with IPv4);
 - fragmented packets, and any packet having an extension header;
 - packets to multicast and link-local addresses.

The computer cannot initiate a connection to the device.


## Run manually

The `gnirehtet` program exposes a simple command-line interface that executes
lower-level commands. You can call them manually instead.

To start the relay server:

    ./gnirehtet relay

To install the apk:

    adb install -r gnirehtet.apk

To start a client:

    adb reverse localabstract:gnirehtet tcp:31416
    adb shell am start -a com.genymobile.gnirehtet.START \
        -n com.genymobile.gnirehtet/.GnirehtetActivity

To stop a client:

    adb shell am start -a com.genymobile.gnirehtet.STOP \
        -n com.genymobile.gnirehtet/.GnirehtetActivity


## Environment variables

`ADB` defines a custom path to the `adb` executable (see [where it is searched
otherwise](#adb)):

```bash
ADB=/path/to/my/adb ./gnirehtet run
```

`GNIREHTET_APK` defines a custom path to `gnirehtet.apk`:

```bash
GNIREHTET_APK=/usr/share/gnirehtet/gnirehtet.apk ./gnirehtet run
```


## Why _gnirehtet_?

    rev <<< tethering

(in _Bash_)


## Developers

Read the [developers page].

[developers page]: DEVELOP.md


## Credits

_Gnirehtet_ was created by [Romain Vimont] at [Genymobile].

The support of IPv6 reuses the work of several people, published under the same
license:
 - the pull request [Genymobile/gnirehtet#609], by Jelson Rodrigues;
 - [Gnirehtet Community Edition][community-edition] (v2.7.1), by David MANZI, who
   integrated and completed it;
 - a fix of the buffer used by the Android application to read from the tunnel, by
   André Stein, also in the Community Edition.

The [developers page](DEVELOP.md#origin-of-the-ipv6-support) lists what comes from
each of them.

[Genymobile/gnirehtet#609]: https://github.com/Genymobile/gnirehtet/pull/609
[community-edition]: https://github.com/DavidMANZI-093/gnirehtet


## Licence

    Copyright (C) 2017 Genymobile

    Licensed under the Apache License, Version 2.0 (the "License");
    you may not use this file except in compliance with the License.
    You may obtain a copy of the License at

        http://www.apache.org/licenses/LICENSE-2.0

    Unless required by applicable law or agreed to in writing, software
    distributed under the License is distributed on an "AS IS" BASIS,
    WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
    See the License for the specific language governing permissions and
    limitations under the License.


## Articles

- [Introducing “gnirehtet”, a reverse tethering tool for Android][medium-1] ([French version][blog-1])
- [Gnirehtet 2: our reverse tethering tool for Android now available in Rust][medium-2]
- [Gnirehtet rewritten in Rust][blog-2-en] ([French version][blog-2-fr])

[medium-1]: https://medium.com/@rom1v/gnirehtet-reverse-tethering-android-2afacdbdaec7
[blog-1]: https://blog.rom1v.com/2017/03/gnirehtet/
[medium-2]: https://medium.com/genymobile/gnirehtet-2-our-reverse-tethering-tool-for-android-now-available-in-rust-999960483d5a
[blog-2-en]: https://blog.rom1v.com/2017/09/gnirehtet-rewritten-in-rust/
[blog-2-fr]: https://blog.rom1v.com/2017/09/gnirehtet-reecrit-en-rust/
