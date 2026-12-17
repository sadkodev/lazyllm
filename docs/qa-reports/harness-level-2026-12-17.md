# Auditoría del nivel del harness — 2026-12-17

**Commit auditado:** `ee81ca7` (rama `dev`)
**Rúbrica:** `docs/harness.md` (10 criterios en 4 áreas)
**Escala por criterio:** 0 ausente · 1 parcial · 2 sólido · 3 listo para producción
**Método:** lectura de código + `cargo test` + smoke test headless (capas A y B con `qwen3:4b` en Ollama).

---

## Veredicto

**12 / 30 → nivel "prototipo avanzado / pre-producción".**

La arquitectura está bien pensada: hay hooks, guardas de bucle, presupuesto de tokens, cancelación, permisos por riesgo, compactación, checkpoints en SQLite y un crítico. Pero varias de esas piezas **no están conectadas** (hooks, crítico, replanner, chequeo semántico) o **tienen bugs que las anulan o las vuelven contraproducentes** (LoopGuard, sandbox de rutas, validación). Además, la única suite de integración del loop **no compila**, así que ninguno de esos fallos puede aparecer en CI.

| Área | Criterio | Nota |
|---|---|---|
| 1. Contexto y estado | 1.1 Persistencia fuera de contexto | 1 |
| | 1.2 Resets y handoffs limpios | 1 |
| | 1.3 Divulgación progresiva | 2 |
| 2. Feedback y validación | 2.1 Validación determinista | 1 |
| | 2.2 Instrucciones de anticipación | 2 |
| | 2.3 Evaluador independiente | 0 |
| 3. Sandbox y ejecución | 3.1 Sandbox aislado | 1 |
| | 3.2 Interceptación y middleware | 1 |
| 4. Telemetría y límites | 4.1 Trazas de auditoría | 1 |
| | 4.2 Límites de coste y de bucle | 2 |
| | **Total** | **12 / 30** |

---

## Hallazgos críticos (bugs verificados)

### C1. Lote de lecturas en paralelo: ids, caché y LoopGuard asignados a la llamada equivocada
`crates/lazyllm-app/src/agent_loop.rs:488` y `:528` buscan la llamada original con `reads.iter().find(|c| c.name == name)`. Cuando un lote trae N llamadas a `read_file`, **todas** se resuelven a la *primera*. Esto provoca tres fallos:
- **`tool_call_id`:** todos los resultados llevan el id de la primera llamada, así que el modelo recibe N respuestas para un mismo id y ninguna para las demás.
- **`read_cache`:** todos los contenidos se guardan con la ruta de la primera llamada. Como cada resultado sobrescribe al anterior, esa ruta acaba apuntando al contenido del último en terminar. Una relectura posterior de `f1.txt` devuelve otro archivo.
- **LoopGuard:** se registra N veces el mismo input, lo que dispara `ExactDuplicate` y le inyecta al modelo "LOOP DETECTED … Provide final answer." en una tarea legítima.

**Reproducido en la capa B:** al pedir 10 lecturas, el log muestra 7 `Exact duplicate` falsos y 2 `Tool depth limit exceeded` (ver C2). El modelo respondió bien solo porque la tarea era trivial.

### C2. La profundidad del LoopGuard nunca se reinicia y el límite es de 8 en total
`loop_guard.rs:35` fija `max_depth = 8`, `:46` incrementa por cada tool, y `reset_depth()` (`:94`) **no se llama en ningún sitio**. Como `MAX_TOOL_ITERATIONS = 50`, a partir de la 9.ª ejecución en un turno **cada** resultado va acompañado de un mensaje de sistema que pide terminar. Cualquier tarea de Build con más de 8 tool calls queda saboteada. Además, en `DepthExceeded` el registro no se guarda, así que la detección de duplicados también deja de funcionar.

### C3. El sandbox de rutas se puede evadir al escribir archivos nuevos
En `crates/lazyllm-core/src/sandbox.rs:29-37`, si la ruta no existe se usa `joined` sin normalizar, y `Path::starts_with` compara componentes literalmente, sin resolver `..`. Lo comprobé: `/tmp/nope/../../etc/evil` pasa `starts_with("/tmp") == true`. Con `write_file {"path": "x/../../fuera.txt"}`, `file_write.rs:59-66` crea directorios y escribe **fuera de la raíz del proyecto**. Hay una copia idéntica en `lazyllm-app/src/security/sandbox.rs`.

### C4. La validación se ejecuta antes de normalizar los alias
`lazyllm-tools/src/tool_executor.rs:113` valida los campos requeridos y `:119` normaliza después. Por eso los alias de `read_file` (`path→file`, `filepath→file`…, `read_file.rs:38`) **nunca sirven** para el campo requerido: `{"path": "a.rs"}` falla con "Missing required fields: file".

