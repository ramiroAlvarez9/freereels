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

## Sistema de diseño (obligatorio para UI)

La fuente de verdad visual es
[`docs/design/freereels-system-design/`](docs/design/freereels-system-design/).
Antes de diseñar o implementar cualquier pantalla, componente o cambio de
estilo, leé:

1. `free-reels-handoff.md` — tokens, inventario de componentes, mapeo a iced,
   licencias y limitaciones.
2. `free-reels-canvas.html` — el canvas de la **Ruta A «Calma tonal»**, que es
   la referencia visual de la app.
3. `DESIGN-MANIFEST.json` y `free-reels-rutas-ab.html` — pantallas, estados y
   rutas alternativas.

Reglas:

- **Toda la UI usa ese sistema.** No inventes otro, no copies la UI de otra app
  y no introduzcas colores, tipografías, espaciados o radios por fuera de los
  tokens.
- Es **Apple HIG dark-first**: superficies sólidas, un solo accent y nada de
  blur, vibrancy ni Liquid Glass. En iced se implementa con `Theme::custom` +
  style functions.
- Fuentes **Inter** y **JetBrains Mono** (OFL); iconos **Lucide** (ISC). SF Pro
  y SF Symbols solo en mockups, nunca embebidos en el binario.
- Si un detalle del mockup no se puede implementar 1:1 en iced, documentá la
  desviación y conservá jerarquía, estados y accesibilidad.
- Si el handoff y el canvas discrepan, mandan los tokens del handoff y el
  layout/estados del canvas.
- `brujula-producto.html` es un tablero de exploración en claro, no la UI de
  producto; la referencia de la app es `free-reels-canvas.html`.

## Stack tecnológico

- **Rust** (edition 2024) — binario nativo único, multiplataforma (Windows / macOS / Linux).
- **iced 0.14** — framework de UI (arquitectura Elm: State / Message / view / update).
  Elegido sobre egui (decisión: se prefirió arquitectura retained) y Slint (licencia GPL).
- **ffmpeg** del sistema, `FREEREELS_FFMPEG` o `paths::tools_dir()` — crop a 9:16,
  quemar subtítulos, encode. El doctor verifica `libass` + `libx264`. La
  auto-descarga (`ffmpeg-sidecar`) es empaquetado pendiente, no está implementada.
