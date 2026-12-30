# AGENTS.md — Guía rápida para futuras sesiones en `gnirehtet`

## 1) Qué es este proyecto

`gnirehtet` implementa **reverse tethering** por `adb`: el teléfono Android usa la conexión a Internet del host (PC/Mac/Linux) sin root. El tráfico del dispositivo se intercepta con `VpnService` y se reenvía a un relay en el host, que abre los sockets reales.

Este repositorio es **`coderalexis/gnirehtet`, un fork de `Genymobile/gnirehtet`** (creado por Romain Vimont). El fork mantiene la herramienta al día y la mejora; el diseño original y su autoría son de Genymobile, y el README lo reconoce. No se escribe nunca en el repositorio original ni en otros forks.

Estado (diciembre de 2026):
- Versión en el código: **2.8.0**, `versionCode` **15**. Última release publicada: **v2.6.2**. La 2.8.0 no está publicada: falta la clave de firma del mantenedor (ver `docs/releases/README.md`).
- El relay es solo el de Rust. El relay Java original se quitó por decisión del mantenedor (duplicaba el trabajo y no tenía IPv6); la v2.6.2 es la última versión que lo incluye. Los documentos de `docs/benchmarks/` que lo mencionan son históricos: no reescribirlos.
- Desarrollo activo, pero con un solo mantenedor: preferir cambios pequeños, medidos y compatibles.

---

## 2) Estructura del repositorio

- `app/` → cliente Android (APK). `minSdk` 21, `targetSdk`/`compileSdk` 35.
- `relay-rust/` → relay + CLI en Rust (binario nativo).
- `tray/` → icono opcional junto al reloj para Windows (Rust, binario aparte `gnirehtet-tray.exe`). Solo ejecuta el CLI.
- `scripts/` → pruebas de extremo a extremo y herramientas de publicación (sección 6).
- `testdata/` → datos de las pruebas del relay (salidas reales de `adb`, informes de `status`, un registro de uso, un zip falso de platform-tools).
- `docs/benchmarks/` → medidas y resultados (en español). `docs/releases/` → notas de versión (en inglés) y lista de comprobación para publicar.
- `.github/workflows/` → `ci.yml`, `e2e.yml`, `release.yml`.
- `config/` → Checkstyle. `release` → script local de empaquetado.
- `README.md` → uso. `DEVELOP.md` → arquitectura, decisiones y origen del código reutilizado.
- `dist/`, `docs/analysis/` y los archivos `PLAN-*.md` / `PROMPTS-*.md` de la raíz son locales (excluidos de git): no se suben. `docs/analysis/` contiene notas internas sobre otros proyectos; en público solo van los créditos del README.

`settings.gradle` incluye 3 módulos: `:app`, `:relay-rust`, `:tray`.

---

## 3) Cómo funciona

1. En el host se ejecuta `gnirehtet`.
2. Se configura `adb reverse localabstract:gnirehtet tcp:31416`.
3. En Android, `GnirehtetActivity` recibe los intents START/STOP.
4. `GnirehtetService` levanta un `VpnService` y lee/escribe paquetes IP.
5. El cliente envía los paquetes tal cual al relay por una conexión TCP (el túnel).
6. El relay termina el TCP/UDP del teléfono y abre sockets normales en el host.

### Red
- **IPv4 siempre.** MTU de la VPN: 16384. Tamaño máximo de paquete en el flujo: 40 + 65535 = 65575 bytes; IPv4 e IPv6 viajan mezclados.
- **IPv6 opcional**:
  - se activa con `-6/--ipv6` (añade `::/0`) o con una ruta IPv6 en `-r`; sin eso, el comportamiento y el formato del flujo son los de IPv4;
  - `-6` solo añade `::/0` si el host tiene salida IPv6 (se descartan las direcciones locales únicas); si no, avisa y sigue en IPv4;
  - el cliente usa `fd00::2/128`; `fd00::1` apunta al `::1` del host (como `10.0.2.2` → `127.0.0.1`);
  - alcance: TCP, UDP y `ping` salientes; se descartan las cabeceras de extensión (salvo los fragmentos), el resto de ICMPv6 y las conexiones entrantes.
