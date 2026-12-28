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
