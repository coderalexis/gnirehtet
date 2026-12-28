# Publicar una versión

- [`plantilla.md`](plantilla.md): plantilla de las notas de versión.
- `vX.Y.Z.md`: notas de cada versión, en inglés como las ya publicadas. El workflow
  _Release_ las usa para el borrador y sustituye la línea `<!-- ARCHIVES -->` por la
  tabla de los archivos generados, con lo que se ha ejecutado y lo que solo se ha
  compilado.

El funcionamiento del workflow está en [DEVELOP.md](../../DEVELOP.md#releases).

## Qué se publica

| Archivo | ¿Obligatorio? | Prueba automática del workflow |
|---|---|---|
| `gnirehtet-rust-win64-…zip` | sí | arquitectura y arranque |
| `gnirehtet-rust-win-arm64-…zip` | sí | arquitectura, arranque y `cargo test` |
| `gnirehtet-rust-linux64-…zip` | sí | arquitectura y arranque |
| `gnirehtet-rust-linux-arm64-…zip` | sí | arquitectura, arranque y `cargo test` |
| `gnirehtet-rust-macos-arm64-…zip` | sí | arquitectura y firma _ad hoc_, sin ejecutarlo |
| `gnirehtet-rust-macos-x86_64-…zip` | sí | arquitectura, sin ejecutarlo |
| `SHA256SUMS` | sí | — |

Cada zip contiene el relay, la aplicación (`gnirehtet.apk`) y la licencia (`LICENSE`); el
workflow falla si falta alguno.

«Arranque» es que el relay muestra la ayuda, escucha y acepta un cliente. **No
incluye tráfico de un teléfono.** Eso solo se ha probado en Windows x86-64 (teléfono
y emulador) y en Linux x86-64 (emulador de GitHub), con binarios compilados aparte,
no con los de estos archivos. En ARM64 y en macOS no se ha probado nunca.

Los binarios de macOS se compilan en Linux, porque GitHub no siempre tiene ejecutores de
macOS libres. No se ejecutan (`run: false` en `release.yml`), y la tabla de las notas lo marca
como **built, not executed**. Para probarlos en máquinas macOS (arranque y `cargo test`), lanzar
_Release_ a mano con `native-macos=true`: si no hay ejecutores, esos trabajos se cancelan solos
a los 15 minutos y la ejecución queda en rojo, pero nada depende de ellos.

El 27 de diciembre de 2026 se probó dos veces con `mode=unsigned-test`: todo correcto en
Windows y Linux (x86-64 y ARM64) y con Java, pero no hubo ejecutores de macOS, ni de Apple
Silicon ni de Intel. Quedan sin comprobar los binarios de macOS de este workflow, la firma y
la creación del borrador. (Entonces los binarios de macOS se compilaban en macOS.)

Ese mismo día, con la rama `ux`, hubo una vez un ejecutor de Apple Silicon: pasaron todas las
pruebas ejecutadas menos una, que dependía de las demás (se ha corregido, pero no ha vuelto a
haber un ejecutor para comprobarlo). No llegó a compilar el binario de la versión ni a ejecutar
`tests/packets.rs`.

## 1. Preparar la clave de firma (solo la primera vez)

Lo hace el dueño del repositorio, sin compartir la clave ni las contraseñas con nadie.
Los comandos están en [DEVELOP.md](../../DEVELOP.md#release-key).

- [ ] Crear la clave con `keytool`.
- [ ] Guardar dos copias del fichero y la contraseña en sitios distintos. Si se
      pierden, ninguna instalación se podrá actualizar.
- [ ] Anotar la huella SHA-256 del certificado (`keytool -list -v`). No es secreta.
- [ ] Crear el _environment_ `release` con aprobación obligatoria, limitado a la rama
      `master` y a las etiquetas `v*`. **Antes** de usar la clave en el workflow: si
      no existe, GitHub lo crea sin protección.
- [ ] Añadir a ese _environment_ los cuatro secretos.
- [ ] Lanzar el workflow _Release_ en `master` con `mode=signed-test`, aprobarlo y
      comprobar que la huella del resumen es la anotada. No publica nada.

## 2. Antes de crear la etiqueta

- [ ] Todo lo que se publica está en `master`.
- [ ] Las versiones son las previstas. `python3 scripts/release_info.py --tag vX.Y.Z`
      no debe dar ningún error:

      | Versión | `versionCode` | Contenido |
      |---|---|---|
      | 2.8.0 | 15 | con IPv6 |

      El nombre está en `app/build.gradle` y en `relay-rust/Cargo.toml` (y en
      `Cargo.lock`). El `versionCode`, en `app/build.gradle` y en
      `REQUIRED_APK_VERSION_CODE` (`relay-rust/src/main.rs`).
- [ ] En verde, para el commit exacto que se va a etiquetar:
  - [ ] _CI_;
  - [ ] _End-to-end tests_ (se lanza a mano);
  - [ ] _Release_ con `mode=signed-test`.
- [ ] Intentar _Release_ con `mode=unsigned-test` y `native-macos=true`. Si no hay ejecutores
      de macOS, dejarlo como no probado en las notas.
- [ ] `scripts/e2e-test` en un teléfono real, y `scripts/e2e-multi-device` con ese
      teléfono y un emulador.
- [ ] Lo que falta en [`pendiente-hardware.md`](../benchmarks/pendiente-hardware.md), o
      dejarlo como no probado en las notas.
- [ ] Las notas `docs/releases/vX.Y.Z.md` están completas, sin comentarios
      `PENDIENTE`, y describen lo que hay en `master`.
- [ ] Las notas dicen qué no se ha probado (macOS, ARM64, IPv6 hacia Internet…).

## 3. Crear la etiqueta y revisar el borrador

- [ ] `git tag -a vX.Y.Z -m "Gnirehtet X.Y.Z"` y `git push origin vX.Y.Z`.
- [ ] Aprobar el trabajo _Sign the application_.
- [ ] La huella del certificado en el resumen es la de siempre.
- [ ] El borrador contiene todos los archivos obligatorios.
- [ ] Descargar los archivos en un directorio vacío y comprobarlos con
      `sha256sum -c SHA256SUMS`.
- [ ] Probar en un teléfono el archivo de Windows (o Linux) descargado del borrador:
      `gnirehtet uninstall` si la aplicación instalada tiene otra firma, `gnirehtet
      run`, navegar, `gnirehtet status` y `Ctrl+C`.
- [ ] Leer las notas en GitHub y publicar.

Si algo está mal **antes de publicar**: borrar el borrador y la etiqueta, corregir y
empezar de nuevo. **Después de publicar** no se cambia la etiqueta ni los archivos: se
publica otra versión, con un `versionCode` mayor.

## 4. Después de publicar

- [ ] En el README: versión del título, enlaces, hashes (sin `gnirehtet-java`: la 2.6.2
      es la última versión con el relay Java), requisitos (desde la 2.8.0, la
      aplicación apunta a Android 15, API 35), y quitar el aviso de que la
      versión publicada va firmada con una clave de desarrollo.
- [ ] Instalar desde los enlaces del README para comprobar que funcionan.

## Actualizar desde una versión anterior

Android solo actualiza una aplicación si la nueva tiene la misma firma. Las versiones
hasta la 2.6.2 están firmadas con una clave de desarrollo, y la oficial con la de
Genymobile. **La primera versión firmada con la clave propia no puede sustituir a
ninguna de ellas**: hay que desinstalar antes, una sola vez, con `gnirehtet uninstall` o
`adb uninstall com.genymobile.gnirehtet`. Android vuelve a pedir después el permiso de
VPN. Debe constar en las notas de esa versión.