- **DNS**: por defecto el relay envía al teléfono los servidores DNS del host (detección automática); `-d` los sustituye. Si el cliente no recibe ninguno, usa `8.8.8.8`.
- Puerto por defecto: `31416`.

### TCP del relay
- El relay es un extremo TCP frente al teléfono: opción MSS y escalado de ventana en el SYN/ACK, búfer de envío (`SendBuffer`), retransmisión solo de lo perdido según los avisos SACK del teléfono (`Retransmission`; sin SACK, de uno en uno: tras 3 ACK duplicados o un temporizador, y el siguiente cuando se confirma el anterior) y por temporizador (RTO de 500 ms que se duplica hasta 8 s), recorrido periódico `tick` cada 200 ms.
- Hasta 1 MiB de datos en tránsito por conexión hacia el teléfono.
- En el búfer hacia el cliente, los datos TCP solo pueden ocupar 64 KB (`STREAM_DATA_CAPACITY`); el resto queda para datagramas y paquetes de control. Subirlo aumenta la latencia bajo carga sin ganar velocidad (medido: ~120 ms → ~35 ms al bajarlo).
- `TCP_NODELAY` en los sockets hacia la red (en Windows solo puede activarse después de conectar).
- Un fallo de conexión inmediato se responde con RST|ACK; los paquetes TCP que no pertenecen a ninguna conexión se rechazan sin abrir un socket.
- Cada lado se cierra por separado: si el teléfono cierra el suyo, se avisa al servidor (`shutdown`) y se sigue entregando su respuesta.
- Un SYN repetido recibe otra vez el SYN/ACK; un hueco en la subida, ACK duplicados; una ventana cerrada con datos en espera se sondea al ritmo del RTO.
- Se respeta el MSS que pide el teléfono (536 o 1220 si no lo indica). Un RST con un número de secuencia inesperado, pero dentro de la ventana, se contesta con un ACK y no cierra la conexión (RFC 5961).
- Las conexiones a medio abrir o a medio cerrar caducan tras 2 h 4 min sin paquetes del teléfono; las establecidas no caducan.

### Otros paquetes
- Se comprueban las sumas de verificación de lo que envía el teléfono; un paquete alterado se descarta como si se hubiera perdido.
- Los fragmentos IPv4 e IPv6 se reensamblan (`Reassembler`: 16 paquetes incompletos por cliente como mucho, 30 s).
- `ping`: se envía de verdad al destino (`relay/ping.rs`), un hilo por petición, con `IcmpSendEcho` en Windows y sockets ICMP de datagramas en Linux y macOS. En Debian y Ubuntu no están permitidos por defecto y se ejecuta el comando `ping`. No se transmiten los errores ni el TTL, así que `traceroute` no funciona.

### Velocidad
- Funciones con `#[inline(never)]` en `tcp_connection.rs`: es a propósito. Si el compilador las integra, la bajada en bucle local pierde entre un 8 y un 13 % (medido); comparar la velocidad al tocar ese archivo o `router.rs`.
- Todas las sumas de verificación usan `relay/checksum.rs`, que está pensado para que el compilador lo vectorice.

### Aplicación Android
- IPv6 y su dirección solo se configuran si llega una ruta IPv6.
- `UnderlyingNetworkWatcher` vigila las redes y declara a Android la red subyacente: la propia VPN si no hay red física (si no, las aplicaciones que usan `getActiveNetworkInfo()` ven «sin conexión»), o la del sistema si la hay; además la VPN se marca como no medida (`setMetered(false)`, API 29+). Con el Wi-Fi apagado sigue contando como medida: es un límite de Android.
- Si un hilo de reenvío termina sin que se haya pedido, el servicio cierra la VPN y lo notifica (`ForwardingTask`). Una caída del relay **no** es ese caso: `PersistentRelayTunnel` reconecta solo.
- Parámetros inválidos (rutas, DNS) no deben tumbar el servicio: se registran y no se arranca.
- Tipo de servicio en primer plano `systemExempted`; pide `POST_NOTIFICATIONS` en Android 13+.

---

## 4) CLI

