# División de `main.rs` y salida cerrada (30-dic-2026)

`relay-rust/src/main.rs` se ha dividido en módulos sin cambiar lo que hace el programa, y `print!` y
similares ya no provocan un pánico si nadie lee la salida. El camino de los paquetes no cambia. Se
comprueba que la salida es idéntica y que la velocidad no empeora.

- **Antes**: `cb20fe5`. **Después**: `b1cf767`. Los commits siguientes, hasta `29a85b6`, solo tocan una
  prueba y la documentación.
- Emulador `Pixel_API_35` (Android 15, x86_64), Windows 11, binarios en versión *release*.
- **No se ha medido con el teléfono.**

## Salida del programa

193 ejecuciones con cada binario. La salida estándar, la de errores y el código de salida son
**idénticos byte a byte** en todas, salvo las horas, la carpeta temporal y la barra de progreso de
`curl` en `install-adb`, que se descartan antes de comparar.

Los casos cubren la ayuda, los argumentos inválidos de cada comando, `status` y `status --json` (con el
emulador, con un `adb` falso, sin dispositivos, sin `adb` y con un `adb` que no contesta), `journal`
con `testdata/journal`, `autorun --check-options`, el puerto ocupado e `install-adb` contra un servidor
local. Códigos de salida obtenidos: 0 (46 veces), 1 (5), 2 (100) y 3 (42).

La salida cerrada sí cambia, a propósito: antes, código 101 y la traza de un pánico; después, ningún
mensaje y código 3 en Windows (en Unix, `SIGPIPE`). Lo cubre `tests/closed_output.rs`.

## Velocidad

Transferencias de 42 MB contra un servidor del propio PC, con una conexión, alternando los dos
binarios en la misma sesión: 16 por valor, en dos series. La segunda empieza por el binario nuevo.

| En MB/s | Antes | Después | Diferencia de las medianas | Diferencia de las medias |
|---|---|---|---|---|
| Descarga, mediana (mínimo – máximo) | 36,5 (28,6 – 44,1) | 35,3 (28,7 – 46,1) | −3 % | −3 % |
| Subida, mediana (mínimo – máximo) | 23,1 (19,5 – 27,9) | 21,5 (20,3 – 25,0) | −7 % | −4 % |

En la subida, la media baja un 8 % en la primera serie y nada en la segunda. Las diferencias son menores
que la variación entre transferencias y que el umbral del emulador (15 %): no se ve una regresión,
pero esta medida no descarta una diferencia de unos pocos puntos.

El ejecutable pasa de 1 230 848 a 1 225 728 bytes.

## Extremo a extremo

`scripts/e2e-test` con `E2E_FAMILY=both` pasa sin pérdida y con `GNIREHTET_TEST_DROP_EVERY=50`, en el
emulador local. También pasa `e2e.yml` en GitHub (Android 14).

## Sin comprobar

Los cambios del icono de esa misma rama (volver a añadir el icono, «Iniciar con Windows» y el aviso de
los dispositivos) solo tienen pruebas de su lógica. Falta la prueba manual, descrita en
[`pendiente-hardware.md`](pendiente-hardware.md#icono-de-windows).
