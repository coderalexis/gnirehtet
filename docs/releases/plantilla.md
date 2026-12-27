<!--
Plantilla de las notas de versión. Copiar como vX.Y.Z.md y completar.

- Solo hechos: lo que está en `git log` y lo que se ha medido (docs/benchmarks).
- La línea ARCHIVOS se sustituye sola por la tabla de los archivos generados.
- Escribir PENDIENTE donde falte algo: no debe quedar ninguno al publicar.
-->
Versión de [coderalexis/gnirehtet](https://github.com/coderalexis/gnirehtet), un fork de
[Genymobile/gnirehtet](https://github.com/Genymobile/gnirehtet).

_Gnirehtet_ fue creado por [Romain Vimont](https://github.com/rom1v) en Genymobile: la
herramienta, su diseño y su código son obra suya. Este fork solo intenta mejorarla un poco
y mantenerla al día con las versiones recientes de Android, Java y Rust.

## Antes de actualizar

PENDIENTE: ¿hay que desinstalar la aplicación anterior? ¿Cambia algo incompatible?

## Novedades

PENDIENTE

## Correcciones

PENDIENTE

## Qué se ha probado

PENDIENTE: dispositivos, versiones de Android y sistemas del PC, y qué no se ha probado.

## Archivos

<!-- ARCHIVOS -->

Cada archivo contiene el relay y la aplicación (`gnirehtet.apk`) de la misma versión: no
se deben mezclar con los de otra. `SHA256SUMS` permite comprobar las descargas:
`sha256sum -c --ignore-missing SHA256SUMS`.

## Requisitos

- Android 5.0 o posterior, con la depuración USB activada.
- `adb` en el ordenador.
- Solo para la versión Java: Java 21 o posterior.

Google Play Protect puede mostrar un aviso, porque la aplicación no viene de Play Store y
pide permiso de VPN. Ver el
[README](https://github.com/coderalexis/gnirehtet#google-play-protect).