```
gnirehtet install|uninstall|reinstall [[-s] SERIAL]
gnirehtet run       [[-s] SERIAL] [-d DNS,...] [-p PORT] [-r ROUTE,...] [-6] [--journal] [--live-stats]
gnirehtet autorun                 [-d DNS,...] [-p PORT] [-r ROUTE,...] [-6] [--journal] [--live-stats] [--ignore-devices FILE] [--check-options]
gnirehtet start     [[-s] SERIAL] [-d DNS,...] [-p PORT] [-r ROUTE,...] [-6]
gnirehtet autostart               [-d DNS,...] [-p PORT] [-r ROUTE,...] [-6] [--ignore-devices FILE]
gnirehtet restart   [[-s] SERIAL] [-d DNS,...] [-p PORT] [-r ROUTE,...] [-6]
gnirehtet stop      [[-s] SERIAL]
gnirehtet tunnel    [[-s] SERIAL] [-p PORT]
gnirehtet relay     [-p PORT] [--journal] [--live-stats]
gnirehtet status    [[-s] SERIAL] [-d DNS,...] [-p PORT] [--json]
gnirehtet journal   [--days N] [--json]
gnirehtet install-adb [-y]
```

- `-v` / `-vv` en cualquier comando: más detalle en el registro.
- `status` comprueba cada eslabón (adb, aplicación, túnel, relay, VPN, DNS) y dice cómo arreglarlo. Su salida por defecto no debe cambiar para un solo dispositivo utilizable (hay quien la procesa); la salida estructurada es `status --json` (`schema: 1`, documentado en `DEVELOP.md`).
- `--journal` activa el registro de uso (apagado por defecto): eventos y contadores por minuto en un archivo local, que `journal` resume. **Nunca** debe contener direcciones, puertos, nombres ni números de serie: por eso `journal.rs` no acepta textos, solo números y constantes. Formato en `DEVELOP.md`.
- `--live-stats` (contadores cada segundo, en JSON) y `--ignore-devices` (archivo de números de serie que `autorun` y `autostart` no arrancan, releído en cada detección) existen para el icono de Windows. Formatos en `DEVELOP.md`.
- `autorun --check-options` solo valida las demás opciones (código 0 sin salida, o el error y código 2). Lo usa el icono para no duplicar las reglas.
- Los mensajes de `status` y sus soluciones están solo en `checks.rs`, para el informe de texto y el JSON. Cada problema del JSON lleva un `code` estable y sus valores en `args`, para que el icono lo traduzca: no cambiar los existentes. Al añadir uno, añadirlo también a `testdata/status/problem-codes.txt` y a `PROBLEMS` en `tray/src/texts.rs` (si falta, fallan las pruebas) y a la tabla de `DEVELOP.md`.
- Solo las órdenes de `adb` de `status` tienen un tiempo máximo (10 s, `process_timeout.rs`); las demás, como `install`, esperan lo necesario.
- `run` restablece el túnel cuando el dispositivo vuelve (cable, reinicio de adb); `autorun` además arranca la VPN en cada dispositivo que aparece y espera a que termine de arrancar y se desbloquee.
- Con varios dispositivos, `run` sin serie falla y lista los disponibles; ningún comando debe afectar a otro dispositivo.
- `adb` se busca en: variable `ADB`, carpeta del programa (y su `platform-tools`), `PATH`, `ANDROID_HOME`, `ANDROID_SDK_ROOT`, ubicación habitual del SDK. `install-adb` descarga las platform-tools de Google tras pedir confirmación.
- Rutas y DNS se validan en el host (error con código 2), no en el teléfono.
- Códigos de salida: 0 éxito, 1 comando inexistente, 2 argumentos inválidos, 3 fallo de ejecución. `status` devuelve 0 siempre que imprime su informe.
- Variables de entorno: `ADB`, `GNIREHTET_APK` (APK que instalar), `ANDROID_ADB_SERVER_PORT`, `GNIREHTET_JOURNAL` (activa el registro de uso y elige su carpeta). Solo para pruebas: `GNIREHTET_TEST_DROP_EVERY=N` (pierde un paquete de cada N hacia el teléfono), `GNIREHTET_MAX_CLIENT_WINDOW`, `GNIREHTET_TEST_ADB_URL`.

El relay solo instala el APK si su `versionCode` difiere de `REQUIRED_APK_VERSION_CODE`: si la aplicación cambia de una forma de la que depende el relay, hay que subir el `versionCode` en `app/build.gradle` y esa constante (en `relay-rust/src/main.rs`) a la vez.

---

## 5) Archivos clave