### C5. La suite de integración del loop no compila
`crates/lazyllm-app/tests/agent_loop_integration.rs:542`: `test_truncate_tool_output` tiene un delimitador sin cerrar. Por eso `cargo test --workspace` falla, y las 11 pruebas end-to-end del loop (con `mock_provider` / `mock_tool`) no se ejecutan. Las pruebas `--lib --bins` pasan: 183 OK. `mode_prompt_tests` pasa: 7 OK.

---

## Evaluación por criterio

### 1.1 Persistencia fuera de contexto — 1
- ✅ SQLite guarda `sessions`, `session_contexts` (mensajes) y `checkpoints` con resúmenes por rango (`lazyllm-storage/src/sqlite_storage.rs:51-95`); el worker de fondo genera los checkpoints.
- ❌ El estado de ejecución no se persiste: `PlanManager` es un `Option<Plan>` en memoria (`plan_manager.rs:16`). Si el proceso se cae a mitad de un loop, no hay `completed_steps` / `pending_steps` que reanudar; solo queda el historial.

### 1.2 Resets y handoffs limpios — 1
- ✅ Hay compactación dentro del loop (`agent_loop.rs:947`), estrategias `Truncate` / `RagCompact` en `session/strategies.rs` y resúmenes forzados al agotarse el presupuesto.
- ❌ El disparador cuenta **mensajes** (`COMPACT_THRESHOLD = 20`, `:953`), no tokens, sin tener en cuenta el límite de contexto del modelo.
- ❌ El resumen es texto libre de 512 tokens, no un handoff estructurado (objetivo / hecho / tarea actual / bloqueos).
- ⚠️ El corte `work[..len-8]` no respeta los pares assistant(tool_calls)→tool, así que puede dejar mensajes `Tool` huérfanos (no verificado en ejecución).

### 1.3 Divulgación progresiva — 2
- ✅ Las skills se inyectan como listado y se cargan bajo demanda con la tool `skill`. Hay RAG (`rag_service.rs`, `sqlite_vec`) y `read_file` se trunca.
- ➖ Las 7 tools se envían completas en cada petición; con este número es aceptable.

### 2.1 Validación determinista — 1
- ✅ Los errores de serde llevan un `HINT` con el formato correcto, y los errores vuelven al modelo como `ToolResult::error`.
- ❌ `validate_input` solo comprueba que los campos requeridos estén presentes (`core/tool.rs:130`): no valida tipos ni hace JSON Schema y no devuelve `field_errors` estructurados.
- ❌ Bug C4.
- ❌ Las implementaciones `TypedTool` de todos los handlers están definidas pero **nunca se invocan** (son código muerto). La de `file_replace` (`file_replace.rs:101`) incluso ignora `root_path`.

### 2.2 Instrucciones de anticipación — 2
- ✅ El prompt se compone por bloques: rol del agente, modo (plan / build), skills, perfil de usuario y `CONTEXT.md` del proyecto (`prompt_builder.rs:62`). Hay documentación de diseño en `docs/harness-design/agent-prompt-philosophy.md`.
- ➖ No lee convenciones estándar (`AGENTS.md`), y no hay reglas por directorio ni reglas que se apliquen de forma determinista (por ejemplo, "no tocar X").

### 2.3 Evaluador independiente — 0
- `CriticAgent` existe y el loop soporta `with_critic`, pero está **desactivado en producción** (`agent_loop_orchestrator.rs:74-78`: "produces empty output on this prompt").
- `ReplannerAgent` no se usa en ningún sitio.
- En la práctica, no hay evaluador.

### 3.1 Sandbox aislado — 1
- ✅ Clasificación de riesgo de shell (`shell_classify`, `Guardian`) que bloquea High / Critical; forma exec sin `sh -c` cuando se puede; `cwd` en la raíz; timeout de 30 s.
- ❌ No hay aislamiento del sistema operativo (namespaces, bwrap, landlock, contenedor): un comando "medio" puede leer `../..` o hacer red.
- ❌ Bug C3.
- ❌ Al vencer el timeout, el proceso hijo **no se mata**: no hay `kill_on_drop` y se descarta el futuro de `wait_with_output` (`shell_command.rs:148-158`), así que quedan procesos huérfanos.

