<!--
Plantilla de las notas de versión. Copiar como vX.Y.Z.md y completar, en inglés.

- Solo hechos: lo que está en `git log` y lo que se ha medido (docs/benchmarks).
- La línea ARCHIVES se sustituye sola por la tabla de los archivos generados.
- Escribir PENDIENTE donde falte algo: no debe quedar ninguno al publicar.
-->
This is a release of [coderalexis/gnirehtet](https://github.com/coderalexis/gnirehtet), a fork
of [Genymobile/gnirehtet](https://github.com/Genymobile/gnirehtet).

_Gnirehtet_ was created by [Romain Vimont](https://github.com/rom1v) at Genymobile: the tool,
its design and its code are their work. This fork only tries to improve it a little, and to keep
it working with recent versions of Android, Java and Rust.

## Before upgrading

PENDIENTE: ¿hay que desinstalar la aplicación anterior? ¿Cambia algo incompatible?

## New features

PENDIENTE

## Fixes

PENDIENTE

## What has been tested

PENDIENTE: dispositivos, versiones de Android y sistemas del PC, y qué no se ha probado.

## Archives

<!-- ARCHIVES -->

Each archive contains the relay server and the application (`gnirehtet.apk`) of the same version:
do not mix them with the ones of another version. `SHA256SUMS` allows to check the downloaded
files: `sha256sum -c --ignore-missing SHA256SUMS`.

## Requirements

- Android 5.0 or later, with USB debugging enabled
- `adb` on the computer (`gnirehtet install-adb` downloads it)
- for the Java version only: Java 21 or later

Google Play Protect may display a warning, because the application does not come from the Play
Store and requests the VPN permission. See the
[README](https://github.com/coderalexis/gnirehtet#google-play-protect).