### Android (`app/src/main/java/com/genymobile/gnirehtet/`)
- `GnirehtetActivity.java`: intents START/STOP, autorización de la VPN, validación de la configuración.
- `GnirehtetService.java`: ciclo de vida de la VPN, rutas, DNS, MTU.
- `UnderlyingNetworkWatcher.java`, `UnderlyingNetworkSelector.java`: red subyacente declarada a Android.
- `Forwarder.java`, `ForwardingTask.java`: puente entre la interfaz VPN y el túnel, y detección de su fallo.
- `IPPacketOutputStream.java`: reensamblado de paquetes IPv4/IPv6 hacia la interfaz VPN.
- `PersistentRelayTunnel.java`, `RelayTunnel.java`, `RelayTunnelProvider.java`: conexión y reconexión al relay.
- `VpnConfiguration.java`, `CIDR.java`: DNS y rutas. `Notifier.java`: notificaciones.

### Icono de Windows (`tray/src/`)
- `machine.rs` (estados y decisiones, sin efectos), `controller.rs` (los ejecuta), `supervisor.rs` (ejecuta `autorun` y lo para todo), `cli.rs`, `status.rs`, `log_events.rs`, `traffic.rs` (velocidades), `ignored_devices.rs` (dispositivos apagados), `window_model.rs` (contenido de la ventana), `pages.rs` (página actual, formulario y órdenes), `guide.rs` (paso de la guía), `journal.rs` (resumen del diario), `settings.rs`, `reason.rs` (motivos sin texto), `notification_icon.rs` (cómo añadir el icono), `texts.rs` (**todos** los textos, en inglés y español). `windows_ui.rs` y `windows_ui/window.rs`: solo la interfaz.
- La ventana usa controles estándar de Win32 (teclado y lectores de pantalla) y no debe tener lógica: lo que muestra se decide y se prueba en `window_model.rs` y `machine.rs`. Durante las llamadas a Win32 no puede haber nada prestado (`RefCell`): el sistema envía mensajes dentro de ellas.
- Textos: cada línea de `texts.rs` lleva los dos idiomas; no guardar textos ya traducidos en el estado (usar `Reason`). El CLI está solo en inglés, pero los problemas y soluciones de `status --json` se muestran en español a partir de su `code` (tabla `PROBLEMS`), nunca comparando el texto en inglés; si el `code` no se conoce, se muestra el texto original. Los demás mensajes del CLI (errores del registro, validación de ajustes, `install-adb`) se muestran tal cual, presentados como el mensaje original.
- La guía avanza sola con `status --json`; no añadir pasos que el usuario tenga que confirmar. Las rutas de menús de los teléfonos necesitan una fuente (están en `DEVELOP.md`); si no la hay, describirlas sin precisar.
- `install-adb` nunca se acepta sin un clic del usuario después de ver la dirección, el destino y la licencia.
- Los ajustes de conexión se validan con `autorun --check-options` y nunca cortan la conexión sin confirmación. Al añadir una clave a `settings.txt`, un archivo antiguo sin ella debe seguir funcionando.
- Un dispositivo apagado se escribe en `ignored-devices.txt` **antes** de pararlo; si no, `autorun` podría volver a arrancarlo.
- **No reimplementa nada de red ni comprobaciones**: el estado sale de `gnirehtet status --json`; los registros solo sirven para saber cuándo volver a consultarlo y para mostrar el último error.
- `autorun` **no** para la VPN con Ctrl+C (`run` sí): lo hace el supervisor con `gnirehtet stop`. Cerrar su entrada estándar es la única forma de pararlo, así que también funciona si se mata el proceso del icono.
- No consultar `status` a intervalos cortos: tarda unos 3 s, ejecuta órdenes en el teléfono y escribe en el registro de uso. Detalle en `DEVELOP.md`.
- Los registros de `autorun` contienen las direcciones de las conexiones: no guardarlos en disco.