- **yt-dlp** vía el crate [`yt-dlp`](https://github.com/boul2gom/yt-dlp) — descarga desde YouTube/URLs. **Diferido**: todavía no está cableado.
- **reqwest** — cliente HTTP para AssemblyAI y las APIs de LLM.
- **keyring** — en release guarda las API keys en el keychain del SO (Keychain de macOS / Credential Manager / Secret Service), nunca en texto plano. En debug se usa un archivo local 0600 para evitar los diálogos del llavero.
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
       │  Pipeline (pipeline.rs) corre sobre tokio   │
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
src/config.rs         # SecretStore trait, Keychain, FileStore (dev), MemoryStore
src/transcribe.rs     # AssemblyAI: upload + poll + timestamps por palabra
src/select.rs         # LLM (OpenAI/Anthropic/Google/Ollama) + heurística
src/render.rs         # crop 9:16 + filtros (puro) + render_clip (IO)
src/subtitle.rs       # generador .ass por palabra (puro, sin IO)
src/pipeline.rs       # preparar candidatos → render de los elegidos → job.json
src/chatgpt.rs        # Sign in with ChatGPT (OAuth/PKCE) + Responses API
src/app.rs            # estado iced: setup, análisis, candidatos, progreso, clips
bin/main.rs           # UI iced: view y wiring de Tasks
docs/design/freereels-system-design/  # SD visual obligatorio (Apple HIG, Ruta A)
tests/                # integración con ffmpeg real y fixtures
assets/models/        # YuNet (ONNX, MIT) para el crop por cara
examples/             # spikes, no forman parte del producto
```

**Faltan todavía:** `download.rs` (yt-dlp) y `face.rs` (tracking YuNet).

**Decisión tomada:** el crop por detección de cara **se hace con YuNet**
(ONNX vía `tract-onnx`, Rust puro, ~19 ms/frame, modelo de 232 KB embebido en
`assets/models/`). No usamos MediaPipe ni Haar. El recorte de seguimiento se
trabaja después; el prototipo arranca con crop centrado.

## El pipeline (núcleo)

1. **Entrada** → URL de YouTube (yt-dlp) o archivo local.
2. **Transcribir** → AssemblyAI, timestamps por palabra.
3. **Proponer candidatos** → heurística repartida por todo el video, LLM con
   API key, o ChatGPT (suscripción). **La duración la decide quien selecciona**:
   `select::sanitize_segments` solo descarta basura (rangos invertidos, tiempos
   fuera del video) y deduplica solapados. La UI muestra todos los candidatos y
   el usuario elige cuáles renderizar.
4. **Renderizar** → ffmpeg hace crop a 9:16 (`render.rs` + `subtitle.rs`) y
   quema subtítulos sincronizados por palabra (ASS vía libass).
5. **Exportar** → los clips se escriben en `paths::clips_dir()`; metadatos en JSON.

## API keys (pantalla de setup)

En el primer arranque la app muestra una pantalla de setup. El usuario ingresa
sus keys y se guardan en el almacén de secretos: **keychain del SO** en release,
**archivo local 0600** en debug (ver más abajo).
Proveedores soportados:

- Transcripción: AssemblyAI.
- Selección: heurística local, o **ChatGPT con la suscripción del usuario**
  ("Sign in with ChatGPT", OAuth + PKCE + loopback, flujo OSS de OpenAI). Los
  proveedores con API key (OpenAI/Anthropic/Google/Ollama) están implementados
  en `select.rs` pero no cableados a la UI.
- La sesión OAuth de ChatGPT (tokens + identidad) se guarda en el mismo
  almacén que las API keys.

⚠️ `keyring` **necesita features explícitas** (`apple-native`,
`windows-native`, `linux-native-sync-persistent`). Sin ellas compila el store
`mock`, que no persiste y hace que `set_password` devuelva `Ok` mintiendo.

Los tests usan `config::MemoryStore` (trait `SecretStore`), nunca el keychain
real.

Las builds de **debug** guardan los secretos en `<data dir>/dev-secrets.json`
con permisos `0600` (`config::FileStore`): el binario sin firma estable hace que
macOS pida la contraseña del llavero en cada recompilación. Las builds de
**release** usan siempre el keychain. `FREEREELS_SECRETS=keychain` fuerza el
llavero en debug y `FREEREELS_SECRETS=file` fuerza el archivo en release.

## Testing

Ver [`docs/TESTING.md`](docs/TESTING.md). Resumen:

```bash
cargo test              # 156 unitarios + 9 de integración con ffmpeg
cargo test --lib        # solo los rápidos, sin ffmpeg
cargo clippy --all-targets   # debe quedar limpio
cargo fmt
```

Regla: **la lógica pura tiene unit test; lo que genera un comando externo tiene
test de integración.** Si un test necesita una API key, primero hay que separar
el parseo del transporte.

## Cómo compilar y correr

```bash
cargo run              # debug (corre bin/main.rs; usa dev-secrets.json 0600, sin diálogos de keychain)
bacon run-long         # live-reload en dev: recompila y reinicia la ventana al guardar un .rs
cargo build --release  # release (usa el keychain del SO)
```

En macOS, `ffmpeg::resolve` prioriza automáticamente `ffmpeg-full` de Homebrew (`/opt/homebrew/opt/ffmpeg-full/bin` y `/usr/local/opt/ffmpeg-full/bin`) antes del `PATH`, porque la fórmula estándar `ffmpeg` de Homebrew no incluye `libass`.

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
- **UI:** cualquier cambio en `bin/main.rs` (o en un widget) que afecte la
  interfaz se hace contra el sistema de
  `docs/design/freereels-system-design/`. Leé `free-reels-handoff.md` antes de
  tocar la vista; no agregues un design system paralelo.

## Estado actual / hoja de ruta

El plan detallado y el estado preciso viven en [`docs/PLAN.md`](docs/PLAN.md).

Resumen:

- [x] Scaffold (proyecto Cargo, AGENTS.md).
- [x] Módulos: `model`, `config` (keyring), `transcribe` (AssemblyAI), `select` (LLM + heurística con tests).
- [x] Refactor a librería + binario (`src/lib.rs` + `bin/main.rs`).
- [x] `paths.rs` + `ffmpeg.rs`: rutas por SO y doctor de capacidades de ffmpeg.
- [x] `render.rs`: matemática de crop 9:16 (par/impar, clamping, centrado por X).
- [x] `subtitle.rs`: generador `.ass` con cues por palabra.
- [x] Tests: 156 unitarios + 9 de integración contra ffmpeg real.
- [x] Spike: YuNet corre en Rust puro (~19 ms/frame).
- [x] Runner `render_clip`: unir `render` + `subtitle` y escribir el mp4.
- [x] Runner mínimo: archivo local → transcribir → **elegir candidatos** →
      renderizar (`pipeline.rs` + UI con progreso y lista de clips).
- [x] Selector de archivos nativo (`rfd`).
- [x] Upload eficiente: ffmpeg extrae solo el audio antes de AssemblyAI.
- [x] "Sign in with ChatGPT" (suscripción) para proponer candidatos.
- [ ] Verificación end-to-end con un video local y key real (T10/T11 del MVP).
- [ ] Endurecer OAuth: validar la firma del ID token contra el JWKS de OpenAI.
- [ ] Después: `face.rs` (crop por cara con YuNet), `download.rs` (yt-dlp),
      CI matrix, empaquetado.

**Objetivo inmediato:** cerrar el MVP (verificación real con key, T10/T11 de
[`docs/MVP.md`](docs/MVP.md)). La UI se implementa contra el SD de
`docs/design/freereels-system-design/`; YouTube, caras, CI y empaquetado quedan
después.

## Licencia

Pendiente de definir — open source. Candidatas: MIT (permisiva) o AGPL-3.0
(copyleft, coherente con la herencia de SupoClip). Definir antes del primer release.
