# FreeReels — Plan, estado y próximos pasos

> Documento de handoff. Si entrás a este repo sin contexto, leé este archivo
> junto con el `AGENTS.md` de la raíz y `docs/TESTING.md`.

## Idea general

FreeReels es una app de escritorio **open source y minimalista** que convierte
videos largos en clips verticales 9:16 con subtítulos quemados — una
reimplementación chica del concepto de *OpusClip / SupoClip*.

## Decisiones tomadas (fijas)

- **Rust** (edition 2024), un solo binario nativo multiplataforma (Windows/macOS/Linux).
- **UI:** iced 0.14 (no egui, no Slint).
- **Video:** ffmpeg vía [`ffmpeg-sidecar`](https://docs.rs/crate/ffmpeg-sidecar/latest) (auto-descarga el binario por SO).
- **Descarga:** yt-dlp (crate `yt-dlp`) — *diferido*.
- **Transcripción:** AssemblyAI (HTTP).
- **Selección:** LLM (OpenAI/Anthropic/Google/Ollama) + fallback heurístico.
- **Crop por cara:** **YuNet** (ONNX, MIT, 232 KB) vía `tract-onnx`. Rust puro,
  sin libs nativas, ~19 ms/frame. No usamos MediaPipe ni Haar.
- **API keys:** keychain del SO (`keyring`) en release; en debug, archivo 0600.
- **Sin servidor, sin base de datos, sin auth, sin billing.**
- **Suscripción del usuario:** OpenAI permite oficialmente usar el plan de
  ChatGPT ("Sign in with ChatGPT", OAuth + PKCE + loopback, pensado para apps
  open-source locales). Anthropic **lo prohíbe** para terceros: Claude va solo
  con API key.

## Estructura

**Lógica en la librería, UI en el binario.** Es el cambio de arquitectura
más importante del último tramo, y la razón es concreta: los tests de
integración no pueden importar un binario, y una futura versión wasm tampoco.

```
src/lib.rs     model  paths  ffmpeg  config  transcribe  select  render  subtitle
bin/main.rs    UI iced
tests/         integración contra ffmpeg real
assets/models/ YuNet
examples/      spikes (yunet_spike)
```

## Estado actual (verificado)

| Archivo | Qué es | Estado |
|---|---|---|
| `Cargo.toml` | deps iced, serde, anyhow, keyring (con features), reqwest, tokio | ✅ |
| `bin/main.rs` | UI iced: picker, setup, candidatos, progreso, clips | ✅ |
| `src/lib.rs` | exports de la librería | ✅ |
| `src/model.rs` | tipos: Word, Segment, Clip, Job, JobStatus | ✅ |
| `src/config.rs` | `SecretStore` + `Keychain` + `FileStore` dev + `MemoryStore` | ✅ 5 tests |
| `src/transcribe.rs` | `parse_transcript` + `Transcriber` + `AssemblyAi` + errores de API | ✅ 14 tests |
| `src/select.rs` | heurística + candidatos por todo el video + LLM + chunking | ✅ 18 tests |
| `src/render.rs` | crop 9:16 + `clip_timing` + filtros + `render_clip` | ✅ 25 tests |
| `src/subtitle.rs` | generador `.ass`: cues por palabra, timestamps, escape | ✅ 9 tests |
| `src/pipeline.rs` | preparar candidatos → render de elegidos → `job.json` | ✅ 7 tests |
| `src/chatgpt.rs` | Sign in with ChatGPT (OAuth/PKCE) + Responses API, modelo sol | ✅ 16 tests |
| `src/app.rs` | estado iced: setup, análisis, candidatos, progreso, clips | ✅ 33 tests |
| `src/ffmpeg.rs` | `exec`, doctor, metadata, extracción de audio | ✅ 16 tests |
| `src/paths.rs` | rutas por SO + `slugify` + nombres de clips | ✅ 12 tests |
| `tests/ffmpeg_integration.rs` | crop real, ASS, audio, pipeline, píxeles | ✅ 9 tests |
| `examples/yunet_spike.rs` | spike de YuNet: 2 caras detectadas, 19 ms/frame | ✅ |

`cargo test`: **165 en verde** (156 unitarios + 9 de integración). `cargo clippy
--all-targets` y `cargo fmt` limpios.

### Bugs encontrados y corregidos

- **`keyring` sin features compilaba el store `mock`**: en macOS y Windows las
  API keys se "guardaban" en memoria y se perdían. `set_password` devolvía `Ok`
  mintiendo. Corregido con `apple-native` / `windows-native` /
  `linux-native-sync-persistent`.
- **El escape de ASS duplicaba la barra** y dejaba las llaves sin escapar.
- **Desborde `u32`** en el cálculo del crop vertical (`saturating_sub`).
- **`MarginV` multiplicado por la altura** (`260 * 1920 = 499200`): los
  subtítulos se renderizaban fuera de cuadro y ffmpeg salía con 0. Detectado
  recién al mirar un frame; ahora hay un test de píxeles.
- **La app nunca disparaba `Boot`**: `iced::application` arrancaba con
  `State::default` y sin la `Task` inicial, así que el doctor de ffmpeg (y la
  lectura de la key) no corrían nunca. La UI decía "ffmpeg sin verificar" para
  siempre. Se arregló con `app::boot()` devolviendo `(State, Task)`.
- **Escape del filtro `ass`**: una sola barra no alcanza porque el filtergraph y
  el parser de opciones consumen una cada uno. Con `:` en la ruta el argumento
  se partía. Se usan tres barras y hay test con todos los caracteres especiales.
- **Errores de AssemblyAI sin motivo**: `error_for_status()` descartaba el
  cuerpo y el polling devolvía un texto genérico. Ahora el mensaje incluye el
  HTTP, una pista (401/402/413/429) y el `error` de la API.
- **Upload multipart a AssemblyAI**: `/v2/upload` espera los bytes crudos con
  `Content-Type: application/octet-stream`, no `multipart/form-data`. Mandábamos
  multipart y AssemblyAI guardaba el sobre MIME: la transcripción fallaba con
  "File type application/octet-stream (data)". El m4a además se escribe con
  `+faststart` (`moov` al principio) y hay un test con servidor local que
  verifica cuerpo crudo y content-type.
- **Diálogos del llavero en macOS**: cada recompilación cambia la firma del
  binario y macOS vuelve a pedir permiso al leer un secreto; "Siempre permitir"
  no sobrevive al rebuild. Además cada análisis releía la key del llavero. Ahora
  la key y la sesión de ChatGPT se leen una vez y se conservan en memoria, y
  las builds de debug usan `FileStore` (archivo 0600) en vez del keychain.
  `FREEREELS_SECRETS=keychain` permite probar el camino del llavero.

## Próximos pasos (en orden)

### 1. Verificación real con key (T10/T11 del MVP)

Lo único que falta para cerrar el MVP: correr la app con una key de AssemblyAI
real y un video de 2-3 min, revisar el checklist de `docs/TESTING.md` (sync
±150 ms, encuadre, audio, tamaño) y después con un podcast de 10-15 min para
medir tiempo y costo. **Requiere una key del usuario.**

### 2. Endurecer el login de ChatGPT

El flujo OSS oficial (registro dinámico, PKCE, loopback, refresh y Responses
API con `store: false`) ya está implementado en `chatgpt.rs`. Falta:
- validar la **firma** del ID token contra el JWKS de OpenAI (hoy se validan
  emisor, audiencia, expiración y nonce);
- probar el login real con una cuenta Plus/Pro, incluida la selección de
  candidatos en un video de 2 h;
- permitir fijar el modelo a mano (hoy elige el `sol` más nuevo).

### 3. CI matrix

`cargo check --all-targets` en windows/macos/ubuntu + `cargo test`. Es **el**
test que hoy no tenemos: nada verifica que el código `#[cfg(windows)]` compile
ni que las rutas sean válidas fuera de macOS.

### 4. `face.rs`: crop por cara con YuNet

El spike está hecho; falta promoverlo a módulo. El algoritmo a portar (de
SupoClip, leído de `backend/src/media/reframing.py`):

1. Muestrear frames a ~3 fps por pipe de ffmpeg.
2. YuNet por frame → elegir la cara dominante (mayor área, estable).
3. Filtro mediano → deadzone → spring críticamente amortiguado → simplificar a
   ≤90 keyframes → expresión `if(lt(t\,...))` para `crop=...:x='...'`.

**Antes del render, decidir:** un solo hablante (crop que sigue la cara) vs.
pan entre dos personas. Lo primero cubre la mayoría de podcasts. **No
promediar caras** — es el error que hace que SupoClip se vea mal en dos-shots.

### 4. Después (no bloquea el prototipo)

- `download.rs`: YouTube vía `yt-dlp`.
- Empaquetado: instaladores por SO + GitHub Releases.
- Auto-descarga de ffmpeg (hoy se usa el del sistema o `FREEREELS_FFMPEG`).
- Cache de transcript por hash del video (hoy `job.json` ya guarda el
  transcript de la corrida, pero no se reutiliza entre corridas).

## Fuera de alcance (por ahora)

YouTube, B-roll, transiciones, templates de subtítulos, MCP, iOS, encode por
GPU (ffmpeg de ffmpeg-sidecar no trae videotoolbox en Mac).
