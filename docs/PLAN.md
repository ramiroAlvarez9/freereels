# FreeReels — Plan, estado y próximos pasos

> Documento de handoff. Si entrás a este repo sin contexto, leé este archivo
> junto con el `AGENTS.md` de la raíz.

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
- **API keys:** keychain del SO (`keyring`), nunca en texto plano.
- **Sin servidor, sin base de datos, sin auth, sin billing.**

## Objetivo inmediato: prototipo rústico funcional

Flujo mínimo que "funciona", imitando la arquitectura de SupoClip pero sin lo accesorio:

```
archivo local → AssemblyAI → heurística → ffmpeg (crop 9:16 + subtítulos) → clips en carpeta
```

Cortado por ahora: YouTube, LLM (ya hay código, falta conectarlo), UI pulida,
colas de jobs, base de datos.

## Estado actual (verificado: `cargo build` y `cargo test` en verde)

| Archivo | Qué es | Estado |
|---|---|---|
| `Cargo.toml` | deps: iced, serde, anyhow, keyring, reqwest, tokio | ✅ |
| `src/main.rs` | ventana iced mínima (placeholder) | ✅ |
| `src/model.rs` | tipos: Word, Segment, Clip, Job, JobStatus | ✅ |
| `src/config.rs` | keys en keyring + `LlmProvider` + `Settings` | ✅ |
| `src/transcribe.rs` | `transcribe_file(key, path) -> Vec<Word>` | ✅ |
| `src/select.rs` | `select_heuristic` + `select_with_llm` (4 proveedores) | ✅ 3 tests |

## Próximos pasos (en orden)

### 1. `src/render.rs` — prioridad máxima, el núcleo que falta

Exponer algo como:

```rust
pub fn render_clip(source: &Path, segment: &Segment, words: &[Word], out: &Path) -> anyhow::Result<()>
```

Decisiones de implementación ya tomadas:

- **ffmpeg:** `ffmpeg_sidecar::command::ffmpeg_command()` + `download::auto_download()` si falta el binario.
- **Crop vertical** (sirve para cualquier aspect ratio):
  `scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920`
- **Recorte temporal:** `-ss <start>` antes de `-i` (seek rápido) + `-t <duración>`.
- **Subtítulos:** generar un `.ass` desde los `Word` del segmento (restando `segment.start_ms`), quemarlo con el filtro `ass=subs.ass` (libass incluida en los builds estáticos de ffmpeg).
- **Codec:** `-c:v libx264 -preset fast -crf 20 -c:a aac -y`.

Verificable localmente: generar un video de prueba (`ffmpeg -f lavfi -i testsrc=...`)
y comprobar que sale un clip 1080x1920 con subtítulos.

### 2. Runner mínimo

Encadenar secuencialmente: leer archivo → `transcribe_file` → `select_heuristic` →
`render_clip` por segmento → escribir clips + JSON. Puede ser un CLI
(`cargo run -- input.mp4`) o cablear el botón "Generar" de `main.rs` con un hilo `tokio`.

### 3. Verificación end-to-end

Con una key de AssemblyAI real + un video local, confirmar que salen los clips.
(Requiere key del usuario.)

### 4. Después (mejoras, no bloquean el prototipo)

- `download.rs`: YouTube vía `yt-dlp`.
- Pantalla de setup (ingresar keys por UI; `config.rs` ya está).
- UI de progreso + lista de jobs.
- Empaquetado: instaladores por SO + GitHub Releases.

## Fuera de alcance (por ahora)

YouTube, selección por LLM (código listo, falta conectarlo), B-roll, transiciones,
templates de subtítulos, MCP, iOS.
