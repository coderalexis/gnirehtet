# Pruebas pendientes con hardware

Lo que no se puede comprobar sin manipular el cable, suspender el PC o usar otro equipo
u otra red. Lo que ya se midió está en [`baseline-2026-12-26.md`](baseline-2026-12-26.md) y
en [`ipv6-2026-12-27.md`](ipv6-2026-12-27.md).

**Estado.** De la sesión en este PC, los puntos 1, 3 y 4 se hicieron el 27-dic-2026: ver
[`hardware-2026-12-27.md`](hardware-2026-12-27.md). Siguen pendientes el punto 2 (suspender
con `run`, y la suspensión de 15 minutos), el punto 5 (`install-adb` con la descarga real) y
todo el apartado de otros equipos y redes. Ninguno se ha repetido con los cambios posteriores
al 27 de diciembre.

Las simulaciones (`adb reconnect`, `adb kill-server`, reiniciar el emulador) ya se han
hecho, y no sustituyen a estas pruebas: el teléfono no deja de recibir corriente ni
vuelve a negociar el USB.

- [Sesión en este PC](#sesión-en-este-pc): unos 20 minutos, con el teléfono de siempre.
- [Icono de Windows](#icono-de-windows): unos 10 minutos, en este PC. Los puntos 1 a 4 no necesitan el
  teléfono.
- [Otros equipos y redes](#otros-equipos-y-redes): cuando estén disponibles.

## Sesión en este PC

Los comandos son para Git Bash, desde la raíz del repositorio. Hacen falta dos
terminales: **T1** para el relay y **T2** para el resto.

### 0. Preparación (3 min)

1. Teléfono conectado y desbloqueado, y un solo dispositivo en `adb devices` (cerrar el
   emulador).
2. En las dos terminales:

       export MSYS_NO_PATHCONV=1
       export PATH="$PATH:$LOCALAPPDATA/Android/Sdk/platform-tools"
       export GNIREHTET_APK=app/build/outputs/apk/debug/gnirehtet-debug.apk
       G=relay-rust/target/release/gnirehtet

3. En T2, compilar, y arrancar un servidor que anota la hora de cada mensaje que envía el
   teléfono:

       (cd relay-rust && cargo build --release)
       ./gradlew :app:assembleDebug
       python scripts/e2e_ticks.py serve --port 38780 --log ticks.log &

4. En T1:

       $G run -v 2>&1 | tee relay-run.log

5. En T2, hacer que el teléfono envíe un mensaje cada 0.2 s, aunque se corte adb:

       adb push scripts/e2e_device.sh /data/local/tmp/gnirehtet-e2e.sh
       adb shell 'touch /data/local/tmp/ticks; nohup sh /data/local/tmp/gnirehtet-e2e.sh ticks /data/local/tmp/ticks 10.0.2.2 38780 telefono > /dev/null 2>&1 &'

6. En el teléfono, quitar el Wi-Fi y los datos móviles, y abrir una página web para
   comprobar que hay Internet por el PC.

Para ver en cualquier momento los cortes de más de 2 segundos:

    python scripts/e2e_ticks.py interruptions --log ticks.log

Cada línea indica cuánto duró, a qué hora y si la conexión es la misma o una nueva
(cualquiera de las dos cosas es correcta).

### 1. Desenchufar el cable con `run` (4 min)

1. Desenchufar, esperar 10 s y enchufar en el mismo puerto. Esperar a que vuelva el tráfico.
   Repetir 3 veces.
2. Una vez más, esperando 2 minutos desenchufado.
3. Una vez más, cambiando de puerto USB.

Qué debe pasar: el tráfico vuelve solo, unos segundos después de que `adb devices` muestre
`device`; T1 muestra `Client #N connected` y no se cierra; el teléfono no pide nada.

### 2. Suspender el PC con `run` (4 min)

1. Suspender el PC 1 minuto y reanudarlo. Repetirlo una vez.
2. Si hay tiempo, una vez más con 15 minutos.

Qué debe pasar: lo mismo que en el punto 1. Anotar si T1 muestra `Restarting adb daemon`.

### 3. Lo mismo con `autorun` e IPv6 (4 min)

1. En T1, `Ctrl+C`: la VPN del teléfono debe cerrarse (desaparece la llave). Después:

       $G autorun -v -r 0.0.0.0/0,fd00::/64 2>&1 | tee relay-autorun.log

2. Desenchufar 10 s y enchufar, 3 veces. Suspender el PC 1 minuto, una vez.
3. En T2, comprobar el estado y que una descarga por IPv6 está intacta (los dos MD5 deben
   coincidir):

       $G status
       python scripts/e2e_server.py --size-mb 50 --download-port 38767 --upload-port 38768 \
           --echo-port 38770 --dns-port 38771 --log servidor.log &
       sleep 5; head -n 1 servidor.log
       adb shell sh /data/local/tmp/gnirehtet-e2e.sh download fd00::1 38767

   `status` debe indicar «IPv4 and IPv6» y ningún `[FAIL]`.

### 4. Reiniciar el teléfono con `autorun` (3 min)

Con `autorun` en marcha, reiniciar el teléfono sin desenchufarlo, esperar a la pantalla de
bloqueo y desbloquearlo.

Qué debe pasar: T1 muestra `Device … is starting, waiting...`, después `Device … has been
restarted: unlock it to start the client`, y la VPN se activa sola unos segundos después de
desbloquearlo. En el emulador, con un PIN, ya funciona. Con `run` no se vuelve
a activar: solo restablece el túnel.

### 5. `install-adb` con la descarga real (2 min)

Solo se ha probado con un servidor local y un zip falso. En una carpeta nueva:

    mkdir -p /tmp/install-adb && cp $G.exe /tmp/install-adb/
    /tmp/install-adb/gnirehtet install-adb
    /tmp/install-adb/gnirehtet status --json

Qué debe pasar: muestra la URL de `dl.google.com`, el destino y la licencia, y pregunta antes de
descargar. Después, `status --json` indica `"source": "program_directory"` y la versión de
adb. Comprobar también que Windows (SmartScreen o el antivirus) no bloquea el adb descargado.
Al terminar, `adb kill-server` y borrar la carpeta.

### 6. Terminar

1. En T1, `Ctrl+C`. En T2:

       adb shell 'rm -f /data/local/tmp/ticks /data/local/tmp/gnirehtet-e2e.sh; pkill -x nc'
       $G stop
       adb reverse --remove-all
       python scripts/e2e_ticks.py interruptions --log ticks.log | tee cortes.txt
       kill %1 %2

2. Volver a activar el Wi-Fi y los datos móviles.

### Qué anotar

Guardar `cortes.txt`, `relay-run.log` y `relay-autorun.log`, y rellenar una fila por prueba:

| Prueba | Relay y modo | Cable y puerto | Hora | Corte (s) | ¿Hubo que tocar algo? |
|---|---|---|---|---|---|
| Desenchufar 10 s (1) | Rust, `run` | | | | |

El corte incluye el tiempo desenchufado o suspendido: anotar también cuánto se esperó. Si algo
falla, guardar además la salida de `gnirehtet status --json` y de `adb reverse --list` **antes**
de arreglarlo.

## Icono de Windows

Comprueba los cambios del 30-dic-2026 en el icono: solo tienen pruebas de su lógica, no se han visto en
un escritorio. Estado: **pendiente**.

Preparación: `gnirehtet-tray.exe` compilado desde `master`, en la misma carpeta que `gnirehtet.exe` y
`gnirehtet.apk`. Elegir «Salir» en el menú del icono anterior antes de abrir el nuevo: solo puede haber
uno. Usa los ajustes de siempre.

### 1. Reiniciar el Explorador de Windows (2 min)

Cierra las ventanas de carpetas y la barra de tareas desaparece un momento: guardar antes el trabajo.

1. Abrir el Administrador de tareas (`Ctrl+Mayús+Esc`), buscar «Explorador de Windows» y elegir
   «Reiniciar».
2. Esperar unos segundos y buscar el icono junto al reloj (puede estar detrás de la flecha `^`).

Qué debe pasar: el icono vuelve solo, **una sola vez**, con el mismo estado. El clic abre la ventana y
el clic derecho, el menú.

### 2. Cambiar la escala de la pantalla (2 min)

Windows puede anunciar una barra de tareas nueva aunque el icono siga existiendo. Antes, el programa
habría intentado añadirlo cada 2 segundos sin fin (deducido del código, nunca observado).

1. En Configuración → Sistema → Pantalla, cambiar la escala (por ejemplo, de 100 % a 125 %).
2. Comprobar el icono, su menú y la ventana. Restaurar la escala y volver a comprobarlo.

Qué debe pasar: un solo icono, nítido, cuyo clic y cuyo menú siguen funcionando.

### 3. «Iniciar con Windows» (2 min)

La ventana ya no lee este valor cada segundo, sino al abrirse, al activarse y al cambiarlo.

1. Abrir Ajustes en la ventana y cambiar «Iniciar con Windows».
2. Con la ventana abierta, cambiarlo desde el menú del icono.
3. Dejarlo como estaba.

Qué debe pasar: el interruptor de la ventana cambia al momento en los dos casos, y el menú muestra lo
mismo.

### 4. Tema y aviso sin `adb` (3 min)

1. Con la ventana abierta, cambiar el modo de las aplicaciones entre claro y oscuro (Configuración →
   Personalización → Colores). La ventana debe cambiar sin cerrarla. Restaurarlo.
2. «Salir» del icono. En PowerShell, desde la carpeta del programa, abrirlo con un `adb` que no existe y
   con otros ajustes:

       $env:ADB = 'C:\no-existe\adb.exe'; $env:GNIREHTET_TRAY_DIR = "$env:TEMP\gnirehtet-prueba"
       .\gnirehtet-tray.exe

3. Se abre la guía: pulsar `Esc` para ir a la página principal.
4. «Salir», cerrar esa ventana de PowerShell (las variables solo existen en ella) y borrar
   `%TEMP%\gnirehtet-prueba`.

Qué debe pasar: en «Dispositivos» pone «No se pueden comprobar los dispositivos», y no que no hay
ninguno conectado.

### 5. Con el teléfono (2 min)

1. Abrir el icono con normalidad, enchufar el teléfono y elegir «Conectar».
2. Abrir una página web en el teléfono y mirar las velocidades en la ventana.
3. «Desconectar».

Qué debe pasar: el icono pasa a verde, hay Internet por el PC y, al desconectar, desaparece la llave de
la VPN del teléfono.

### Qué anotar

La versión de Windows y, por cada punto, si pasó. Si algo falla: qué se veía, y si se arregla al salir y
volver a abrir el programa.

## Otros equipos y redes

### IPv6 hacia Internet

En un PC con dirección IPv6 global.

1. Comprobar la red: `curl -6 https://www.google.com -o /dev/null -w '%{http_code}'`.
   `gnirehtet status` debe indicar que el PC tiene conectividad IPv6.
2. `gnirehtet run -6`. En el teléfono, sin Wi-Fi ni datos, `ip addr show tun0` debe
   contener `fd00::2`.
3. En el navegador del teléfono: `https://test-ipv6.com` y `https://ipv6.google.com`.
   La IPv6 pública que se ve debe ser la del PC.
4. Descargar un fichero grande por IPv6 y comparar su hash con el del PC. Un vídeo
   largo prueba QUIC (UDP). Comparar la velocidad con IPv4.
5. Con el relay en marcha, cortar solo IPv6 en el PC (desactivar «Protocolo de
   Internet versión 6» en la interfaz): las aplicaciones deben seguir por IPv4 sin
   quedarse esperando. Volver a activarlo.
6. Repetir en una red que solo anuncie un prefijo ULA (`fd…`), sin Internet IPv6:
   `-6` debe mostrar el error y no activar IPv6.
7. `scripts/e2e-test` con `E2E_FAMILY=both` en ese PC: es el único caso en que se
   ejecuta la comprobación «-6 enables IPv6 on the device».

### macOS (Intel y Apple Silicon)

1. `cargo test` en `relay-rust`: `tests/packets.rs` cubre las dos familias con
   sockets reales. macOS usa kqueue y otros códigos de error en `connect`.
2. `E2E_FAMILY=both scripts/e2e-test …` con un teléfono, y otra vez con
   `GNIREHTET_TEST_DROP_EVERY=50 E2E_VERBOSE=1`.
3. Comprobar que `gnirehtet status` detecta los DNS y la conectividad IPv6.
4. `gnirehtet install-adb`, como en el punto 5 de la sesión. Comprobar que macOS deja
   ejecutar el adb descargado.

### PC ARM64 (Windows y Linux)

1. Compilar en la propia máquina y ejecutar `cargo test`.
2. Las dos ejecuciones de `scripts/e2e-test` del apartado de macOS.
3. En Linux ARM64, `gnirehtet install-adb` debe indicar que Google no publica adb para esa
   arquitectura. En Windows ARM64 descarga el de x86, que debe funcionar emulado.
4. Repetir el protocolo de `ipv6-2026-12-27.md` si se quiere comparar el rendimiento.

### Linux con un teléfono real

En Linux solo se ha probado con el emulador de GitHub.

1. Comprobar que `::1` existe: `ip -6 addr show lo`.
2. `cargo test`, y las dos ejecuciones de `scripts/e2e-test` del apartado de macOS.
3. `gnirehtet install-adb`, como en el punto 5 de la sesión.
4. Con IPv6 global, el apartado «IPv6 hacia Internet» completo.
