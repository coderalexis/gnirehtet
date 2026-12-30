# Gnirehtet (v2.6.2)

> **This repository is a fork of [Genymobile/gnirehtet].**
>
> _Gnirehtet_ was created by [Romain Vimont] at [Genymobile]: the tool, its
> design and its code are their work, and all the credit goes to them. Thank you
> very much for creating it and for sharing it as free software!
>
> In this fork, I am only trying to improve the tool a little (keeping it
> building and working with recent versions of Android and Rust). The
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

It relays [TCP] and [UDP] traffic, and `ping`, over [IPv4] and, on demand, over
[IPv6] (see [IPv6](#ipv6)).

[TCP]: https://en.wikipedia.org/wiki/Transmission_Control_Protocol
[UDP]: https://fr.wikipedia.org/wiki/User_Datagram_Protocol
[IPv4]: https://en.wikipedia.org/wiki/IPv4
[IPv6]: https://en.wikipedia.org/wiki/IPv6

_**The original project is not actively maintained anymore, only major blockers
(like build issues) are fixed. This fork is a personal, best-effort attempt to
keep it working; it comes without any guarantee.**_


## What is new in this fork

Everything below is available in the source code. The latest release (v2.6.2) only
contains a part of it: to get all of it, [build the project from
sources](#build-this-fork).

**Network**

 - **IPv6**, on demand: `./gnirehtet run -6` (see [IPv6](#ipv6)).
 - **`ping`** from the device, over IPv4 and IPv6. Nothing to enable.
 - **Automatic DNS servers**: the device uses the ones of the computer. To choose other
   ones: `./gnirehtet run -d 1.1.1.1,8.8.8.8`.
 - **Faster and more robust TCP connections**: up to 1 MiB of data in transit to the
   device, only the lost packets are sent again, the packets sent in several fragments by the
   device are reassembled, and the checksums of the packets of the device are verified.
   Nothing to enable.
 - **Low latency during the downloads**: the other connections (DNS requests, calls,
   games) are not delayed by a download in progress. Nothing to enable.

**Performance**

Measured with a Samsung Galaxy S20 FE (Android 13) connected to a Windows 11 computer
by a USB 2.0 link, over which `adb` alone transfers about 36 MB/s (1 MB = 10⁶ bytes).
The details are in [`docs/benchmarks`](docs/benchmarks) (in Spanish).

 - **Speed**: about 24 MB/s for a download and 26 to 32 MB/s for an upload, between
   the device and the computer. On the Internet, a download through the tunnel was as
   fast as on the computer itself (21 to 22 MB/s with a 200 Mbps connection).
 - **With packet losses**: the downloads still reach about 25 MB/s when 1 packet out of
   50 is dropped on purpose.
 - **Latency**: about 5 ms without traffic, and about 35 ms for the other connections
   during 3 downloads.
 - **Reconnection**: the traffic is back 6 to 11 seconds after the cable is plugged
   back, and about 7 seconds after the computer resumes from sleep.
 - Small requests are sent immediately (`TCP_NODELAY`), a connection which cannot be
   opened is rejected immediately instead of waiting for a timeout, and the connections
   abandoned by an application are closed after about 2 hours.

**Commands**

 - **`./gnirehtet status`** checks every link of the chain and reports how to fix what
   is wrong; **`./gnirehtet status --json`** gives the same for a program (see
   [Run](#run)).
 - **`./gnirehtet install-adb`** downloads `adb` from the website of Google, after a
   confirmation, and `adb` is found automatically in the usual locations (see
   [adb](#adb)).
 - **`./gnirehtet run`** sets up the connection again when the device is unplugged and
   plugged back, or when `adb` is restarted. **`./gnirehtet autorun`** also waits for a
   restarted device to be unlocked (see [Run (simple)](#run-simple)).
 - **`-s SERIAL`** selects a device, as for `adb`, and the commands never change
   anything on the other devices (see [Several devices](#several-devices)).
 - **`-v`** and **`-vv`** print more details, for any command: `./gnirehtet run -v`.
 - **`./gnirehtet run --journal`** records usage statistics in a local file, and
   **`./gnirehtet journal`** summarizes them (see [Usage journal](#usage-journal)).
 - **[Exit codes](#exit-codes)** to use the commands in scripts, and the invalid routes
   and DNS servers are reported on the computer.

**Windows**

 - An optional **icon in the notification area**, `gnirehtet-tray.exe`, connects and
   disconnects without any console. Its window guides you the first time, displays the
   speed, the devices and the problems, and contains the settings, in English and Spanish
   (see [Notification area icon](#notification-area-icon-windows)).

**Android application**

 - It works **from Android 5.0 to Android 15**, and asks for the permission to show its
   notification on Android 13 and later.
 - **The applications detect the connection** even without Wi-Fi or mobile data, and
   the VPN is not considered as a metered network if the Wi-Fi is not.
 - If the packets cannot be forwarded anymore because of an unexpected error, the VPN
   is stopped and a notification reports it, so the device does not stay without
   network.

**Archives**

 - Native binaries for **Windows and Linux on ARM64**, and for **MacOS on Intel**, in
   addition to the existing ones (see [Which archive?](#which-archive)).
 - Each archive contains the relay server, the application and the license, and the
   release provides the SHA-256 of all of them.


## Requirements

The Android application requires at least API 21 (Android 5.0). It targets
Android 15 (API 35), and this fork has been tested on Android 13 and 15.

The program executed on your computer is a native binary, which only requires
[`adb`](#adb).

_The Java version of the relay server, which was an alternative to this native binary
(written in Rust), has been removed: v2.6.2 is the last release which includes it._

To build the project from sources, you need a JDK 21 or later (for the Android
application), the Android SDK and a recent stable Rust toolchain (see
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

Download the [latest release][latest] of this fork for your computer.

_The source code contains changes which are not released yet (see [What is new in
this fork](#what-is-new-in-this-fork)). To use them, [build the project from
sources](#build-this-fork)._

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
| MacOS (Apple Silicon) | `gnirehtet-rust-macos-arm64` | `gnirehtet-rust-macos-arm64` |
| MacOS (Intel) | - | `gnirehtet-rust-macos-x86_64` |

If there is no archive for your computer yet,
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


#### Direct links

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
 - `gnirehtet-tray.exe` (from the next releases)

##### MacOS

This fork is developed and tested on Windows only: **nothing is tested on
MacOS**. If something does not work, please report it.

The binary of v2.6.2 above is only for Apple Silicon (arm64), and was built on a Mac
by GitHub. The next releases will contain a binary for Apple Silicon and another one for
Intel, compiled on Linux: their format is checked, but **they have never been used with a
phone**. They require MacOS 11 or later.

These binaries are not signed by a developer identified by Apple. Therefore, MacOS
refuses to open a downloaded copy until you authorize it manually, by removing its
quarantine attribute (only do it if you trust this repository, after having checked the
SHA-256 above):

    xattr -d com.apple.quarantine gnirehtet

If the binary does not work, or for an Intel Mac until the next release, build it on
your Mac (`brew install rust`), then copy `gnirehtet.apk` from one of the archives
above next to the binary:

    cd relay-rust
    cargo build --release
    # the binary is target/release/gnirehtet

You also need `adb` (`brew install android-platform-tools`).


### Build this fork

Instead of downloading a release, you can build the project from sources. With a
JDK 21+, the Android SDK and Rust installed:

    ./gradlew debugRust    # Android application + relay server

Then copy the application next to the relay server, with the name
`gnirehtet.apk`:

 - the Android application is generated in
   `app/build/outputs/apk/debug/gnirehtet-debug.apk`;
 - the relay server is generated in `relay-rust/target/debug/gnirehtet`
   (`gnirehtet.exe` on Windows).

See [DEVELOP.md](DEVELOP.md) for more details (release builds, signing…).

An application built on another computer is not signed with the same key as the
one of the releases: uninstall the installed application first
(`./gnirehtet uninstall`).

On Windows, the [notification area icon](#notification-area-icon-windows) is also built,
in `tray/target/debug/gnirehtet-tray.exe`: copy it to the same directory.


### Homebrew

If you use [Homebrew](https://brew.sh/), getting up and running is very quick.
To install the original project (not this fork):

```
brew install gnirehtet
```


## Run (simple)

The first time:

 1. on the phone, enable the _developer options_ (tap _Build number_ seven times in the
    information about the phone), then _USB debugging_;
 2. plug the phone into the computer, and accept the USB debugging request on the phone;
 3. execute `gnirehtet run`, and accept the VPN request on the phone.

On Windows, the [notification area icon](#notification-area-icon-windows) does it without any
console: double-click on `gnirehtet-tray.exe`, and its guide explains and checks each step, with
the differences between the manufacturers. If something does not work, `gnirehtet status` tells
what is missing.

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


## Notification area icon (Windows)

`gnirehtet-tray.exe` is an optional program which displays an icon next to the clock,
instead of keeping a console open. Double-click on it (it must be in the same directory
as `gnirehtet.exe` and `gnirehtet.apk`), click the icon (it may be hidden behind the
arrow `^`) to open its window, then choose _Connect_.

| Icon | State |
|---|---|
| grey ring | disconnected |
| blue ring with a dot | connecting, or waiting for a device |
| green disc with a check mark | connected |
| orange triangle | problem: the tooltip and the menu describe it |

The first time, the window displays a **setup guide**. Its steps are checked automatically:
`adb` is available, the phone is detected, it accepts this computer, the application is
installed, the VPN is allowed. It explains how to enable USB debugging (on Samsung, Xiaomi,
Google Pixel and other phones), and what the phone asks. If `adb` is missing, the guide can execute
[`gnirehtet install-adb`](#adb): it displays the address, the destination and the license first,
and nothing is downloaded before you accept. You can close the guide, and open it again from the
menu.

The main page of the window displays the same state as the icon, and:
 - the **download and upload speeds**, updated every second, and the totals since you
   connected (for all the devices, including the headers of the packets);
 - the **devices**, with a switch for each one. A device which is switched off is
   disconnected, and stays so even if you plug it again or start the program again, until
   you switch it on. _Connect_ and _Disconnect_ apply to the devices which are switched
   on;
 - the **problems** found by `gnirehtet status`, and how to fix them.

The other pages are:
 - **Settings**: start with Windows (only for your user, without any administrator right),
   reconnect when the program starts, the language, the DNS servers, [IPv6](#ipv6),
   the [usage journal](#usage-journal), and in the advanced settings the port and the
   routes. The options are checked by `gnirehtet`. If using them requires to
   reconnect, you are asked first;
 - **Usage journal**: what `gnirehtet journal` computes, for the last 7 days or for everything,
   in local time. Contrary to the command line, this program enables the journal by default. It
   stays on your computer.

Closing the window does not stop anything. _Escape_ goes back to the main page, then closes the
window. A device is named by its manufacturer and its model; its serial is only displayed if
several ones have the same name, or if the name is not known.

The menu (right-click) contains the current state, _Connect_ or _Disconnect_, _Start with
Windows_, the pages of the window and _Quit_.

The program is available in English and Spanish. It uses the language of Windows, unless you choose
another one in its settings. The problems found by `gnirehtet status` are translated too. The other
messages of `gnirehtet` itself are only in English.

It remembers whether you left it connected: if so, it connects by itself the next time it
is started, unless you disable it in the settings. _Disconnect_ and _Quit_ also stop the VPN on
the devices, which takes a few seconds. If a device is unplugged at this time, its VPN cannot be
stopped: do it from its notification.

This program does not handle the network itself, it only executes `gnirehtet.exe`. **The
command line is unchanged**: it does not need this program, and it is still what
you should use in scripts. If _gnirehtet_ is already running in a console, the icon reports that
the port is not available, and does not disturb it.

Its settings are in `%LOCALAPPDATA%\gnirehtet\tray`. To remove it, disable _Start with
Windows_, quit, then delete `gnirehtet-tray.exe` and this directory.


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

It reports what is wrong, and how to fix it. If `adb` does not answer, it gives up
after 10 seconds, then continues with the other checks. For more details about what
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
| 0 | success (also after _Ctrl+C_ during `run`, or during `autorun` and `relay` if the [usage journal](#usage-journal) is enabled) |
| 1 | the command does not exist |
| 2 | the arguments are invalid |
| 3 | the execution failed (`adb` is not found or fails, the port is not available, `install-adb` is cancelled...), the output is closed before its end (on Windows), or an unexpected error occurred |

`status` and `status --json` return 0 whenever they have printed their report, even
if something does not work: read the report to know it.

If the program which reads the output stops before the end (for example with
`gnirehtet status | head -1`), then `gnirehtet` terminates without any message: with
the code 3 on Windows, killed by the signal `SIGPIPE` on the other systems, as usual
(the shells report it as 141).


### IPv6

By default, only the IPv4 traffic of the device is redirected. To also redirect
its IPv6 traffic, add `-6` (or `--ipv6`) to `run`, `autorun`, `start`,
`autostart` or `restart`:

    ./gnirehtet run -6

This requires **IPv6 connectivity on the computer** (with a global address: a
unique local one, `fd…`, is not sufficient). Otherwise, the applications of the
device would try to use IPv6 and wait for timeouts, so an error is printed, and only
the IPv4 traffic is redirected. `./gnirehtet status` indicates whether the computer has
IPv6 connectivity.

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
 - ICMPv6, except the echo requests (so `ping` works, as with IPv4);
 - packets having an extension header, except the fragments;
 - packets to multicast and link-local addresses.

The computer cannot initiate a connection to the device.


### Usage journal

To know how reverse tethering behaves after several days of use (how often the
connection drops, how long it takes to come back, whether some packets are lost...),
add `--journal` to `run`, `autorun` or `relay`:

    ./gnirehtet run --journal

Then, at any time, print a summary:

    ./gnirehtet journal
    ./gnirehtet journal --days 7    # only the last 7 days (UTC)
    ./gnirehtet journal --json      # to use the result in a program

**It is disabled by default, and it is only a file on your computer: nothing is ever
sent anywhere.** It contains:
 - when the relay server starts and stops, its version, the system and the
   architecture of the computer, and whether IPv6 is requested;
 - when a device or its application connects and disconnects (they are only identified
   by a number: 0, 1...);
 - the type of the errors (for example, `tunnel`), without their message;
 - every minute, unless there is no traffic: the number of packets, bytes and
   connections, and what went wrong (lost packets, failed connections...).

It never contains any IP address, port, host name, DNS name, serial or user name.

The files are text files, one per month, in a directory which is printed by `./gnirehtet
journal`:

| System | Directory |
|---|---|
| Windows | `%LOCALAPPDATA%\gnirehtet\journal` |
| Linux | `$XDG_STATE_HOME/gnirehtet/journal`, or `~/.local/state/gnirehtet/journal` |
| macOS | `~/Library/Logs/gnirehtet` |

To always enable the journal, or to write it to another directory, set the
[environment variable](#environment-variables) `GNIREHTET_JOURNAL`.

It takes about 25 KB per hour of use. The old files are never deleted automatically: to
delete the journal, just delete its directory, even if gnirehtet is running. The format is
described in [DEVELOP.md](DEVELOP.md#usage-journal).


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

`GNIREHTET_JOURNAL` enables the [usage journal](#usage-journal) (as if `--journal` was
passed to `run`, `autorun` and `relay`), and defines its directory:

```bash
GNIREHTET_JOURNAL=/path/to/a/directory ./gnirehtet run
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

Other improvements come from pull requests sent to the original project, and from
ideas of other forks:
 - the detection of the connection by the applications is based on the pull requests
   [Genymobile/gnirehtet#610], by Tom Beckett, and [Genymobile/gnirehtet#615], by
   wenhsi907;
 - not considering the VPN as a metered network, and `TCP_NODELAY`, are also done by
   [matiasdieztj/gnirehtet];
 - `TCP_NODELAY`, and stopping the VPN when the packets cannot be forwarded anymore,
   are also done by [Gnirehtet-Continued].

Thanks to all of them.

[Genymobile/gnirehtet#609]: https://github.com/Genymobile/gnirehtet/pull/609
[Genymobile/gnirehtet#610]: https://github.com/Genymobile/gnirehtet/pull/610
[Genymobile/gnirehtet#615]: https://github.com/Genymobile/gnirehtet/pull/615
[matiasdieztj/gnirehtet]: https://github.com/matiasdieztj/gnirehtet
[Gnirehtet-Continued]: https://github.com/GRIMREAPER35487/Gnirehtet-Continued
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
