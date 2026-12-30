# Data for the tests of the relay server

The files of `adb/` are the outputs of real commands, executed on Windows with adb
36.0.2, a Samsung Galaxy S20 FE (Android 13, `*-phone.txt`) and an emulator (Android
15, `*-emulator*.txt`). They are truncated, and the serial of the phone is replaced.

There are two exceptions:

 - `devices-offline.txt` is the state sent by the adb server when the emulator is
   reconnected, in the format of `adb devices`;
 - `devices-mixed.txt` is written by hand, with states which could not be captured.

The files of `status/` are the expected results of `gnirehtet status --json`, except
`problem-codes.txt`: all the possible values of `code`, with the number of their `args`. It is
checked by the tests of the relay server and of the icon.

The files of `journal/` are a usage journal written by hand, with what a real one may
contain: a session over two months, a connection opened by `gnirehtet status`, a truncated
line (the program was killed), an event and keys which do not exist, and an end which is
missing. `report.txt` and `report.json` are the
expected results of `gnirehtet journal` and `gnirehtet journal --json`.

Their line endings are part of the data, so git must not change them.