### Relay Rust (`relay-rust/src/`)
- `main.rs`: punto de entrada, códigos de salida y `REQUIRED_APK_VERSION_CODE` (`scripts/release_info.py` la lee ahí). `commands.rs`: tabla de comandos, con sus opciones y su ayuda. `cli_args.rs`: argumentos. `execution_error.rs`: errores de ejecución.
- `adb_commands.rs` (ejecución de `adb`), `client_commands.rs` (`install`, `start`, `stop`, `tunnel`…), `run_commands.rs` (`run`, `autorun`, `autostart`), `relay_command.rs` (arranque del relay), `status_command.rs`, `journal_command.rs`. Todos registran con la etiqueta `Main`: el icono la usa para interpretar los registros, no cambiarla.
- `output.rs`: `print!` y similares, que sustituyen a los de la biblioteca estándar en todo el programa: si nadie lee la salida, terminan sin mensaje (código 3 en Windows, `SIGPIPE` en los demás).
- `adb.rs` (búsqueda de adb), `adb_monitor.rs` (seguimiento de dispositivos), `starting_devices.rs`, `install_adb.rs`, `zip.rs`.
- `journal.rs` (escritura del registro de uso), `journal_report.rs` (comando `journal`), `json.rs`, `relay/stats.rs` (contadores globales).
- `live_stats.rs` (`--live-stats`), `ignored_devices.rs` (`--ignore-devices`).
- `status.rs`, `checks.rs` (textos de `status`), `status_report.rs`, `process_timeout.rs`, `system_dns.rs`, `ipv6.rs` (activación y comprobación de salida IPv6), `routes.rs` (validación).
- `relay/relay.rs` (bucle de eventos con `mio` y `tick`), `relay/selector.rs`, `relay/tunnel_server.rs`, `relay/client.rs` (búferes hacia el cliente), `relay/router.rs`.
- `relay/tcp_connection.rs` (**una sola lógica TCP para IPv4 e IPv6**), `relay/send_buffer.rs`, `relay/retransmission.rs` (qué hay que reenviar), `relay/udp_connection.rs`, `relay/forced_loss.rs`, `relay/reassembler.rs`, `relay/ping.rs`, `relay/checksum.rs`.
- `relay/ip_packet.rs`, `ip_packet_buffer.rs`, `ipv4_*.rs`, `ipv6_*.rs`, `tcp_header.rs`, `udp_header.rs`, `transport_header.rs`, `packetizer.rs`.
- `tests/packets.rs`: pruebas a nivel de paquete con sockets reales, para las dos familias. `tests/install_adb.rs`, `tests/journal.rs`, `tests/closed_output.rs` (la salida cerrada, en todos los comandos), `tests/status.rs` (con el adb falso `examples/fake-adb.rs`).

---

## 6) Compilar, comprobar y probar

Requisitos: JDK 21 o posterior para la aplicación (`JAVA_HOME`), SDK de Android (`ANDROID_HOME`), Rust estable. En Windows, ejecutar `gradlew.bat` desde PowerShell.

### Antes de cada push (obligatorio)
- `cd relay-rust && cargo fmt -- --check && cargo clippy --all-targets -- -D warnings && cargo test`
- Lo mismo en `tray/`: `cd tray && cargo fmt -- --check && cargo clippy --all-targets -- -D warnings && cargo test`
- `./gradlew debugRust checkAll`: compila y ejecuta todo lo anterior (`cargo fmt`, clippy y pruebas), más las pruebas, Checkstyle y lint de la aplicación. Falla con cualquier aviso de clippy o de Checkstyle (salvo los de nivel `info`).

### Por módulo
- `./gradlew :app:assembleDebug`, `./gradlew :app:test`
- `cd relay-rust && cargo build --release`
- `cd tray && cargo build --release`. Para probarlo, copiarlo junto a `gnirehtet.exe` y `gnirehtet.apk`, con `GNIREHTET_TRAY_DIR` y `GNIREHTET_JOURNAL` apuntando a otra carpeta para no tocar los datos del usuario.

### Extremo a extremo (con un emulador o un teléfono)
- `scripts/e2e-test <apk> <comando del relay...>` (sin argumentos lista sus opciones): integridad de descargas y subidas, paralelo, UDP y DNS bajo carga, conexión rechazada, descartes del dispositivo. Opciones útiles: `ANDROID_SERIAL`, `E2E_FAMILY=4|6|both`, `E2E_REPORT=<json>`, `E2E_NO_INSTALL=1` (para un teléfono real).
- `scripts/e2e-multi-device`: dos dispositivos a la vez.
- `scripts/e2e_ticks.py`: mide cortes de tráfico (reconexión por cable, suspensión).
- Si se toca el camino de datos TCP, repetir con `GNIREHTET_TEST_DROP_EVERY=50` y `=7`.
- Para medir contra Internet hace falta un servidor rápido y cercano; comparar siempre con el host directo en el mismo momento: el túnel no puede superar la conexión del host.

