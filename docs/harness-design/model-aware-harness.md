# Harness consciente del modelo

El harness adapta su forma de trabajar al modelo activo. Un modelo de 0.8B y un modelo frontera reciben un trato distinto.

## 1. Perfil del modelo

`lazyllm_core::model_profile::ModelProfile` se construye a partir de lo que informa el proveedor:

- **Ollama:** `/api/show` → `details.parameter_size` y `capabilities` (`tools`, `thinking`). Se cachea por proveedor (`OllamaProvider::model_profile`).
- **Gemini:** `ModelProfile::frontier`.
- **Sin metadatos:** se deduce del nombre (`:0.8b`, `-31b`, `:cloud`).

| Nivel | Criterio | Thinking | Herramientas en paralelo | `delegate` | Tamaño máx. de resultado |
|---|---|---|---|---|---|
| Small | < 3B | **no** | 1 (secuencial) | no | 4 KB |
| Medium | 3B – 30B | sí, si el modelo lo soporta | 4 | no | 8 KB |
| Large | ≥ 30B, `:cloud` o API frontera | sí, si el modelo lo soporta | 8 | sí (hasta 4 subagentes) | 16 KB |

Al prompt de sistema se le añade una guía corta por nivel ("una herramienta a la vez" / "agrupa las llamadas independientes" / "usa `delegate`"). La guía no se guarda en el historial.

## 2. Thinking

- Ollama solo reconoce el interruptor como `think` en la raíz de la petición; `options.thinking` lo ignora. Ese era el origen de las respuestas vacías.
- Se envía `think = request.thinking && policy.thinking`. Si el modelo no tiene la capacidad, el campo se omite.
- `message.thinking` se transmite como `AppEvent::LlmThinkingChunk` (barra de thinking en la TUI, `[thinking]` en headless). `done_reason` llega en `StreamChunk::finish_reason`.
- **Fallback:** si el modelo gasta el presupuesto pensando y no responde, el turno se repite sin thinking, tanto en el loop de agente como en el modo chat.

## 3. Herramientas en paralelo con dependencias

Cada llamada se clasifica según cómo toca el workspace (`Access`):

- `Read(path)`: `read_file`, `nvim_read_file`, `skill`, `nvim_get_diagnostics`, `delegate`, y `shell_command` cuando `is_read_only_command` lo confirma (`ls`, `grep`, `git status`…).
- `Write(path)`: `write_file`, `replace_in_file`.
- `Exclusive`: shell que modifica (`cargo build`, `rm`, redirecciones…), comandos del editor y herramientas desconocidas (MCP).

Ejecución de un turno:

1. **Pasada previa, en orden:** aciertos de caché (solo si ninguna llamada anterior del turno modifica algo), **todos los permisos pedidos al principio** y hooks `on_tool_call`.
2. **Oleadas:** una llamada que entra en conflicto con algo de la oleada actual abre la siguiente. Dos llamadas solo entran en conflicto si alguna escribe la misma ruta (o una ruta desconocida), o si alguna es `Exclusive`. Cada oleada ejecuta hasta `max_parallel_tools` llamadas a la vez.
3. **Resultados en el orden de las llamadas:** un mensaje `Tool` por llamada, con su id.

Ejemplo: `write a, read a, read b, write c` → oleada 1 `[write a]`, oleada 2 `[read a, read b, write c]`.

## 4. Subagentes (`delegate`)

Solo existe en el nivel Large, y nunca dentro de un subagente.

```json
{"tasks": [{"goal": "Entender auth", "context": "src/auth"}, {"goal": "Entender billing"}]}
```

- Cada tarea es un `AgentLoop` independiente:
  - contexto propio y herramientas de solo lectura (`read_file`, `shell_command` con su Guardian, `nvim_read_file`, `nvim_get_diagnostics`, `skill`);
  - 12 iteraciones, 40 herramientas y el token de cancelación del padre.
- Todas las tareas corren a la vez. El padre recibe un único resultado con un informe por tarea.
- La UI solo ve la actividad de herramientas de cada subagente (`sub1:read_file`…), no su texto.

## 5. Límites que no dependen del modelo

El benchmark (`bench/`) encontró cosas que el modelo podía hacer y el harness no debía permitir. Ahora se aplican en el código, no en el prompt:

- **Modos de solo lectura.** En PLAN, EXPLORE y dentro de los subagentes, `shell_command` solo ejecuta comandos que `is_read_only_command` reconoce como de solo lectura. Antes, `echo … > config.toml` pasaba como "Safe" en modo plan. Redirigir a `/dev/null` o hacer `2>&1` sigue estando permitido.
- **Shell dentro del workspace.** `shell_scope::workspace_escape` bloquea:
  - rutas relativas que salen con `..`, y las que empiezan por `~` o `$HOME`;
  - rutas absolutas que existen fuera del workspace;
  - archivos nuevos en directorios de fuera, incluidas las redirecciones.

  Un patrón que solo parece una ruta (`grep "/api/items"`) no se bloquea.
- **Rutas con `/` inicial.** `/greet.py` se lee como relativa a la raíz cuando su primer componente no existe en `/`. `/etc/passwd` y `/tmp/x` se siguen rechazando.
- **Bucles.** Los avisos del loop guard, las llamadas repetidas bloqueadas y las relecturas desde caché suman *strikes*. Con 3 strikes el turno termina con `LoopDetected` y el modelo da su respuesta final sin herramientas. Antes, un modelo pequeño podía pasarse 15 llamadas rotando entre las mismas tres.
- **No sobrescribir a ciegas.** `write_file` sobre un archivo existente que el modelo no ha visto en el turno (no lo ha leído, escrito, editado ni nombrado en shell) se rechaza, con la pista de leerlo antes o usar `replace_in_file`. Antes, un modelo pequeño reescribía `settings.py` entero y perdía las demás líneas.
- **Archivos grandes.** `read_file` acepta `start_line`/`max_lines`. Cuando trunca, corta por líneas, muestra también las últimas líneas del archivo y explica cómo seguir leyendo. El recorte por nivel del agent loop conserva principio y final, no solo el principio. Antes, la última línea de un log nunca llegaba al modelo.
- **Clasificación de shell con comillas.** `tree -I 'a|b'` y `grep "x\|y"` cuentan como solo lectura: `|` y `>` solo cuentan fuera de comillas, y `$(`/`` ` `` se rechazan también entre comillas dobles. `xargs` es de solo lectura si lo es el comando que lanza.
- **Prompt según el nivel real.** El prompt compacto se decide por `ModelProfile.tier`, no por el nombre. Además, ahora incluye las reglas del modo: antes, un modelo pequeño nunca recibía que PLAN era de solo lectura. En modo plan, una pregunta recibe una respuesta, no un plan. Los ejemplos de las herramientas ya no son de Rust (`*.rs`, `src/main.rs`), porque los modelos pequeños los copiaban en proyectos de otros lenguajes.

## Verificación

- Tests: `crates/lazyllm-app/tests/harness_model_aware.rs` (12), `lazyllm-core` `model_profile` y `shell_effect::read_only_tests`, y `lazyllm-llm` `ollama::stream_tests`.
- Headless:

| Modelo | Nivel | Resultado |
|---|---|---|
| `qwen3.5:0.8b` | small | `think=false`, una herramienta por turno, respuesta en < 1 s (antes: respuesta vacía) |
| `qwen3:4b` | medium | thinking en streaming, 4 `read_file` en una sola oleada |
| `kimi-k2.6:cloud` | large | `delegate` con 3 subagentes en paralelo y un informe por módulo en 13 s |
