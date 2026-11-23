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

Estructura de módulos planeada bajo `src/`:

- `main.rs` — punto de entrada; construye y ejecuta la app iced.
- `app.rs` — estado iced: `State`, `Message`, `view`, `update`.
- `config.rs` — selección de proveedor + lectura/escritura de keys en el keychain (keyring).
- `jobs.rs` — cola de jobs en memoria; reporte de progreso hacia la UI.
- `download.rs` — resolver entrada (URL de YouTube vía yt-dlp, o archivo local).
- `transcribe.rs` — AssemblyAI: upload + poll + timestamps por palabra.
- `select.rs` — selección de segmentos con LLM (OpenAI / Anthropic / Google / Ollama) + fallback heurístico.
- `render.rs` — ffmpeg: crop 9:16 centrado + subtítulos ASS + export.
- `model.rs` — tipos compartidos (Job, Clip, Segment, Word, Settings).

## El pipeline (núcleo)

1. **Entrada** → URL de YouTube (yt-dlp) o archivo local.
2. **Transcribir** → AssemblyAI, timestamps por palabra.
3. **Seleccionar** → el LLM elige 2-5 segmentos "virales" (15-45 s). Fallback heurístico si no hay key de LLM.
4. **Renderizar** → ffmpeg hace crop a 9:16 (crop centrado; el crop por detección de cara es una mejora futura) y quema subtítulos sincronizados por palabra (ASS vía libass).
5. **Exportar** → los clips se escriben en el directorio de datos de la app; metadatos en JSON.

## API keys (pantalla de setup)

En el primer arranque la app muestra una pantalla de setup. El usuario ingresa
sus keys y se guardan en el **keychain del SO** (`keyring`), no en disco.
Proveedores soportados:

- Transcripción: AssemblyAI.
- Selección (LLM): OpenAI, Anthropic, Google (Gemini) u Ollama (local).

## Cómo compilar y correr

```bash
cargo run              # debug
cargo build --release  # release
```

El primer arranque descarga ffmpeg (y yt-dlp on demand) al directorio de datos de la app.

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
- [x] Ventana iced mínima (placeholder).
- [ ] `render.rs` — ffmpeg: crop 9:16 + subtítulos ASS (PRÓXIMO PASO, núcleo del prototipo).
- [ ] Runner mínimo que ejecute: archivo local → transcribir → seleccionar → renderizar.
- [ ] Verificación end-to-end con un video local.
- [ ] Después: `download.rs` (yt-dlp), pantalla de setup, UI de progreso, empaquetado.

**Objetivo inmediato:** prototipo rústico funcional (archivo local → AssemblyAI →
heurística → ffmpeg → clips). YouTube, LLM y UI pulida se agregan después.

## Licencia

Pendiente de definir — open source. Candidatas: MIT (permisiva) o AGPL-3.0
(copyleft, coherente con la herencia de SupoClip). Definir antes del primer release.
