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
- **API keys:** keychain del SO (`keyring`), nunca en texto plano.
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
| `bin/main.rs` | ventana iced mínima (placeholder) | ✅ |
| `src/lib.rs` | exports de la librería | ✅ |
| `src/model.rs` | tipos: Word, Segment, Clip, Job, JobStatus | ✅ |
| `src/paths.rs` | data dir por SO, tools, clips, `Platform` testeable | ✅ 5 tests |
| `src/ffmpeg.rs` | resolve (override → tools → PATH) + doctor (libass, libx264) | ✅ 4 tests |
| `src/config.rs` | `SecretStore` + `Keychain` + `MemoryStore` + `LlmProvider` | ✅ 2 tests |
| `src/transcribe.rs` | `transcribe_file(key, path) -> Vec<Word>` | ⚠️ sin tests (red) |
| `src/select.rs` | `select_heuristic` + `select_with_llm` (4 proveedores) | ✅ 3 tests |
| `src/render.rs` | matemática de crop 9:16: par/impar, clamp, centrado por X | ✅ 9 tests |
| `src/subtitle.rs` | generador `.ass`: cues por palabra, timestamps, escape | ✅ 9 tests |
| `tests/ffmpeg_integration.rs` | crop → 1080×1920 real, ASS quemado | ✅ 3 tests |
| `examples/yunet_spike.rs` | spike de YuNet: 2 caras detectadas, 19 ms/frame | ✅ |

`cargo test`: **36 en verde**. `cargo clippy --all-targets` y `cargo fmt` limpios.

### Bugs encontrados y corregidos

- **`keyring` sin features compilaba el store `mock`**: en macOS y Windows las
  API keys se "guardaban" en memoria y se perdían. `set_password` devolvía `Ok`
  mintiendo. Corregido con `apple-native` / `windows-native` /
  `linux-native-sync-persistent`.
- **El escape de ASS duplicaba la barra** y dejaba las llaves sin escapar.
- **Desborde `u32`** en el cálculo del crop vertical (`saturating_sub`).

## Próximos pasos (en orden)

### 1. `render_clip`: el runner que escribe el mp4 (PRÓXIMO)

Unir `render::centered_crop` + `subtitle::build_ass` + `ffmpeg::resolve` en una
función que genere el archivo:

```rust
pub fn render_clip(
    ffmpeg: &Path,
    source: &Path,
    segment: &Segment,
    words: &[Word],
    out: &Path,
    appearance: &Appearance,  // crop (config clásica vs 9:16)
) -> anyhow::Result<RenderReceipt>
```

- `-ss` **antes** de `-i` (seek rápido) y `-t` con la duración.
- Escribir el `.ass` en un temp dir, pasarlo con el filtro `ass=`.
- `-c:v libx264 -preset medium -crf 19 -c:a aac -movflags +faststart`.
- Devolver un **recibo** (dimensiones, duración, ruta del ass) para que el test
  de integración lo verifique, en vez de confiar en que "salió 0".

### 2. Runner mínimo (CLI)

`cargo run -- input.mp4` → transcribir → `select_heuristic` → `render_clip` por
segmento → clips + JSON en `paths::clips_dir()`. Permite probar el pipeline
completo sin tocar la UI.

### 3. Verificación end-to-end

Con una key de AssemblyAI real + un video local. (Requiere key del usuario.)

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

### 5. Después (no bloquea el prototipo)

- CI matrix (`cargo check` en windows/macos/ubuntu) — **debería adelantarse**,
  hoy no hay nada que verifique que Windows compile.
- `download.rs`: YouTube vía `yt-dlp`.
- Pantalla de setup (keys + doctor de ffmpeg).
- UI de progreso + lista de jobs.
- Empaquetado: instaladores por SO + GitHub Releases.

## Fuera de alcance (por ahora)

YouTube, B-roll, transiciones, templates de subtítulos, MCP, iOS, encode por
GPU (ffmpeg de ffmpeg-sidecar no trae videotoolbox en Mac).
