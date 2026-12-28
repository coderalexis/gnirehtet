# Qué adoptar de otros proyectos de reverse tethering

Revisión del 27-dic-2026, con este repositorio en `d2b08c5`. Pregunta: ¿qué hace otro
proyecto que nos serviría aquí?

> **Actualización, mismo día:** los puntos 1 y 2 ya están implementados y probados en el S20 FE,
> en `master`. Las referencias a líneas y lo que se dice de «hoy» corresponden a
> `d2b08c5`, antes del cambio. Resultados en «Comprobación en el S20 FE».
>
> **Actualización del 28-dic-2026:** hechos también los puntos 3, 4 y 5, y la caducidad de las
> conexiones a medio cerrar, que estaba descartada. Del punto 5 solo se ha hecho lo barato: el reparto
> por turnos se ensayó y no aportó nada. Medidas en
> [`competidores-2026-12-28.md`](../benchmarks/competidores-2026-12-28.md).

Cada dato ajeno lleva su origen: **[C]** leído en el código, **[D]** leído en su
documentación o en el texto de su PR, **[NV]** no verificado. No se ha ejecutado nada
ajeno. Los puntos 1 y 2 se han comprobado en un S20 FE con nuestra aplicación (ver
«Comprobación en el S20 FE»).

## 1. Resumen: qué merece la pena

| # | Qué | Origen | Licencia | Esfuerzo |
|---|---|---|---|---|
| 1 | Declarar la VPN como su propia red subyacente cuando Android ya la ha publicado | [PR 610][610] | Apache 2.0 | S |
| 2 | VPN «no medida», y seguir a la red física si la hay | [PR 615][615], [revtether][revt-under] | Apache 2.0 / sin licencia (solo la idea) | S |
| 3 | `TCP_NODELAY` en los sockets de los relays | [Gnirehtet-Continued][grim-nodelay], [matiasdieztj][matias-nodelay] | Apache 2.0 | XS |
| 4 | No dejar la VPN activa si muere un hilo de reenvío | [Gnirehtet-Continued][grim-fwd] | Apache 2.0 | S |
| 5 | Repartir por turnos la cola hacia el teléfono | [android-usb-reverse-tethering][enes-queue] | GPL-3.0 (solo la idea) | M–L |

Segunda comprobación contra `master` de `coderalexis/gnirehtet` en GitHub (mismo commit,
`d2b08c5`), para ver qué parte existe ya:

| # | ¿Está en `master`? | Qué hay |
|---|---|---|
| 1 | A medias | La declaración existe (`GnirehtetService.java:211-236`), pero con un solo intento |
| 2 | No | Ninguna llamada a `setMetered` ni a `NetworkCallback` |
| 3 | No | `TCP_NODELAY` solo aparece en las pruebas |
| 4 | A medias | Los cortes del túnel y los paquetes inválidos ya provocan una reconexión; falta el error al leer o escribir en la interfaz VPN |
| 5 | A medias | Hay espacio reservado para UDP y control (`659b17e`), que evita pérdidas, pero no adelanta esos paquetes |

**1. Red subyacente.** Es la explicación más sólida de las aplicaciones que dicen «sin
Internet» sin Wi-Fi ni datos. Hoy se busca la VPN una sola vez, justo después de
`establish()` (`GnirehtetService.java:170`). Según el PR, en Android 16 esa búsqueda llega
antes de que la red exista, no encuentra nada y no avisa **[D]**. Además,
`getLinkProperties()` puede devolver `null` y aquí no se comprueba (líneas 227-228): en ese
caso la aplicación fallaría.

**2. Red no medida.** Afecta a las descargas que esperan una red sin límite de datos (Play
Store, tareas en segundo plano). La aplicación apunta a la API 35 y no llama a
`setMetered(false)`, así que Android considera siempre medida la VPN.

Los puntos 1 y 2 se contradicen si se aplican a la vez sin más. Solución aplicada,
revisada contra el código de Android:

- siempre `setMetered(false)` (API 29+);
- con una red física con Internet, no declarar nada (`null`): Android sigue a esa red;
- sin red física, declarar la propia VPN, como el PR 610;
- dos `NetworkCallback`, uno para las redes físicas y otro para la VPN, registrados **después**
  de `establish()`: Android repite las redes que ya existen, así que no se pierde ninguna;
- los avisos se tratan en el hilo principal, con una única función que decide qué declarar, y
  se guardan **conjuntos** de redes, no una sola, para cubrir Wi-Fi más datos y los reinicios;
