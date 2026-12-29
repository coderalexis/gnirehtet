# Guía, ajustes y español en el icono de Windows (29-dic-2026)

El único cambio del relay es la opción `autorun --check-options`, que no toca el camino de los
paquetes. Se comprueba que la velocidad no cambia.

- **Antes**: `c427166`. **Después**: `54fdbc9`.
- Emulador `Pixel_API_35` (Android 15, x86_64), Windows 11, relays en versión *release*.
- Transferencias de 100 MB contra un servidor del propio PC, con una conexión, alternando las dos
  versiones en la misma sesión y descartando la primera ronda. En la segunda serie se invierte el
  orden de las versiones.
- **No se ha medido con el teléfono.**

| Mediana (mínimo – máximo), en MB/s | Antes | Después | Diferencia |
|---|---|---|---|
| Descarga, 1.ª serie | 84,8 (77,6 – 92,2) | 81,1 (76,2 – 86,7) | −4,4 % |
| Descarga, 2.ª serie | 84,1 (77,2 – 87,6) | 83,1 (76,3 – 87,4) | −1,2 % |
| Subida | 46,1 (40,1 – 50,0) | 46,8 (45,1 – 49,7) | +1,5 % |

Son 15 transferencias por valor, salvo las 12 de «antes» en la segunda serie, que se cortó por tiempo.
Las diferencias son menores que la variación entre transferencias y que el umbral del emulador (15 %).
Los valores absolutos son más bajos que los de `ventana-2026-12-29.md`, en las dos versiones: solo se
pueden comparar los de una misma sesión.

El programa del icono pasa de 0,84 a 1,04 MB, sin dependencias nuevas.
