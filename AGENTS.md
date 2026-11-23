# AGENTS.md — FreeReels

Guía para agentes de IA (y colaboradores) que trabajan en este repositorio.

## Qué es este proyecto

FreeReels es una **app de escritorio open source y minimalista** que convierte
videos largos (podcasts, entrevistas, charlas, streams) en **clips verticales
9:16** con subtítulos quemados. Es una reimplementación chica y enfocada del
concepto de *OpusClip / SupoClip*.

Es **intencionalmente mínima**: un solo binario nativo, sin backend, sin base de
datos tipo servidor, sin autenticación, sin billing, sin app web.

**No-objetivos (no agregar):** frontend web, cuentas/billing, B-roll de stock,
paquetes de transiciones, marketplace de templates de subtítulos, servidor MCP,
app iOS, modo multi-usuario con servidor. Si una feature requiere un servidor o
un segundo proceso, está fuera de alcance.

## Stack tecnológico

- **Rust** (edition 2024) — binario nativo único, multiplataforma (Windows / macOS / Linux).
- **iced 0.14** — framework de UI (arquitectura Elm: State / Message / view / update).
  Elegido sobre egui (decisión: se prefirió arquitectura retained) y Slint (licencia GPL).
- **ffmpeg** vía [`ffmpeg-sidecar`](https://docs.rs/crate/ffmpeg-sidecar/latest) — crop a 9:16,
  quemar subtítulos, encode. Descarga el binario correcto por plataforma en el primer arranque.
- **yt-dlp** vía el crate [`yt-dlp`](https://github.com/boul2gom/yt-dlp) — descarga desde YouTube/URLs; auto-instala yt-dlp + deps.
- **reqwest** — cliente HTTP para AssemblyAI y las APIs de LLM.
- **keyring** — guarda las API keys en el keychain del SO (Keychain de macOS / Credential Manager / Secret Service), nunca en texto plano.
- **tokio** — runtime async + cola de jobs en background.
- **serde / serde_json** — config, metadatos, payloads de API.
- **anyhow / thiserror** — manejo de errores.

## Arquitectura (un solo proceso)

```
       ┌─────────────────────────────────────────────┐
       │  UI (iced) — pantalla setup, lista de jobs, │
       │              clips generados                │
       └──────────────────┬──────────────────────────┘
                          │ Messages / Commands (iced)
       ┌──────────────────▼──────────────────────────┐
       │  Estado de la app (app.rs)                  │
       └──────────────────┬──────────────────────────┘
                          │ lanza job en background
       ┌──────────────────▼──────────────────────────┐
       │  Pipeline (jobs.rs) corre sobre tokio       │
       │  download → transcribe → select → render    │
       └──────────────────┬──────────────────────────┘
                          │
       ┌──────────────────▼──────────────────────────┐
       │  Externos: yt-dlp, ffmpeg, AssemblyAI, LLM  │
       └─────────────────────────────────────────────┘
```

Estructura de módulos. **La lógica vive en la librería (`src/lib.rs`); el
binario solo arma la UI.** Los tests de integración y una futura versión wasm
solo pueden importar una librería, nunca un binario.

```
src/lib.rs            # exports de la librería
src/model.rs          # tipos compartidos (Word, Segment, Clip, Job, Settings)
src/paths.rs          # TODO rutas del app (data dir, tools, clips)
src/ffmpeg.rs         # resolver+verificar el binario; doctor de capacidades
src/config.rs         # SecretStore trait, Keychain, MemoryStore, LlmProvider
src/transcribe.rs     # AssemblyAI: upload + poll + timestamps por palabra
src/select.rs         # LLM (OpenAI/Anthropic/Google/Ollama) + heurística
src/render.rs         # matemática de crop 9:16 (puro, sin IO)
src/subtitle.rs       # generador .ass por palabra (puro, sin IO)
bin/main.rs           # UI iced: estado, Message, view, update
tests/                # integración con ffmpeg real y fixtures
assets/models/        # YuNet (ONNX, MIT) para el crop por cara
examples/             # spikes, no forman parte del producto
```

**Faltan todavía:** `jobs.rs` (cola en memoria), `download.rs` (yt-dlp),
`face.rs` (tracking YuNet), `app.rs` (estado iced separado de la vista).

**Decisión tomada:** el crop por detección de cara **se hace con YuNet**
(ONNX vía `tract-onnx`, Rust puro, ~19 ms/frame, modelo de 232 KB embebido en
`assets/models/`). No usamos MediaPipe ni Haar. El recorte de seguimiento se
trabaja después; el prototipo arranca con crop centrado.

## El pipeline (núcleo)

1. **Entrada** → URL de YouTube (yt-dlp) o archivo local.
2. **Transcribir** → AssemblyAI, timestamps por palabra.
3. **Seleccionar** → el LLM elige los segmentos. **La duración la decide el
   LLM**: no hay rango impuesto. `select::sanitize_segments` solo descarta
   basura (rangos invertidos, tiempos fuera del video) y deduplica solapados.
   Fallback heurístico si no hay key de LLM.
4. **Renderizar** → ffmpeg hace crop a 9:16 (`render.rs` + `subtitle.rs`) y
   quema subtítulos sincronizados por palabra (ASS vía libass).
5. **Exportar** → los clips se escriben en `paths::clips_dir()`; metadatos en JSON.

## API keys (pantalla de setup)

En el primer arranque la app muestra una pantalla de setup. El usuario ingresa
sus keys y se guardan en el **keychain del SO** (`keyring`), no en disco.
Proveedores soportados:

- Transcripción: AssemblyAI.
- Selección (LLM): OpenAI, Anthropic, Google (Gemini) u Ollama (local).

⚠️ `keyring` **necesita features explícitas** (`apple-native`,
`windows-native`, `linux-native-sync-persistent`). Sin ellas compila el store
`mock`, que no persiste y hace que `set_password` devuelva `Ok` mintiendo.

Los tests usan `config::MemoryStore` (trait `SecretStore`), nunca el keychain
real.

## Testing

Ver [`docs/TESTING.md`](docs/TESTING.md). Resumen:

```bash
cargo test              # 33 unitarios + 3 de integración con ffmpeg
cargo test --lib        # solo los rápidos, sin ffmpeg
cargo clippy --all-targets   # debe quedar limpio
cargo fmt
```

Regla: **la lógica pura tiene unit test; lo que genera un comando externo tiene
test de integración.** Si un test necesita una API key, primero hay que separar
el parseo del transporte.

## Cómo compilar y correr

```bash
cargo run              # debug (corre bin/main.rs)
cargo build --release  # release
```

## Portabilidad

Objetivo: Windows y macOS. Convenciones obligatorias:

- **Nunca** construir rutas con strings ni `/`. Todo sale de `paths.rs` y se
  combina con `Path::join`.
- Rutas específicas por SO se implementan en `paths::Platform` como enum, para
  poder probar las tres plataformas desde una sola máquina.
- Los binarios externos van a `paths::tools_dir()`, **no** al lado del
  ejecutable (el `.app` de macOS es un bundle firmado; `Program Files` es de
  solo lectura).
- Código por plataforma va detrás de `#[cfg(...)]` y debe compilar (ver
  `cargo check`); hoy no hay CI que lo verifique en Windows.


## Convenciones

- `cargo fmt` y `cargo clippy` limpios antes de commitear.
- Rust: indentación de 4 espacios, `snake_case`, type hints donde sea práctico.
- Módulos chicos y de una sola responsabilidad; un cambio lógico por commit.
- No agregar una dependencia sin necesidad concreta (el minimalismo es una feature).

## Estado actual / hoja de ruta

El plan detallado y el estado preciso viven en [`docs/PLAN.md`](docs/PLAN.md).

Resumen:

- [x] Scaffold (proyecto Cargo, AGENTS.md).
- [x] Módulos: `model`, `config` (keyring), `transcribe` (AssemblyAI), `select` (LLM + heurística con tests).
- [x] Refactor a librería + binario (`src/lib.rs` + `bin/main.rs`).
- [x] `paths.rs` + `ffmpeg.rs`: rutas por SO y doctor de capacidades de ffmpeg.
- [x] `render.rs`: matemática de crop 9:16 (par/impar, clamping, centrado por X).
- [x] `subtitle.rs`: generador `.ass` con cues por palabra.
- [x] Tests: 33 unitarios + 3 de integración contra ffmpeg real.
- [x] Spike: YuNet corre en Rust puro (~19 ms/frame).
- [ ] Runner `render_clip`: unir `render` + `subtitle` y escribir el mp4 (PRÓXIMO PASO).
- [ ] Runner mínimo: archivo local → transcribir → seleccionar → renderizar.
- [ ] Verificación end-to-end con un video local.
- [ ] Después: `face.rs` (crop por cara con YuNet), `download.rs` (yt-dlp),
      pantalla de setup, UI de progreso, CI matrix, empaquetado.

**Objetivo inmediato:** prototipo rústico funcional (archivo local → AssemblyAI →
heurística → ffmpeg → clips). YouTube, LLM y UI pulida se agregan después.

## Licencia

Pendiente de definir — open source. Candidatas: MIT (permisiva) o AGPL-3.0
(copyleft, coherente con la herencia de SupoClip). Definir antes del primer release.
