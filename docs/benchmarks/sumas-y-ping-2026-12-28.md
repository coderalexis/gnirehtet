# Sumas de verificación, MSS, RST, fragmentos y `ping` (28 de diciembre de 2026)

## Velocidad

Con un teléfono simulado (Windows 11, bucle local, sin límite de velocidad), medianas de 5 ejecuciones
alternadas, en MB/s:

| Prueba | Antes | Después |
|---|---|---|
| 1 descarga | 645 | 840 |
| 8 descargas | 489 | 767 |
| 1 subida | 1225 | 1122 |

- La descarga mejora porque la suma de TCP se calcula por palabras, no byte a byte: 5 millones de sumas pasan de
  1179 a 248 ms.
- La subida pierde un 8 %: ahora se comprueba la suma de cada paquete que envía el teléfono.
- El USB limita a unos 36 MB/s, así que con un teléfono solo cambia el uso de CPU.

La velocidad depende también de cómo coloca el código el compilador: versiones que apenas cambian la ruta de
datos variaban un 10 % en la bajada antes de este cambio.

## Pruebas

Cada corrección tiene una prueba de paquetes que falla sin ella, para IPv4 e IPv6. `scripts/e2e-test` comprueba
además `ping` con 56 y con 40 000 bytes; los segundos llegan fragmentados por el teléfono.

En Linux, la CI prueba las dos vías de `ping`: el comando (Ubuntu no permite los sockets ICMP por defecto) y los
sockets. En macOS solo se ha compilado.

## Con un teléfono

Samsung S20 FE (Android 13), USB, Windows 11.

`ping`, 5 de 5 respuestas en todos los casos. Tiempo medio: al PC, 5 ms por IPv4 y 4 ms por IPv6 con 56 bytes, 8 y
11 ms con 40 000 bytes; a Internet (`1.1.1.1`), 17 ms. Ningún paquete del teléfono se rechazó por su suma.

`scripts/e2e-test`, dos ejecuciones de cada versión, alternadas (MB/s):

| Prueba (IPv4) | Antes | Después |
|---|---|---|
| Descargas seguidas, mediana | 27,0 / 24,6 | 24,6 / 23,6 |
| 6 descargas a la vez, total | 23,7 / 23,4 | 24,0 / 24,8 |
| Subidas seguidas, mediana | 30,9 / 27,7 | 31,8 / 25,8 |
| 6 subidas a la vez, total | 35,0 / 32,3 | 33,6 / 33,0 |
| Latencia UDP con 3 descargas, p50 (ms) | 33 / 32 | 36 / 36 |

Como las descargas seguidas salían algo más bajas, se repitieron solas, 18 de 40 MB por versión en dos tandas:
de media, 24,5 → 23,5 MB/s en la primera y 26,0 → 25,4 en la segunda, con descargas sueltas entre 22 y 33 MB/s. Si
hay pérdida es de un 2–4 %. Al probar por separado las versiones intermedias, ningún cambio destacó.

Perdiendo 1 paquete de cada 7, por IPv4 e IPv6, pasan las 46 comprobaciones.
