# Estrategias para enviar imágenes a Modelos LLM

Guía de implementación para desarrolladores que necesitan enviar imágenes a APIs de LLMs multimodales (GPT-4o, Claude, Gemini, LLaVA, etc.).

---

## 1. Base64 directo en JSON

La imagen se codifica a Base64 y se incrusta directamente en el payload JSON del request.

### Cómo funciona

```python
import base64, requests

with open("foto.jpg", "rb") as f:
    b64 = base64.b64encode(f.read()).decode("utf-8")

payload = {
    "model": "gpt-4o",
    "messages": [{
        "role": "user",
        "content": [
            {"type": "text", "text": "Describe esta imagen."},
            {"type": "image_url", "image_url": {"url": f"data:image/jpeg;base64,{b64}"}}
        ]
    }]
}

requests.post(
    "https://api.openai.com/v1/chat/completions",
    headers={"Authorization": "Bearer ..."},
    json=payload
)
```

### Ejemplo en Rust (reqwest + base64)

```rust
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;

let image_bytes = std::fs::read("foto.jpg")?;
let b64 = STANDARD.encode(&image_bytes);
let data_uri = format!("data:image/jpeg;base64,{}", b64);

let payload = json!({
    "model": "gpt-4o",
    "messages": [{
        "role": "user",
        "content": [
            {"type": "text", "text": "Describe esta imagen."},
            {"type": "image_url", "image_url": {"url": data_uri}}
        ]
    }]
});

let client = reqwest::Client::new();
let resp = client
    .post("https://api.openai.com/v1/chat/completions")
    .bearer_auth("...")
    .json(&payload)
    .send()
    .await?;
```

### Ventajas

- **Sencillez**: No requiere infraestructura externa ni pasos adicionales.
- **Atomicidad**: La imagen viaja en la misma petición, sin dependencia de servicios externos.
- **Portabilidad**: Funciona con cualquier API que acepte data URIs.

### Desventajas

- **Inflado +33 %**: Base64 aumenta el tamaño de la imagen en ~33 %.
- **Límites de payload**: APIs como OpenAI (~20 MB) o Anthropic (~5 MB) rechazan peticiones grandes.
- **Latencia extra**: Codificar/decodificar imágenes grandes consume CPU.

### Cuándo usarlo

- Prototipos y pruebas rápidas.
- Imágenes pequeñas (< 500 KB).
- Cuando no quieres gestionar almacenamiento externo.

---

## 2. URL de imagen alojada externamente

La imagen se sube a un storage (S3, Cloudinary, servidor propio) y se pasa la URL pública.

### Cómo funciona

```python
import requests

# Paso 1: Subir imagen a S3/Cloudinary (ejemplo con pre-signed URL)
with open("foto.jpg", "rb") as f:
    upload_resp = requests.put(
        "https://s3.amazonaws.com/mi-bucket/foto.jpg",
        data=f.read()
    )

# Paso 2: Usar la URL en el request al LLM
payload = {
    "model": "gpt-4o",
    "messages": [{
        "role": "user",
        "content": [
            {"type": "text", "text": "Describe esta imagen."},
            {"type": "image_url", "image_url": {"url": "https://s3.amazonaws.com/mi-bucket/foto.jpg"}}
        ]
    }]
}

requests.post(
    "https://api.openai.com/v1/chat/completions",
    headers={"Authorization": "Bearer ..."},
    json=payload
)
```

### Ventajas

- **Sin inflado**: La imagen no se codifica, se envía solo la URL (~50 bytes).
- **Reutilización**: La misma URL sirve para múltiples peticiones sin re-subir.
- **Respeta límites de API**: El payload es mínimo.

### Desventajas

- **Dependencia externa**: Necesitas un bucket S3, Cloudinary, o servidor HTTP.
- **Gestión de accesos**: URLs deben ser accesibles públicamente o con tokens.
- **Latencia del upload**: La subida inicial puede ser lenta para imágenes grandes.

### Cuándo usarlo

- Producción con imágenes medianas/grandes.
- Cuando necesitas enviar la misma imagen a múltiples modelos.
- Aplicaciones que ya usan almacenamiento cloud.

---

## 3. Multipart/form-data con archivo binario

