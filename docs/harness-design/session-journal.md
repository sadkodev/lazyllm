# Journal de sesión

Registro tipado de lo que pasa en una sesión: cada ejecución del agente, cada llamada a herramienta y cada cambio de archivo, con sus hunks exactos. Solo se añaden eventos, nunca se modifican. Es la base del historial de sesión, del navegador de diffs y de los comentarios anclados a una versión de archivo.

Código: `crates/lazyllm-core/src/journal/` (tipos y store) y `crates/lazyllm-app/src/agent_loop.rs` (registro).

## Eventos

| Evento | Cuándo | Contenido |
|---|---|---|
| `run_started` | empieza una petición del usuario | `run`, modelo, modo, prompt |
| `tool_started` | antes de cada llamada | `run`, `call`, `agent` (sub-agente n), herramienta, argumentos |
| `tool_finished` | después de cada llamada | `ok`, `duration_ms`, salida (máx. 4 KB) |
| `file_changed` | la llamada cambió un archivo | ruta, versión antes/después, `+N/-M`, hunks |
| `run_finished` | termina la petición | motivo de parada (`LoopDetected`…), tokens |

Cada evento lleva `seq` (orden total) y `at_ms`. Los ids (`RunId`, `CallId`) continúan aunque la sesión se reabra.

Las llamadas bloqueadas por el harness (sobrescritura a ciegas, modo de solo lectura, permiso denegado) también se registran, con `ok: false` y sin cambios. Los sub-agentes no abren ejecuciones propias: sus llamadas entran en la ejecución del padre, con `agent: n`.

## Cambios de archivo

- **Diff exacto por llamada.** Se lee el archivo justo antes y justo después de la llamada, y se calcula el diff con `similar`. No depende de git, funciona con archivos nuevos y no mezcla cambios anteriores. Antes se usaba `git diff`, que fallaba en los tres casos.
- **Herramientas cubiertas.** `write_file` y `replace_in_file` siempre. Para `shell_command` que no sea de solo lectura, se fotografían los archivos que el comando nombra: los que existen, o los nuevos con extensión en un directorio existente. Hasta 16 archivos de 1 MB cada uno. Así `sed -i … app.py` o `echo … > nuevo.py` también quedan registrados.
- **Versiones.** `FileVersion` son los primeros 8 bytes del SHA-256 del contenido, estables entre ejecuciones. Sirven para anclar comentarios y para detectar que el archivo cambió desde que el agente lo leyó.
- **Límites.** Se guardan como mucho 2000 líneas de diff por cambio (los contadores siguen exactos). El diff se rinde a los 250 ms en archivos patológicos. Los binarios solo guardan versiones.
- **Paralelismo.** Una ola nunca contiene dos escrituras al mismo archivo, así que la foto previa es el estado que ve la llamada.

## Lectura (UI, headless)

Los lectores no reciben copias: guardan un `Cursor` y piden lo nuevo.

```rust
let delta = journal.since(cursor);      // eventos posteriores al cursor
if delta.reset { /* cambió la sesión: tirar lo construido */ }
cursor = delta.cursor;
let mut rx = journal.subscribe();       // despierta cuando hay eventos nuevos
```

Los eventos van en `Arc`, así que leer cuesta lo mismo con salidas grandes. También hay consultas directas: `file_changes()` e `history_of(path)`.

- **TUI.** `PaneCx::journal`: una ventana guarda su `Cursor` y lee en cada render.
- **Headless.** `--trace` incluye los eventos de la ejecución como `{"type":"journal","event":…}`.
- **Benchmark.** `journal_recorded {path}` comprueba que el journal registró el cambio y que su balance neto de líneas coincide con el disco. `journal_no_changes` comprueba que no se registró ningún cambio (modo plan, escape del sandbox).

## Persistencia

Un archivo JSONL por sesión en `~/.config/lazyllm/workspaces/<workspace>/journal/<sesión>.jsonl`, junto a `sessions.db`. Se escribe una línea por evento y se recarga la primera vez que se ejecuta algo en esa sesión. Una línea rota (por un corte a mitad de escritura) se salta. `--isolated` lo mantiene en memoria.

## Siguiente

- Comentarios anclados a `(archivo, versión, líneas)`, reubicados con los hunks cuando el archivo cambia.
- Guard de concurrencia: si el usuario cambió un archivo desde que el agente lo leyó (versión distinta), el `write_file` del agente falla y debe releer.