- registrar en el log qué se declara y si Android lo acepta; anular los callbacks al parar;
- sin opciones nuevas en la CLI.

| Alternativa | «Sin conexión» sin red física | Medida con Wi-Fi | Por qué no |
|---|---|---|---|
| Declarar siempre la propia VPN | Se arregla | Depende del orden | Copia sus propios valores antiguos y no se corrige si el Wi-Fi llega después |
| Solo el PR 615 | Sigue igual | Se arregla | Deja YouTube y Maps como están |
| Solo reintentar la búsqueda (dlukt) | Se arregla | Sigue igual | Más sencilla, pero no sigue los cambios de red. Es el plan B |
| Declarar el Wi-Fi expresamente | Sigue igual | Se arregla | Obliga a elegir y seguir la red, que Android ya hace solo con `null` |
| Declararla antes de `establish()` | Sigue igual | En parte | La VPN aún no existe |

**Límite:** sin ninguna red física, la VPN sigue contando como medida aunque se use
`setMetered(false)`. Si no declara nada, Android la marca así; si se declara a sí misma, copia
el valor que ya tenía, que es el mismo. Se ve en `applyUnderlyingCapabilities()` y
`handleRegisterNetworkAgent()` de Android [13][aosp13] y [15][aosp15] **[C]**. Lo que exija una
red no medida seguirá esperando.

**Riesgos:** al perder el Wi-Fi hay un instante sin red declarada, y una aplicación ya abierta
puede quedarse «sin conexión» hasta que reintente. Con Wi-Fi, las copias y actualizaciones
automáticas podrán usar el cable, lo que importa si el PC tiene datos limitados.

**3. `TCP_NODELAY`.** Ningún relay de este repositorio lo activa (solo aparece en las
pruebas). Sin él, el PC puede retener un envío pequeño hasta que se confirme el anterior,
aunque la aplicación del teléfono haya pedido lo contrario. Afecta a SSH, juegos y mensajería.

*Hecho:* una petición a Internet enviada en dos partes pasa de unos 34 ms a 11–16 ms (Rust) y de
unos 36 ms a 18–19 ms (Java), sin cambios en la velocidad.

**4. Hilos de reenvío.** En `Forwarder.java:79` y `:91`, un `IOException` termina el hilo y
solo se registra: la VPN sigue activa sin tráfico en ese sentido. El otro proyecto avisa al
servicio, que cierra la VPN. No consta que aquí haya ocurrido.

*Hecho:* reproducido con un error introducido a propósito. Ahora la VPN se cierra y una notificación
lo indica.

**5. Latencia bajo carga.** Buscando por palabras clave en los proyectos clonados, solo
android-usb-reverse-tethering prioriza algo: reparte por turnos entre conexiones, descarta
los UDP con más de 100 ms de espera y limita a 512 KiB el búfer TCP hacia el teléfono **[C]**.

Antes de copiar la idea conviene medir. El búfer del relay (`client.rs:40`) admite unos
0,9 MB de datos TCP, que a unos 23 MB/s son unos 40 ms: cálculo, no medida. El resto de los
~130 ms estaría en otras colas (sistema, adb, teléfono) que un reparto en el relay no evita.
Reducir ese búfer es un experimento XS que diría si compensa seguir.

*Hecho, y el cálculo se quedaba corto:* limitar los datos TCP a 64 KB en ese búfer baja la latencia de
UDP con 3 descargas de 107–135 a 28–34 ms (Rust), sin perder velocidad. El reparto por turnos no
mejoró nada más y se ha descartado.

### Comprobación en el S20 FE

**Antes del cambio.** SM-G780G con Android 13, el 27-dic-2026: aplicación 2.7.0 ya instalada y
relay Rust compilado de `master`. **El problema se reproduce**, con el DNS del PC y la navegación funcionando.

| | Sin Wi-Fi, sin túnel | Sin Wi-Fi, con túnel | Wi-Fi y túnel | Wi-Fi, sin túnel |
|---|---|---|---|---|
| HTTPS a Google | no probado | funciona | no probado | funciona |
| `getActiveNetwork()` | `null` | la VPN | la VPN | Wi-Fi |
| `getActiveNetworkInfo()` | `null` | **`null`** | conectado | conectado |
| Red medida | sí | sí | **sí** | no |
| Red subyacente de la VPN | – | **ninguna** | el Wi-Fi | – |
| YouTube y Maps | sin conexión | **sin conexión** | no probado | normales |

