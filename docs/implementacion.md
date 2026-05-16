# Implementación: LazyLLM Context Manager

## Cambios Realizados (Fase A - Configuración Base)

### 1. lazyllm.toml
- timeout: 30 → 300 segundos
- max_tokens: 2048 → 8192
- Nueva sección [session] con max_context_tokens=32768, auto_compact_threshold=0.7, token_strategy="summarize"

### 2. src/domain/config.rs
- max_context_tokens: 4096 → 32768
- auto_compact_threshold: 0.8 → 0.7
- token_strategy: "truncate" → "summarize"
- timeout: 30 → 300

### 3. src/infrastructure/llm/ollama.rs
- Añadido método `new_with_timeout(base_url, model, timeout_secs)` para usar timeout configurable

## SummarizeStrategy (Nuevo)

### Algoritmo
1. Preserva system prompt original
2. Preserva últimos N mensajes (default: 2)
3. Comprime mensajes intermedios:
   - Tool results → formato compacto [tool_name: preview...]
   - User+Assistant pairs → resumen "→user_preview ⇒ assistant_preview"
   - Mensajes huérfanos → "Asked: preview" o "Response: preview"
4. Los mensajes comprimidos se convierten a role=System con prefijo [COMPACT]

### Ejemplo
```
Input:  [S, U1, A1, U2, A2, U3, A3] con tokens > max
Output: [S, <COMPACT U1+A1>, <COMPACT U2+A2>, U3, A3]
```

## Estado de la sesión del modelo

El "congelamiento" ocurre porque:
1. **Timeout 30s** expira antes de que modelos grandes terminen de razonar
2. **Contexto 8K** se llena rápido con system prompt (~2500 tokens)
3. **TruncateStrategy** corta mensajes en lugar de resumirlos
4. **System prompt inflado** (>2000 tokens) consume mucho del contexto disponible

Con los cambios implementados:
- Timeout de 300s permite que modelos grandes completen su razonamiento
- Contexto de 32K da más espacio para conversaciones largas
- SummarizeStrategy mantiene el contexto comprimiendo en lugar de truncar

## Pendientes para Fase B (Completos)

### B5: System Prompt Slimming
Reducir `build_conversation_messages()` para no incluir bloques pesados innecesariamente.

### B6: UI Feedback
Añadir indicador visual cuando se activa compactación progresiva (icono sync).