### 3.2 Interceptación y middleware — 1
- ✅ Hay flujo de permisos por riesgo con auto-denegación a los 120 s (`agent_loop.rs:630-674`), lista de tools permitidas por modo, timeout global por tool y caché de lecturas.
- ❌ El trait `AgentHook` (`agent_hook.rs`) está bien diseñado, pero **no tiene ninguna implementación** ni se registra en producción (nadie llama a `with_hook`).
- ❌ No hay reintentos con backoff ante fallos del proveedor ni fallback de modelo.

### 4.1 Trazas de auditoría — 1
- ✅ `tracing` va a `/tmp/opencode/request.log` con eventos `TOOL_*`, `AGENT_LOOP_*` y duración por tool, más `AppEvent`s para la UI y tokens totales por ejecución.
- ❌ El log es de texto plano, sin `trace_id` / `span` por turno ni por iteración. No hay registro persistente por paso (tokens, latencia, resultado) que se pueda consultar ni reproducir.
- ❌ La ruta (`/tmp/opencode`) está fija en el código y el nivel DEBUG siempre está activo.
- ❌ El camino de lecturas en paralelo no emite `TOOL_DONE`: en la capa B hubo 0 de 10.

### 4.2 Límites de coste y de bucle — 2
- ✅ `max_iterations` 50, presupuesto de 100k tokens con resumen forzado, contador de llamadas idénticas (5), LoopGuard, `CancellationToken` y truncado de resultados a 8 KB.
- ❌ C1 y C2 hacen que el LoopGuard genere falsos positivos.
- ❌ El chequeo semántico es código muerto, porque siempre se pasa `embedding = None`.
- ⚠️ El presupuesto suma los `input_tokens` de cada iteración, y el contexto se reenvía completo cada vez. Con contextos grandes, 100k se agota en pocas iteraciones. Conviene decidir si se mide el coste o el uso de contexto.

---

## Verificación dinámica

| Prueba | Resultado |
|---|---|
| `cargo test --workspace` | ❌ no compila (C5) |
| `cargo test --workspace --lib --bins` | ✅ 183 passed |
| `cargo test -p lazyllm-app --test mode_prompt_tests` | ✅ 7 passed |
| Capa A (`/inspect`, headless) | ✅ 7 tools, 3 agentes, modelo `qwen3:4b` |
| Capa B (10 `read_file`, modo plan) | ⚠️ respuesta correcta (55), pero 7 `ExactDuplicate` falsos y 2 `DepthExceeded` en el log |

## Código huérfano o duplicado
- `lazyllm-app/src/security/sandbox.rs` duplica `lazyllm-core/src/sandbox.rs`, incluido el bug C3.
- `lazyllm-app/src/tool_executor.rs` es solo un re-export de compatibilidad, sin riesgo.
- `TypedTool` (10 impls), `ReplannerAgent`, `AgentHook` y `LoopGuard` semántico están definidos pero nada los usa en producción.

---

## Mejoras priorizadas

| # | Acción | Impacto | Esfuerzo |
|---|---|---|---|
| 1 | Arreglar C1: emparejar los resultados paralelos por índice o `call.id`, no por nombre (id, caché y LoopGuard) | Alto | S |
| 2 | Arreglar C2: `reset_depth()` por turno, o quitar la profundidad (ya existe `max_iterations`) | Alto | XS |
| 3 | Arreglar C3: normalizar `..` léxicamente o canonicalizar el ancestro existente antes de `starts_with`; borrar la copia duplicada; test de regresión | Alto | S |
| 4 | Reparar C5 y añadir tests para C1–C4 en `agent_loop_integration.rs` | Alto | S |
| 5 | C4: normalizar antes de validar; validar tipos con JSON Schema y devolver `field_errors` | Medio | S |
| 6 | `kill_on_drop(true)` en el shell, y a medio plazo bwrap / landlock opcional | Medio | XS → M |
| 7 | Compactación por tokens que respete los pares tool_call / tool y genere un handoff estructurado; persistir el plan y el paso actual en SQLite | Medio | M |
| 8 | Reactivar el crítico con un prompt ajustado (o quitarlo) e implementar un `AgentHook` de trazas JSONL por paso | Medio | M |

Con 1–6 hechos (unos 2 días), la nota sube a unos **16–17/30**. Con 7–8, a unos **21/30**.

---

## Remediación (misma fecha, rama `dev`)

### Corregido