- La red subyacente faltó en los tres arranques seguidos en que se miró: no es un fallo ocasional.
  Encaja con que la búsqueda única llegue antes de que Android publique la VPN, pero la
  aplicación no registra nada y eso no se ha visto directamente.
- Play Store sí abrió la ficha de una aplicación. No se probó ninguna descarga.
- Con Wi-Fi, la VPN cuenta como medida aunque el Wi-Fi no lo sea: es el caso del PR 615.

**Después del cambio.** Mismo teléfono y mismo relay:

| | Sin Wi-Fi, con túnel | Wi-Fi y túnel |
|---|---|---|
| HTTPS a Google | funciona | funciona |
| `getActiveNetworkInfo()` | VPN, conectado | Wi-Fi, conectado |
| Red medida | sí (el límite conocido) | **no** |
| Red subyacente de la VPN | la propia VPN | el Wi-Fi |
| YouTube | **carga** | carga |
| Maps | **carga** | no probado |

- En cinco arranques seguidos sin Wi-Fi, la VPN se declaró en todos, entre unas centésimas y
  algo más de una décima de segundo después de crearla. Encaja con que buscarla de inmediato no bastaba.
- Al apagar y encender el Wi-Fi con el túnel activo, la declaración cambia sola en ambos sentidos.
- **Queda un defecto menor:** si YouTube ya estaba abierto cuando cambia la red, o cuando arranca
  el túnel, conserva una franja «Sin conexión», al menos 25 s. Al actualizar carga contenido nuevo
  igualmente, y la franja desaparece al salir de la aplicación y volver.
- Con Wi-Fi y túnel, Play Store descargó e instaló una aplicación de 25 MB sin quedarse en espera,
  y todo el tráfico pasó por la VPN. Repetido el 28-dic con los cambios nuevos y un adaptador de red
  mejor en el PC: 5,6 s desde que se pulsa «Instalar». No se repitió con la versión anterior, así que no demuestra
  que antes fallara en este teléfono.
- No probado: actualizaciones automáticas en segundo plano, solo datos móviles, Wi-Fi sin
  Internet, revocar el permiso de VPN y otras versiones de Android.

### ¿Y si la causa del «sin Internet» es el DNS?

Es posible en una red corporativa, pero es otro problema, con otro síntoma. Hasta la v2.6.2 el
teléfono usaba `8.8.8.8` salvo con `-d`; en `master` usa los DNS del PC, y `8.8.8.8` solo si no
detecta ninguno.

| Síntoma | Causa más probable |
|---|---|
| No funciona nada, tampoco el navegador | DNS u otro bloqueo de la red |
| El navegador funciona y algunas aplicaciones dicen «sin Internet» | Detección de red de Android (puntos 1 y 2) |
| El navegador muestra errores de certificado | Inspección TLS de la empresa; ocurre con Zscaler en la [incidencia 586][586] |
| Solo fallan ciertos servicios | Filtro de la empresa, por DNS o por cortafuegos |

- **El DNS antiguo pudo ser un problema**: muchas empresas bloquean `8.8.8.8`. Ese caso está
  resuelto en `master`, pero no en la v2.6.2.
- **El DNS nuevo no explica las incidencias del original**, que usa `8.8.8.8` y ya las tenía.
- **El DNS nuevo sí puede fallar en tres casos**, vistos en nuestro código y sin probar:
  - Se elige al arrancar la VPN y no se actualiza. Si el PC cambia de red o conecta la VPN de
    la empresa, el teléfono conserva el DNS anterior.
  - En Windows se toman los tres primeros de `ipconfig /all`, de cualquier adaptador, sin
    dar prioridad al que tiene la salida a Internet (`system_dns.rs`).
  - `start` no comprueba que respondan. Solo lo hace `gnirehtet status`.

Para distinguirlo: `gnirehtet status` indica si cada DNS responde desde el PC, y arrancar con
`-d` y otro DNS permitido en esa red muestra si cambia algo.

## 2. Los tres PR de Genymobile

Los tres siguen abiertos y sin revisión de los responsables. Las líneas son de
`app/src/main/java/com/genymobile/gnirehtet/GnirehtetService.java`.

### [PR 610][610]: la VPN como su propia red subyacente

- **Problema**: sin Wi-Fi ni SIM, `getActiveNetworkInfo()` devuelve `null`, y Maps, YouTube
  o Play Store se consideran sin conexión.
