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

## Verificación

- Tests: `crates/lazyllm-app/tests/harness_model_aware.rs` (12), `lazyllm-core` `model_profile` y `shell_effect::read_only_tests`, y `lazyllm-llm` `ollama::stream_tests`.
- Headless:

| Modelo | Nivel | Resultado |
|---|---|---|
| `qwen3.5:0.8b` | small | `think=false`, una herramienta por turno, respuesta en < 1 s (antes: respuesta vacía) |
| `qwen3:4b` | medium | thinking en streaming, 4 `read_file` en una sola oleada |
| `kimi-k2.6:cloud` | large | `delegate` con 3 subagentes en paralelo y un informe por módulo en 13 s |
