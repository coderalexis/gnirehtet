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

## Después: sin SACK, y otros casos de TCP

La CI falló de forma intermitente en las pruebas de un cliente sin SACK (Android siempre lo usa). Una pérdida
justo después de una recuperación solo se detectaba con el temporizador, y tras él se reenviaba toda la ventana.
Repetición de las pruebas en Linux (GitHub Actions):

| Prueba | Antes | Después |
|---|---|---|
| `tcp_retransmission_of_lost_packets_only` | 13 fallos de 60 | 0 de 480 |
| `tcp_retransmission_of_many_packets` | 0 de 60, hasta 3 s | 0 de 480 |

Además se corrigen el cierre de un solo lado, el SYN/ACK perdido, los datos junto al primer ACK, los huecos en
la subida, la ventana cerrada y los fragmentos IPv4, cada uno con una prueba que falla sin el cambio.

Velocidad con un teléfono simulado (Windows, sin límite salvo donde se indica, medianas de 4 o 5 ejecuciones
alternadas, MB/s):

| Prueba | Antes | Después |
|---|---|---|
| 1 descarga | 619 | 635 |
| 8 descargas | 499 | 490 |
| 1 descarga a 36 MB/s, sin pérdidas y con el 1 % | 36 | 36 |

Una primera versión perdía entre un 8 y un 13 % en bucle local, porque el compilador integraba las funciones
nuevas en el camino de datos; marcarlas con `#[inline(never)]` lo evita.

Con el Samsung S20 FE por USB (IPv4, dos ejecuciones de cada versión, alternadas):

| Prueba | Antes | Después |
|---|---|---|
| Respuesta recibida tras cerrar un lado (`nc`) | 0 de 3 | **3 de 3** |
| Descargas seguidas, mediana (MB/s) | 24,0 / 24,2 | 24,6 / 25,9 |
| 6 descargas a la vez, total (MB/s) | 23,7 / 22,9 | 24,4 / 24,9 |
| Subidas seguidas, mediana (MB/s) | 28,5 / 26,6 | 28,7 / 27,0 |
| 6 subidas a la vez, total (MB/s) | 35,8 / 33,0 | 32,5 / 34,1 |
| Latencia UDP con 3 descargas, p50 (ms) | 36 / 39 | 36 / 35 |

Son diferencias dentro de la variación entre ejecuciones. Con pérdida forzada (1 de 50 y 1 de 7, IPv4 e IPv6)
pasan todas las comprobaciones: 42 de 42 en cada caso. Los otros casos corregidos (SYN/ACK perdido, huecos en la
subida, ventana cerrada y fragmentos) no se han provocado en el teléfono, solo en las pruebas de paquetes.
