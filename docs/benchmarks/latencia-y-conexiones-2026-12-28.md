# Latencia, envío inmediato y conexiones abandonadas (28-dic-2026)

Medidas de cuatro cambios cuya idea viene de otros proyectos (los créditos están en el
[README](../../README.md#credits)). «Antes» es `master` (`dfc22ee`) salvo que se indique.

- **Teléfono**: Samsung S20 FE (Android 13), cable USB. **Emulador**: Android 15, x86_64.
- **PC**: Windows 11, relays en versión *release*.
- Cada comparación alterna la versión anterior y la nueva en la misma sesión, con la VPN sin
  reiniciar. Los valores separados por `/` son ejecuciones distintas.
- Salvo en «Pruebas de extremo a extremo», las medidas se hicieron con un cliente propio en el
  teléfono (una sola conexión, tiempo de ida y vuelta de cada mensaje), que no está en el repositorio.

## Resumen

| Cambio | Antes | Después | Se queda |
|---|---|---|---|
| `TCP_NODELAY` | petición a Internet en dos envíos: 34 ms (Rust), 36 ms (Java) | 11–16 ms (Rust), 18–19 ms (Java) | sí |
| Conexiones abandonadas | 300 de 300 siguen a los 130 s, con ~130 MB | se cierran tras 2 h 4 min sin noticias del teléfono | sí |
| Fallo al reenviar en la aplicación | la VPN sigue activa y sin tráfico | la VPN se cierra y se avisa | sí |
| Menos datos TCP en la cola del relay | UDP con 3 descargas: 107–135 ms (Rust), 87–110 ms (Java) | 28–34 ms (Rust), 29–35 ms (Java) | sí |
| Reparto por turnos de esa cola | — | sin mejora | **no** |

## 1. `TCP_NODELAY`

Mediana en ms, S20 FE sin Wi-Fi. «Dos envíos» es una petición HTTP escrita en dos partes, que es
lo que retiene el algoritmo de Nagle.

| Prueba | Relay | Antes | Después |
|---|---|---|---|
| Petición a Internet, un envío | Rust | 16,3 / 18,1 | 16,5 / 19,2 |
| Petición a Internet, dos envíos | Rust | 33,8 / 33,5 | **11,3 / 15,7** |
| Petición a Internet, un envío | Java | 16,1 / 18,2 | 16,3 / 15,4 |
| Petición a Internet, dos envíos | Java | 35,0 / 36,4 | **17,7 / 19,2** |
| 3 descargas del PC (MB/s) | Rust | 24,4 / 21,9 / 28,0 | 25,7 / 26,3 / 24,4 |
| 3 descargas del PC (MB/s) | Java | 24,3 / 26,5 | 27,1 / 23,2 |

- Una petición enviada de una vez no cambia, como era de esperar.
- En Windows, la opción se rechaza si el socket aún se está conectando. En Rust hay que activarla
  después de conectar; con un servidor local no se nota, porque conecta al instante.

## 2. Conexiones TCP abandonadas

**Que se quedan.** 300 conexiones que el servidor cierra y la aplicación del teléfono no (S20 FE,
relay Rust):

| | Memoria privada | Descriptores | Conexiones en el teléfono |
|---|---|---|---|
| Antes de abrirlas | 5 MB | 84 | 0 |
| Recién abiertas | 137 MB | 385 | 300 |
| 130 s después (dos limpiezas) | 154 MB | 429 | 300 |
| Al terminar la aplicación | 24 MB | 131 | 0 |

- Solo se liberan si la aplicación termina o si se corta el túnel: el relay nunca las cierra.
- **Es poco frecuente**: con YouTube, Wikipedia, El País y GitHub abiertos durante unos 50 s hubo
  206 conexiones, 118 a la vez como máximo, y ninguna quedó así.
- Tampoco se cerraban las que nunca confirman el SYN/ACK (demostrado con una prueba unitaria).

**Criterio.** Se cierran con un RST tras 2 h 4 min sin recibir **ningún** paquete del teléfono, y
solo en esos dos estados. Es el mínimo que la RFC 5382 pide para las conexiones establecidas, y
algo más que el intervalo habitual de keep-alive (2 h). Una conexión establecida no caduca nunca,
aunque esté inactiva.

**Comprobación.** Con una compilación temporal con límite de 20 s, 100 de 100 se cerraron también
en el teléfono y la memoria bajó de 46 a 3 MB. El límite real se prueba adelantando el reloj en las
pruebas unitarias; no se han esperado dos horas. La memoria no se ha medido con el relay Java.

## 3. Fallo al reenviar en la aplicación

Mismo error de escritura (`EIO`) introducido en las dos versiones, en el emulador:

| | Antes | Después |
|---|---|---|
| VPN | sigue activa | cerrada al cabo de 1 s |
| Conexión nueva | se queda esperando | funciona por la red del dispositivo |
| Notificación | «Reverse tethering enabled» | «Stopped after an unexpected error» |

El error es real: aparece al desconectar la VPN desde los ajustes durante una descarga, porque Android
desactiva la interfaz. Es un cierre normal, y se ha comprobado que en ese caso no se muestra el
aviso. No se ha visto en uso normal.

## 4. Latencia durante las descargas

**Solo ocurre con Wi-Fi.** Sin Wi-Fi, la latencia con 3 descargas ya era de unos 5 ms. Android
cambia el tamaño de los búferes TCP según la red: `tcp_rmem` pasa de `4096 87380 110208` a
`524288 1048576 4194304` al conectar el Wi-Fi, y con búferes grandes caben más datos en cola.

**Ensayo**, 3 descargas en el S20 FE con Wi-Fi, una o dos ejecuciones por valor (la de 128 KB y una
de las de 32 KB, con el reparto por turnos que se describe más abajo):

| Máximo en la cola del relay | UDP p50 (ms) | MB/s |
|---|---|---|
| ~900 KB (antes) | 149 | 21,4 |
| 196 KB | 69 | 26,3 |
| 128 KB | 49 | 24,0 |
| **64 KB (elegido)** | 29–32 | 26,5–27,1 |
| 32 KB | 28–29 | 29,0–29,6 |

Bajar de 64 KB ya no aporta nada en latencia. Solo se limitan los datos TCP: el resto del búfer sigue
disponible para UDP, que se pierde si no cabe.

**Resultado**, alternando versiones («antes» incluye ya `TCP_NODELAY`):

| Dispositivo | Prueba | Relay | Antes | Después |
|---|---|---|---|---|
| S20 FE | UDP con 3 descargas, p50 (ms) | Rust | 107 / 122 / 135 | **28 / 33 / 34** |
| S20 FE | UDP con 3 descargas, p50 (ms) | Java | 98 / 110 / 87 | **29 / 35 / 35** |
| S20 FE | Petición TCP con 3 descargas, p50 (ms) | Rust | 113 / 106 / 119 | 78 / 63 / 60 |
| S20 FE | Petición TCP con 3 descargas, p50 (ms) | Java | 87 / 93 / 96 | 55 / 59 / 60 |
| S20 FE | 3 descargas (MB/s) | Rust | 30,2 / 29,2 / 25,9 | 29,8 / 27,4 / 28,4 |
| S20 FE | 3 descargas (MB/s) | Java | 27,2 / 24,9 / 24,5 | 28,8 / 27,1 / 27,4 |
| S20 FE | UDP con 1 descarga, p50 (ms) | Rust | 42 / 46 | 36 / 34 |
| S20 FE | UDP con 1 descarga, p50 (ms) | Java | 45 / 44 | 34 / 29 |
| S20 FE | 1 descarga (MB/s) | Rust | 26,6 / 25,4 | 26,1 / 26,8 |
| S20 FE | 1 descarga (MB/s) | Java | 26,4 / 25,4 | 27,0 / 29,9 |
| Emulador | UDP con 3 descargas, p50 (ms) | Rust | 18 / 23 / 20 | 14 / 15 / 17 |
| Emulador | UDP con 3 descargas, p50 (ms) | Java | 26 / 21 / 20 | 14 / 28 / 18 |
| Emulador | 3 descargas (MB/s) | Rust | 135 / 131 / 129 | 149 / 147 / 160 |
| Emulador | 3 descargas (MB/s) | Java | 107 / 130 / 131 | 169 / 103 / 151 |

Con Java en el emulador la variación entre ejecuciones es demasiado grande para concluir nada.

**UDP intenso y una descarga TCP a la vez** (S20 FE, Rust), por si el UDP ocupaba el sitio del TCP:

| UDP enviado | UDP recibido, antes → después | TCP, antes → después |
|---|---|---|
| 10 MB/s | 9,4 / 9,4 → 9,9 / 9,9 | 12,5 / 11,1 → 10,5 / 12,0 |
| 40 MB/s (más de lo que admite el cable) | 10,8 → 13,3 | 8,8 → 6,7 |

Solo cambia el reparto cuando el UDP desborda el cable (una ejecución): el TCP cede algo.

**Reparto por turnos: descartado.** Atender primero a las conexiones que llevan más tiempo
esperando no mejora nada con 8 descargas a la vez (S20 FE, Rust, ambas con el límite de 64 KB):

| | Sin turnos | Con turnos |
|---|---|---|
| UDP, p50 (ms) | 28 / 26 / 32 | 39 / 36 / 37 |
| Petición TCP, p50 (ms) | 40 / 48 / 70 | 62 / 70 / 54 |
| Total (MB/s) | 27,2 / 30,6 / 27,4 | 26,0 / 26,2 / 27,1 |
| Reparto por conexión (MB/s) | 3,2–4,0 | 3,2–3,4 |

El reparto ya era casi uniforme. La idea venía de android-usb-reverse-tethering (GPL-3.0): el
ensayo se escribió desde cero, sin usar su código, y no se ha incorporado.

## 5. Pruebas de extremo a extremo

`scripts/e2e-test`, 22 ejecuciones más una suelta de «antes», **ninguna comprobación fallida**:

| | S20 FE | Emulador |
|---|---|---|
| IPv4 sin pérdidas, Rust y Java | correcto (×2) | correcto |
| IPv6 sin pérdidas, Rust | correcto | correcto |
| 1 de cada 50 paquetes perdido: Rust (IPv4 e IPv6) y Java | correcto | correcto |
| 1 de cada 7 paquetes perdido: Rust (IPv4 e IPv6) y Java | correcto | correcto |

En las ejecuciones sin pérdidas, el dispositivo no descartó ningún paquete.

Rendimiento en el S20 FE con Wi-Fi, IPv4, versiones alternadas (total o mediana, como en
[`baseline-2026-12-26.md`](baseline-2026-12-26.md)):

| Prueba | Relay | Antes | Después | Diferencia |
|---|---|---|---|---|
| 6 descargas en paralelo (MB/s) | Rust | 24,5 / 24,1 / 23,5 | 24,8 / 24,4 | +2 % |
| 6 descargas en paralelo (MB/s) | Java | 24,7 / 23,2 | 25,7 / 23,6 | +3 % |
| 6 subidas en paralelo (MB/s) | Rust | 35,9 / 35,5 / 33,1 | 35,3 / 33,8 | −1 % |
| 6 subidas en paralelo (MB/s) | Java | 35,9 / 33,7 | 34,9 / 34,5 | 0 % |
| Descargas seguidas (MB/s) | Rust | 22,6 / 23,1 / 22,6 | 24,6 / 24,4 | +8 % |
| Descargas seguidas (MB/s) | Java | 22,2 / 24,9 | 24,4 / 24,2 | +3 % |
| Subidas seguidas (MB/s) | Rust | 30,1 / 31,4 / 29,7 | 30,4 / 29,0 | −2 % |
| Subidas seguidas (MB/s) | Java | 30,3 / 28,2 | 30,0 / 30,5 | +3 % |
| Mixto 3+3, bajada (MB/s) | Rust | 21,3 / 22,7 / 20,2 | 21,2 / 20,3 | −3 % |
| Mixto 3+3, bajada (MB/s) | Java | 21,4 / 21,2 | 20,0 / 19,9 | −6 % |
| Mixto 3+3, subida (MB/s) | Rust | 14,9 / 15,5 / 14,1 | 18,0 / 17,4 | +19 % |
| Mixto 3+3, subida (MB/s) | Java | 15,4 / 15,2 | 17,3 / 17,2 | +13 % |
| UDP sin carga, p50 (ms) | Rust | 4,4 / 4,1 / 5,2 | 4,5 / 5,4 | +8 % |
| UDP sin carga, p50 (ms) | Java | 4,5 / 4,4 | 5,2 / 5,3 | +18 % |
| UDP con 3 descargas, p50 (ms) | Rust | 118 / 120 / 139 | 35 / 38 | **−71 %** |
| UDP con 3 descargas, p50 (ms) | Java | 98 / 100 | 39 / 41 | **−60 %** |
| DNS con 3+3, p50 (ms) | Rust | 180 / 178 / 179 | 73 / 86 | **−56 %** |
| DNS con 3+3, p50 (ms) | Java | 147 / 140 | 80 / 80 | **−45 %** |

- Ninguna velocidad baja más del 10 %. El +18 % de UDP sin carga con Java son 0,8 ms, y el valor
  nuevo es igual al de la referencia del 26-dic (5,2–5,5 ms).
- En el emulador (una ejecución por versión), ninguna velocidad baja más del 6 % y la latencia UDP con 3 descargas
  baja un 25 % con los dos relays.

**Descarga real de Internet** (instalador de Chrome, 177 MB), S20 FE sin Wi-Fi, relay Rust: 24,5 / 22,8 MB/s
antes y 23,9 / 24,0 MB/s después.