| Hallazgo | Cambio | Test de regresión |
|---|---|---|
| C1 lecturas paralelas | `execute_parallel` devuelve los resultados en el orden de entrada y pasa por `execute_single` (scope, alias, validación, timeout, logs). El loop empareja cada resultado por índice. Caché indexada por herramienta + argumentos completos, invalidada tras cada escritura o `shell_command` | `harness_protocol::parallel_reads_pair_results_with_their_calls`, `read_cache_is_keyed_per_file`, `write_invalidates_read_cache`; `harness_regressions::execute_parallel_*` |
| C1 protocolo | Toda `tool_call` recibe un id único antes de registrarse y exactamente un mensaje `Tool` con ese id, en orden. Esto incluye las llamadas denegadas, canceladas, saltadas por hook, repetidas o cortadas por el modo plan. Los avisos del harness van después de los resultados. Se elimina la ruta `all_loops`, que dejaba `tool_calls` sin respuesta | `assert_tool_protocol` en los 9 tests de `harness_protocol` |
| Scope en paralelo | Antes `execute_parallel` ignoraba `allowed_tools`: era posible saltarse la restricción por modo | `execute_parallel_enforces_allowed_tools` |
| C2 LoopGuard | Se reinicia por turno, con un presupuesto de 150 ejecuciones por turno (`with_tool_budget`) que ahora **detiene** el loop (`terminated_reason = ToolBudgetExceeded`). Solo cuenta como duplicado si se repiten la entrada **y** la salida, así que leer → editar → releer ya no da falso positivo. El registro se guarda aunque se detecte un bucle | `loop_guard::tests::*`, `many_tool_calls_do_not_trigger_loop_guard`, `tool_budget_stops_the_loop` |
| C3 sandbox | Normaliza `..` léxicamente y canonicaliza el ancestro existente (con symlinks) antes de comprobar el prefijo, y devuelve la ruta verificada. La copia de `lazyllm-app` pasa a ser un re-export. El `TypedTool` de `file_replace` ya usa el sandbox | `sandbox::tests::*` (6), `write_file_rejects_traversal_through_missing_dir` |
| C4 validación | Se normaliza antes de validar | `read_file_accepts_path_alias` |
| C5 suite rota | Delimitador cerrado. `cargo test --workspace` vuelve a compilar | — |
| Shell huérfano | `kill_on_drop` + `process_group(0)` + `killpg` al soltar el proceso (cubre los dos timeouts, el propio y el del executor) | `shell_timeout_kills_process_group` |
| Permisos | Sin listener de UI se deniega al momento, en vez de esperar 120 s. El timeout es configurable (`with_permission_timeout`). El test que tardaba 120 s ahora tarda 0,2 s | `denied_write_still_answers_the_call`, `permission_timeout_answers_the_call` |
| Compactación | El corte ya no separa un `tool_call` de sus resultados | — |
| Trazas | `AGENT_TOOL_RESULT id/tool/is_error/chars` por llamada, y `TOOL_DONE` también en la ruta paralela | — |
| `git diff` de escrituras | Asíncrono y relativo a la raíz del proyecto (`git -C root`) | — |

Todos los tests nuevos de `lazyllm-tools` fallan con el código anterior (comprobado con `git stash`) y pasan con el nuevo.

### Verificación

- `cargo test --workspace`: ✅ todo en verde (más 25 tests nuevos).
- Capa A headless: ✅.
- Capa B headless (`qwen3:4b`):
  - 10 lecturas en paralelo → respuesta 55, **0** avisos del guard (antes 9), 10 `TOOL_DONE` (antes 0) y 10 ids únicos en orden.
  - write → read → replace → read → la segunda lectura devuelve el contenido nuevo ("two").
  - `write_file` con `nope/../../escaped.txt` y con `../escaped2.txt` → ambos bloqueados, ningún archivo fuera de la raíz.
  - `sleep 41.77 | cat` con timeout de 2 s → "timed out (process killed)", **0** procesos huérfanos.

### Nueva puntuación: 15 / 30

| Criterio | Antes | Ahora | Motivo |
|---|---|---|---|
| 2.1 Validación | 1 | 2 | Alias aplicados, misma validación en paralelo |
| 3.2 Middleware | 1 | 2 | Permisos y hooks cubren todas las rutas, protocolo completo |
| 4.2 Límites | 2 | 3 | Guard fiable, presupuesto de herramientas con parada real |
| Resto | — | igual | — |

### Pendiente para llegar a producción (en orden)

1. **3.1** Aislamiento del sistema operativo para `shell_command` (bwrap/landlock opcional) y red desactivada por defecto.
2. **2.3** Reactivar `CriticAgent` con un prompt ajustado, o eliminarlo junto con `ReplannerAgent`.
3. **1.2** Compactación por tokens (según el límite del modelo) con un handoff estructurado.
4. **1.1** Persistir el plan y el paso actual en SQLite para poder reanudar.
5. **4.1** Trazas JSONL por paso con `trace_id` (a través de un `AgentHook`), y ruta y nivel de log configurables.
6. Validación de tipos con JSON Schema y `field_errors` estructurados.