- **Cambio**: registra un `NetworkCallback` antes de `establish()`, llama a
  `setUnderlyingNetworks()` cuando aparece la dirección de la VPN, registra si Android lo
  acepta y añade el extra `underlying` (`callback`, `scan` o `none`). También corrige un fallo
  al recibir STOP sin VPN activa.
- **¿Lo tenemos?** La intención sí (211-236), con la búsqueda única que el PR señala como
  defectuosa. El fallo de STOP ya está resuelto de otra forma (73-84).
- **Pruebas del autor [D]**: Android 16, en una tableta Lenovo sin SIM ni Wi-Fi.
- **Otros forks [C]**: ninguno de los revisados incorpora el PR, pero dos resuelven lo mismo.
  [dlukt][dlukt-retry] reintenta durante 1 s; [Community Edition][david-cb] usa un callback y
  espera hasta 350 ms, bloqueando el hilo que arranca la VPN.

### [PR 615][615]: heredar la red del teléfono

- **Problema**: con Wi-Fi conectado, la VPN cuenta como medida y hay descargas que no empiezan.
- **Cambio**: extra opcional `inheritNetwork` que, en Android 10+, llama a
  `setMetered(false)` y deja sin declarar la red subyacente.
- **¿Lo tenemos?** No: falta `setMetered` (176-207) y siempre se intenta declarar la propia
  VPN (170).
- **Pruebas del autor [D]**: en un Huawei P20 con Android 10, `setMetered(false)` solo no
  bastó; con los dos cambios, una actualización pendiente de Play Store se instaló. No
  resuelve el caso sin red física, y el autor lo dice.
- **Otros forks [C]**: ninguno incorpora el PR. [matiasdieztj][matias-under] y
  [revtether][revt-under] hacen algo equivalente por su cuenta: no medida y red física como
  subyacente.

### [PR 548][548]: aplicaciones y rutas excluidas

- **Problema**: poder dejar fuera de la VPN algunas aplicaciones o direcciones.
- **Cambio**: extras `apps`, `excludedApps` y `excludedRoutes` (Android 13+), solo por
  `adb shell am start`, sin opciones en los relays. Además, API 33 y notificaciones.
- **¿Lo tenemos?** Las exclusiones no. Las notificaciones de Android 13 y una API más
  reciente, sí.
- **Otros forks [C]**: ninguno incorpora el PR, pero [Richa371][richa] (y matiasdieztj, que
  deriva de él) permite elegir aplicaciones, [Linloir][linloir] excluye QQ de forma fija y
  revtether tiene una lista de exclusión.
- **Valor aquí**: bajo por ahora. Una aplicación excluida necesita Wi-Fi o datos propios, así
  que no ayuda en un teléfono que solo tiene el cable. Sirve para las que rechazan cualquier
  VPN. Esfuerzo M, por la CLI de los dos relays.

## 3. Proyectos

Fecha del último commit en la rama principal. La configuración de la VPN está leída en el
código **[C]**; el resto de «qué aporta» sale de los mensajes de commit y la documentación **[D]**.