### CI (GitHub Actions; el repositorio es público, así que es gratuito)
- `ci.yml`: en cada push y PR; Rust en Linux y Windows, el icono en Windows y Linux (sin interfaz), la app con JDK 21 y 25, y compilación cruzada del relay para macOS desde Linux (no se ejecuta: no hay máquinas macOS disponibles con regularidad).
- `e2e.yml`: manual (`gh workflow run e2e.yml --ref <rama>`), emulador API 34, con IPv6 y pérdida forzada. Puede fallar de forma esporádica en «the device did not drop any packet»: es intermitencia del emulador, no relajar la comprobación.
- `release.yml`: con una etiqueta `v*` crea un **borrador** de release; a mano admite los modos `unsigned-test` y `signed-test`, que nunca publican. Compila Windows, Linux y macOS (x86-64 y ARM64), todos obligatorios; los de macOS se compilan en Linux y no se ejecutan. Con `native-macos=true` se prueban además en máquinas macOS: es opcional, nada depende de ello, y si no hay máquina la ejecución queda en rojo a los 15 minutos. Comprueba arquitecturas, la pareja relay/APK y genera `SHA256SUMS`. La firma está en un job aparte ligado al entorno `release`.
- Compilación para macOS: `scripts/build-macos`, con `cargo-zigbuild` y Zig (versiones y hashes fijados en `scripts/build-macos-requirements.txt`) y sin el SDK de Apple. Si una dependencia nueva falla al enlazar con «undefined symbol», añadir el nombre en `relay-rust/macos-stubs/` (explicado en `DEVELOP.md`). No descargar el SDK de Apple.
- No añadir ejecuciones programadas (`schedule`): GitHub desactiva los workflows de los forks que las usan.

### Referencias de rendimiento (Samsung S20 FE por USB, Windows 11)
- Túnel contra el host: 17–25 MB/s con una conexión. Por Internet va a la par del host (~21–24 MB/s con una conexión de 200 Mbps). El transporte `adb` por sí solo da unos 36 MB/s.
- Umbrales para investigar una regresión: 10 % en el teléfono, 15 % en el emulador, alternando la versión anterior y la nueva en la misma sesión.
- Reconexión tras enchufar el cable: 6–11 s. Detalle y metodología en `docs/benchmarks/`.

---

## 7) Reglas para contribuir

