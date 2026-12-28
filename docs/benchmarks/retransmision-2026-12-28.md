# Retransmisión solo de lo perdido (28-dic-2026)

«Antes» es `master` (`6cf145e`); «después», el commit `8322df0`. Antes, un solo paquete perdido hacía
que todo se enviara dos veces hasta el final de la descarga.

## En el teléfono

Samsung S20 FE (Android 13), cable USB, Windows 11, relays en versión *release*,
`scripts/e2e-test`. La pérdida es la de `GNIREHTET_TEST_DROP_EVERY`. MB/s, IPv4 / IPv6.

| Pérdida | Prueba | Antes | Después |
|---|---|---|---|
| 1 de 50 | descargas seguidas, mediana | 7,0 / 6,6 | **25,4 / 24,8** |
| 1 de 50 | 6 descargas a la vez, total | 9,9 / 9,2 | **25,4 / 20,2** |
| 1 de 50 | paquetes reenviados en toda la prueba | 33 586 / 32 838 | **1 510 / 1 477** |
| 1 de 7 | descargas seguidas, mediana | 3,0 / 2,7 | **24,6 / 25,7** |
| 1 de 7 | 6 descargas a la vez, total | 7,3 / 7,2 | **25,1 / 22,9** |
| 1 de 7 | paquetes reenviados en toda la prueba | 46 957 / 47 959 | **10 590 / 10 214** |

Una ejecución por caso, con el registro detallado activado. Todas las comprobaciones pasaron (44 de 44).

Sin pérdidas no hay diferencias, en tres ejecuciones alternadas:

| Prueba (IPv4) | Antes | Después |
|---|---|---|
| Descargas seguidas (MB/s) | 25,0 / 25,0 / 25,4 | 24,6 / 25,8 / 24,6 |
| Subidas seguidas (MB/s) | 27,7 / 28,3 / 27,9 | 26,2 / 27,4 / 28,9 |
| Latencia UDP con 3 descargas, p50 (ms) | 38 / 37 / 40 | 40 / 38 / 39 |
| Latencia UDP con 3 subidas, p50 (ms) | 24 / 24 / 24 | 24 / 24 / 24 |

En estas ejecuciones el teléfono no descartó ningún paquete por sí mismo: la mejora solo se nota cuando hay
pérdidas.

## Con un teléfono simulado

Un enlace limitado a 36 MB/s, medianas de 3 ejecuciones. Con pérdidas de hasta el 2 %, de 17–21 MB/s a
35–36. Con el 14 %, de 5–7 a 23–25. Ningún paquete se envió de más.

## Emulador

`e2e.yml` (API 34) pasa sin pérdidas y con 1 paquete perdido de cada 50. Con 1 de cada 7, también, desde una
rama temporal.

## Sin medir

Un teléfono sin SACK, solo cubierto por pruebas a nivel de paquete, y otros teléfonos.
