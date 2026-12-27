# Data for the tests of both relay servers

The files of `adb/` are the outputs of real commands, executed on Windows with adb
36.0.2, a Samsung Galaxy S20 FE (Android 13, `*-phone.txt`) and an emulator (Android
15, `*-emulator*.txt`). They are truncated, and the serial of the phone is replaced.

There are two exceptions:

 - `devices-offline.txt` is the state sent by the adb server when the emulator is
   reconnected, in the format of `adb devices`;
 - `devices-mixed.txt` is written by hand, with states which could not be captured.

The files of `status/` are the expected results of `gnirehtet status --json`. They are
the same for the Rust and the Java versions, except the fields related to IPv6.

Their line endings are part of the data, so git must not change them.
