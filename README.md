# Rust Macro Recorder

Grabador de macros de escritorio para Windows, hecho en Rust. Graba eventos globales de teclado y ratón, conserva sus pausas, y permite guardar, abrir y reproducir macros.

## Funciones

- Registro en vivo de teclas, clics, rueda y movimiento del ratón.
- Reproducción con pausas originales y cantidad configurable de repeticiones.
- Repetición infinita (`0`) con confirmación explícita y parada inmediata.
- Atajos globales configurables (por defecto: `F8` grabar, `F9` reproducir, `F10` detener).
- Ajustes persistentes en `%APPDATA%\RustMacroRecorder\settings.json`.
- Archivos de macro JSON portables y legibles.

## Uso

1. Descarga `rust-macro-recorder.exe` desde la sección [Releases](https://github.com/Jokeeer1312/rust-macro-recorder/releases).
2. Abre la aplicación y pulsa **Grabar** (o `F8`).
3. Realiza las acciones que quieras registrar y pulsa **Detener** (o `F10`).
4. Asigna un nombre y pulsa **Guardar…** para conservar la macro. Usa **Abrir…** para cargarla más tarde.
5. Elige cuántas veces repetirla y pulsa **Reproducir** (o `F9`).

La reproducción controla el teclado y el ratón de Windows de forma global. Para detenerla, pulsa **Detener** o el atajo configurado (por defecto `F10`). La repetición infinita pide confirmación antes de empezar. Usa esta función con cuidado, especialmente en aplicaciones que realizan acciones externas.

Los atajos de control no se añaden a la grabación, aunque Windows también puede enviarlos a la aplicación activa. Las acciones realizadas mientras la ventana del grabador está enfocada se omiten para evitar registrar sus propios controles. Desactiva movimiento del ratón o cualquiera de los dispositivos desde **Ajustes** si no los necesitas. Los eventos se conservan en memoria hasta guardar la macro.

## Compilar en Windows

Instala [Rust](https://www.rust-lang.org/tools/install) y ejecuta:

```powershell
cargo test
cargo build --release
```

El ejecutable queda en `target\release\rust-macro-recorder.exe`. Al crear una etiqueta `v*`, el workflow de GitHub Actions compila y adjunta el ejecutable a la Release.

## Limitaciones

- Solo Windows; la captura global requiere permisos normales de escritorio y puede no funcionar en escritorios seguros o sesiones elevadas.
- Las macros guardan las teclas físicas, no texto Unicode; el resultado de una tecla depende de la distribución de teclado activa.
- La posición del ratón se reproduce en coordenadas de pantalla; diferentes resoluciones o distribuciones de monitores pueden cambiar el destino.
- No se graban imágenes de pantalla, ventanas objetivo ni acciones semánticas de aplicaciones.

## Licencia

MIT. Consulta [LICENSE](LICENSE).