- **Demostrar antes de arreglar y medir antes de optimizar.** No presentar como probado lo que no se ha observado, y distinguir siempre: compilado / pruebas unitarias / emulador / hardware físico / publicado.
- **No cambiar** el protocolo del túnel, los intents START/STOP, el socket `localabstract:gnirehtet` ni el `applicationId` (`com.genymobile.gnirehtet`) sin una decisión expresa del mantenedor.
- La lógica TCP es única para IPv4 e IPv6: no duplicarla por familia.
- No desactivar ni saltar pruebas o comprobaciones para que algo pase.
- Si se toca el análisis de paquetes, añadir o ajustar pruebas para IPv4 e IPv6. Si se toca la CLI, validar ayuda y argumentos y actualizar el README.
- Respetar Checkstyle (`config/checkstyle/checkstyle.xml`) y `cargo fmt`.
- Código reutilizado de otros proyectos: solo con licencia compatible con Apache 2.0, conservando sus avisos y anotando su origen en `DEVELOP.md` (ahí está el del soporte de IPv6: PR #609 de Genymobile y Community Edition). De proyectos GPL o sin licencia, solo las ideas.
- Dependencias nuevas: justificarlas (tamaño del binario y mantenimiento).

### Git y publicación
- Trabajar en una rama; subir ramas es libre. **`master`, las etiquetas y las releases solo cambian con la autorización del mantenedor en ese momento.**
- Los commits van solo a nombre del mantenedor, sin líneas de atribución a herramientas ni a asistentes.
- La clave de firma, sus contraseñas, los secretos y el entorno `release` de GitHub los crea y gestiona solo el mantenedor.
- No descargar ni ejecutar binarios de terceros, ni instalar otras aplicaciones en un teléfono de pruebas, sin permiso.

### Teléfono de pruebas
- Al terminar o si algo falla: detener la VPN (`gnirehtet stop`) y quitar el túnel (`adb reverse --remove-all`), para que el teléfono recupere su red normal.
- No desinstalar la aplicación ni cambiar ajustes; si se cambia algo para medir (por ejemplo el Wi-Fi), restaurarlo. Los APK de depuración se firman con la misma clave, así que `adb install -r` actualiza sin perder el permiso de VPN.
- Archivos auxiliares solo en `/data/local/tmp`, y borrarlos después.
- No usar `adb reconnect` con un teléfono real (puede quedar «unauthorized» un rato); para eso, el emulador.

---

## 8) Diagnóstico rápido

- Empezar siempre por `gnirehtet status` (o `status --json`), y `-v` para ver el registro del relay.
- Sin conexión cliente↔relay: `adb devices`, `gnirehtet tunnel`, y comprobar que el relay escucha en el puerto.
- La VPN no arranca: autorización de VPN del sistema; en la primera instalación hay que aceptar el diálogo en el teléfono. Play Protect puede avisar al instalar: es esperable fuera de Play Store.
- Lentitud por Internet: medir primero el host directo. Si el host va lento, el túnel también.
- Una aplicación dice «sin conexión» con el túnel activo: mirar el registro de `UnderlyingNetworkWatcher` (`adb logcat -s UnderlyingNetworkWatcher`) y `adb shell dumpsys connectivity` (línea de la VPN: `UnderlyingNetworks`, `NOT_METERED`).
- Tras reiniciar el teléfono, `run` solo restablece el túnel; la VPN la vuelve a arrancar `autorun`.

---

## 9) Sin verificar todavía

- IPv6 hacia Internet real y `-6` en un host con IPv6 (solo probado contra el propio host).
- El icono de Windows: el reinicio del Explorador, el cambio de escala, el refresco de «Iniciar con Windows» y el aviso sin `adb` (pasos en `docs/benchmarks/pendiente-hardware.md`), el inicio con la sesión, el cierre de sesión real y el cable desenchufado mientras está en marcha. Su ventana, con un teléfono (solo se ha usado con el emulador), con ratón y teclado físicos, con un lector de pantalla y en alto contraste. La descarga real de adb desde la guía, el tema claro en las páginas nuevas y los nombres de los menús en español de Samsung y Xiaomi.
- macOS (se compila en Linux en cada push; nunca ejecutado con un teléfono) y el tráfico de un teléfono con un host ARM64 o Linux.
- La firma real y la creación del borrador de release; la descarga real de `install-adb`.
- Android distinto de 13 (teléfono) y 14–15 (emuladores) para la red subyacente; el caso de solo datos móviles.
- Pasos pendientes con hardware: `docs/benchmarks/pendiente-hardware.md`.

---

## 10) Orden de lectura para una sesión nueva

1. `README.md` (uso y expectativas).
2. `DEVELOP.md` (arquitectura, formato de `status --json`, flujo de publicación, origen del código).
3. `docs/benchmarks/` (qué se midió y cómo) y `docs/releases/README.md` si la tarea es publicar.
4. Entrada por módulo:
   - Android: `GnirehtetActivity` → `GnirehtetService` → `Forwarder`.
   - Rust: `main.rs` → `commands.rs` → `relay/relay.rs` → `relay/client.rs` / `router.rs` → `tcp_connection.rs`.
5. Las pruebas del área que se va a tocar.

---

## 11) Lista antes de cerrar una tarea

- [ ] Compila en los módulos tocados y pasan los comandos de la sección 6.
- [ ] Hay una prueba que falla sin el cambio, cuando es viable.
- [ ] Si se tocó el camino de datos: `scripts/e2e-test` con `E2E_FAMILY=both`, también con pérdida forzada, y sin regresión de rendimiento medida.
- [ ] README, DEVELOP y notas de versión (`docs/releases/`) actualizados si cambió algo visible.
- [ ] El informe dice qué se probó, dónde, y qué queda sin verificar.
- [ ] Dispositivos de prueba restaurados y sin procesos del relay en marcha.