La imagen se envía como archivo binario en una petición multipart, sin codificar a Base64.

### Cómo funciona

```python
import requests

with open("foto.jpg", "rb") as f:
    resp = requests.post(
        "https://api.openai.com/v1/chat/completions",
        headers={"Authorization": "Bearer ..."},
        files={
            "file": ("foto.jpg", f, "image/jpeg")
        },
        data={
            "model": "gpt-4o",
            "messages": '[{"role":"user","content":"Describe esta imagen."}]'
        }
    )
```

> **Nota**: No todas las APIs soportan multipart para el endpoint de chat. OpenAI lo permite en el endpoint `/v1/chat/completions` con el parámetro `file`. Verifica la documentación de tu proveedor.

### Ventajas

- **Sin inflado**: La imagen viaja en binario, sin overhead de Base64.
- **Eficiencia**: Menor uso de CPU y ancho de banda.
- **Streaming**: Algunos clientes permiten streaming del archivo sin cargarlo completo en memoria.

### Desventajas

- **Soporte limitado**: No todos los proveedores lo soportan en endpoints de chat.
- **Complejidad**: Los SDKs suelen abstraerlo, pero manualmente es más verboso.
- **Debugging**: Más difícil inspeccionar peticiones multipart que JSON.

### Cuándo usarlo

- APIs que lo soportan nativamente (OpenAI, Anthropic).
- Imágenes muy grandes donde Base64 sería prohibitivo.
- Cuando la latencia de red es crítica y quieres evitar el overhead de codificación.

---

## Tabla comparativa

| Estrategia         | Overhead tamaño | Latencia codificación | Complejidad | Límite payload | Reutilización |
|---------------------|-----------------|------------------------|-------------|----------------|---------------|
| Base64 en JSON      | +33 %           | Media                  | Baja        | Afectado       | No            |
| URL externa         | ~0 %            | Upload inicial         | Media       | No afectado    | Sí            |
| Multipart binario   | ~0 %            | Ninguna                | Media-Alta  | No afectado    | No            |

---

## Recomendaciones por caso de uso

### Prototipo / MVP

Usa **Base64 en JSON**. Es la opción más rápida de implementar y funciona con cualquier API multimodal.

### Producción con imágenes < 1 MB

**Base64 en JSON** sigue siendo aceptable. El overhead del 33 % es manejable para payloads pequeños.

### Producción con imágenes > 1 MB

**URL externa** es la mejor opción. Evita problemas de límites de API y permite reutilizar imágenes.

### Latencia crítica + imágenes grandes

**Multipart binario** si la API lo soporta. Reduce overhead de codificación y ancho de banda.

### Múltiples imágenes por petición

**URL externa** es la única viable. Las APIs suelen limitar el tamaño total del payload, y múltiples Base64 lo explotan rápidamente.

---

## Integración con LazyLLM

LazyLLM ya detecta extensiones de imagen en el módulo `context/analyzer.rs`. Actualmente soporta:

- `.jpg`, `.jpeg`, `.png`, `.gif`, `.webp`, `.bmp`, `.svg`

### Posible implementación futura

1. **Detección automática de tamaño**: Si la imagen es < 500 KB → Base64 en JSON. Si es mayor → advertir al usuario o usar URL externa.
2. **Endpoint de upload local**: LazyLLM podría exponer un servidor HTTP local para servir imágenes como URLs temporales a los LLMs.
3. **Compresión previa**: Redimensionar/comprimir imágenes antes de codificar para reducir el overhead de Base64.
4. **Caché de Base64**: Evitar re-codificar la misma imagen si se usa en múltiples peticiones.

---

## Referencias

- [OpenAI Vision API](https://platform.openai.com/docs/guides/vision)
- [Anthropic Claude Vision](https://docs.anthropic.com/en/docs/build-with-claude/vision)
- [Google Gemini Vision](https://ai.google.dev/gemini-api/docs/vision)
- [Ollama Multimodal Models](https://ollama.com/blog/vision-models)
- [RFC 2397 - The "data" URL scheme](https://datatracker.ietf.org/doc/html/rfc2397)
- [MDN Base64 encoding](https://developer.mozilla.org/en-US/docs/Glossary/Base64)