| Proyecto | Último commit | Licencia | Qué aporta | Adoptar |
|---|---|---|---|---|
| [Genymobile/gnirehtet](https://github.com/Genymobile/gnirehtet) | 2023-07-09, sin mantenimiento activo **[D]** | Apache 2.0 | Es el original | PR 610 y 615 |
| [DavidMANZI-093/gnirehtet](https://github.com/DavidMANZI-093/gnirehtet) | 2026-12-12, activo | Apache 2.0 | Solo Rust, IPv6, callback para la red. No hay nada posterior a la 2.7.1; su última corrección (tamaño de lectura) ya está aquí | Nada más |
| [HoppouDev/ret](https://github.com/HoppouDev/ret) | 2026-11-18, activo | Apache 2.0 | Reescritura en Rust y Kotlin, interfaz gráfica, difusión UDP. Misma búsqueda única de la red | Nada |
| [dlukt/gnirehtet](https://github.com/dlukt/gnirehtet) | 2026-12-12, activo | Apache 2.0 | Solo Rust, mio 1, reintento al buscar la red | Alternativa sencilla al PR 610 |
| [enesoglu/android-usb-reverse-tethering](https://github.com/enesoglu/android-usb-reverse-tethering) | 2026-12-25, activo | GPL-3.0 | `adb reverse` con TLS 1.3 y pila gVisor (Go). VPN básica: IPv4, sin `setMetered` ni red subyacente | Idea de la cola por turnos |
| [Gnirehtet-Continued](https://github.com/GRIMREAPER35487/Gnirehtet-Continued) | 2026-12-15, activo | Apache 2.0 | Solo Java, orientado a visores VR, red USB NCM, conserva conexiones al reconectar | Puntos 3 y 4 |
| [aneryu/revtether](https://github.com/aneryu/revtether) | 2026-11-19 | No se encontró | Relay en Go, Android e iOS. Sigue las redes físicas | Idea del punto 2 |
| [robinpaulson/SimpleRT](https://github.com/robinpaulson/SimpleRT) | 2022-12-20, parado | GPL-3.0 | Modo accesorio USB sin adb; necesita root en el PC **[D]** | Nada |
| [matiasdieztj/gnirehtet](https://github.com/matiasdieztj/gnirehtet) | 2026-10-16 | Apache 2.0 | No medida, red física, aplicaciones elegidas, Wi-Fi ficticio | Puntos 2 y 3; su [guía de diagnóstico][matias-diag] |
| [ghostroller/gnirehtet-dualstack](https://github.com/ghostroller/gnirehtet-dualstack) | 2026-12-10 | Apache 2.0 | IPv6 y aplicación complementaria; busca la red al conectar el túnel | Nada |
| [nonenet/GnirehtetFast](https://github.com/nonenet/GnirehtetFast) | 2026-03-31 | Apache 2.0 | Solo Windows y Java, centrado en velocidad | Nada (también usa `TCP_NODELAY`) |

Otros forks con commits propios (de los dos últimos solo se han leído los mensajes de commit
y, en webhead2oo9, parte del código):

- [VoidForge](https://github.com/VoidForge/gnirehtet): no medida y sin red subyacente (ver
  Descartado).
- [Hydrogen5](https://github.com/Hydrogen5/gnirehtet): cierre de conexiones abandonadas (ver Descartado).
- [Linloir](https://github.com/Linloir/gnirehtet): exclusión de QQ, y evita que un error de un
  cliente detenga todo el relay.
- [webhead2oo9](https://github.com/webhead2oo9/gnirehtet): red USB NCM en lugar de adb.
- [Manunu-ai](https://github.com/Manunu-ai/gnirehtet): WireGuard y SOCKS5.

## 4. Descartado

- **Declarar una lista vacía de redes** ([VoidForge][void]): Android responde entonces «sin
  red activa» a las aplicaciones antiguas, justo lo que se quiere evitar.
- **`allowBypass()`** (SimpleRT; VoidForge lo añadió y lo quitó): deja que las aplicaciones
  se salten la VPN; no arregla la detección.
- **Wi-Fi ficticio creado por el PC** ([matiasdieztj][matias-wifi]): ayuda a las aplicaciones
  que exigen Wi-Fi, pero necesita un punto de acceso y permisos de ubicación.
- **Excluir de la VPN los servicios de Google** (matiasdieztj): sin otra red, los deja sin
  Internet.
- **Activar los datos móviles** (incidencias del original): remedio manual que puede gastar
  datos.
- **Red USB NCM en lugar de adb**: depende del teléfono y cambia el transporte entero.
- **Conservar las conexiones al reconectar** ([Gnirehtet-Continued][grim-resume]): interesante,
  pero esfuerzo L y cambio de protocolo; la reconexión automática ya funciona.
- **Caducidad de las conexiones TCP a medio cerrar** ([Hydrogen5][hydro],
  [Gnirehtet-Continued][grim-ctl]): estaba entre las recomendaciones y se ha retirado. Aquí el
  FIN ya se retransmite en los dos relays, el teléfono responde con ACK o RST y la conexión se
  cierra; además, al cortarse el túnel se cierran todas. Quedan casos raros, sin indicios de que
  ocurran. **Corregido el 28-dic-2026:** queda un caso demostrado, el servidor que cierra y la
  aplicación que no, y ahora caduca tras 2 h 4 min sin actividad. No se vio con tráfico real.
- **Reparto por turnos de la cola** ([android-usb-reverse-tethering][enes-queue]): ensayado sin usar
  su código. Con el búfer reducido no mejora la latencia ni el reparto entre 8 descargas.
- **Difusión UDP** (ret): solo útil para descubrir equipos en la red local.
- **Proxy HTTP, SOCKS5, WireGuard y gVisor**: fuera de lo que se necesita.

## 5. Limitaciones

- Todo se ha probado en un solo teléfono (S20 FE, Android 13) y, los puntos 3 a 5, también en un
  emulador con Android 15.
- Las pruebas de los PR son de sus autores. Nadie las ha repetido aquí.
- matiasdieztj afirma que sin red física no hay solución desde Android 12, y el PR 610
  muestra lo contrario en Android 16. El código de Android 13 y 15 respalda al PR en lo que
  respecta a `getActiveNetworkInfo()`, y la prueba en el S20 FE también.
- No se sabe qué síntoma exacto se ha visto en la red corporativa, así que no se puede
  descartar el DNS ni confirmarlo.
- Samsung puede modificar este comportamiento, y solo se ha leído el Android público.
- Las aplicaciones que piden expresamente Wi-Fi, o que rechazan una VPN, pueden seguir
  fallando con todos estos cambios.
- De los forks, se buscaron los que tenían actividad posterior a su creación entre los 100 más
  recientes y se comparó su rama principal. Otras ramas y forks más antiguos no se han mirado.
- De los proyectos vistos por encima solo se leyó lo relacionado con esta pregunta.

[610]: https://github.com/Genymobile/gnirehtet/pull/610
[615]: https://github.com/Genymobile/gnirehtet/pull/615
[548]: https://github.com/Genymobile/gnirehtet/pull/548
[586]: https://github.com/Genymobile/gnirehtet/issues/586
[revt-under]: https://github.com/aneryu/revtether/blob/2b0bea31ac09ade1365859728985250deeefd7c6/android/app/src/main/java/dev/fun/revtether/TunnelService.kt#L180-L226
[grim-nodelay]: https://github.com/GRIMREAPER35487/Gnirehtet-Continued/blob/e84f8872e6b0da326430a887510d169fcf7f7aba/relay-java/src/main/java/com/genymobile/gnirehtet/relay/TCPConnection.java#L254
[grim-ctl]: https://github.com/GRIMREAPER35487/Gnirehtet-Continued/commit/4a02ce682da994a784b6d871886dbabaa99b0930
[grim-fwd]: https://github.com/GRIMREAPER35487/Gnirehtet-Continued/commit/82c2344aff642b366f6d9d62bf36833733ace86e
[grim-resume]: https://github.com/GRIMREAPER35487/Gnirehtet-Continued/commit/db13222db19cd54f952e0f7012d774593787a333
[matias-nodelay]: https://github.com/matiasdieztj/gnirehtet/blob/5a27e467f28e35ca74b7f282ac325a19898345ef/relay-rust/src/relay/tcp_connection.rs#L226
[matias-under]: https://github.com/matiasdieztj/gnirehtet/commit/5b7abe5c9c786e9ff1cc8c2d5fe9cd58f019794c
[matias-diag]: https://github.com/matiasdieztj/gnirehtet/blob/5a27e467f28e35ca74b7f282ac325a19898345ef/README.md#L408
[matias-wifi]: https://github.com/matiasdieztj/gnirehtet/blob/5a27e467f28e35ca74b7f282ac325a19898345ef/docs/connectivity-fallback.md
[hydro]: https://github.com/Hydrogen5/gnirehtet/commit/0619433f2f3db8d59a5238923884ac6b8efd7ec3
[enes-queue]: https://github.com/enesoglu/android-usb-reverse-tethering/blob/7df3dcd0f0d4e24cfd0e2d257a4f984f27591176/internal/relay/queue.go
[dlukt-retry]: https://github.com/dlukt/gnirehtet/commit/fad9d2cdf50a41703137d37db9f357b5fec8b38c
[david-cb]: https://github.com/DavidMANZI-093/gnirehtet/blob/3c4a954a073fca9e2afd30a007e758b64a193861/app/src/main/java/d3fault/gnirehtet/GnirehtetService.java#L198-L245
[richa]: https://github.com/Richa371/gnirehtet/commit/664535c32c159988c65881969891e73862204640
[linloir]: https://github.com/Linloir/gnirehtet/commit/5edd4f5393523a2d7d153105f43ad9d398e2d9bf
[void]: https://github.com/VoidForge/gnirehtet/commit/23539d5f6931aa7bbd4ef5dde6779e99e9dcbf6f
[aosp13]: https://android.googlesource.com/platform/packages/modules/Connectivity/+/refs/heads/android13-release/service/src/com/android/server/ConnectivityService.java#7840
[aosp15]: https://android.googlesource.com/platform/packages/modules/Connectivity/+/refs/heads/android15-release/service/src/com/android/server/ConnectivityService.java#9455
