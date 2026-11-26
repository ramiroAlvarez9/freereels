# MVP — objetivo, estado y pendientes

> Actualizado: **2026-11-23**. Este documento reemplaza el plan de tareas
> original y refleja lo que hay en el repo hoy. El detalle de arquitectura y
> los próximos pasos viven en [`docs/PLAN.md`](PLAN.md); la verificación manual,
> en [`docs/TESTING.md`](TESTING.md).

## Objetivo

Que una persona pueda tomar un video largo (podcast, entrevista, charla) y
obtener **clips verticales 9:16 con subtítulos quemados desde la ventana de la
app**, sin tocar la terminal más allá de lanzar el binario.

La cantidad es orientativa: **típicamente 2–5 clips**, pero la deciden los
candidatos que propone el selector y los que el usuario elige. No imponemos un
rango fijo de duración.

## Definición de “MVP funciona”

Con un video local de 5–15 min y una key de AssemblyAI, **desde la ventana de
la app**:

1. La app corre sin intervención ni terminal.
2. Extrae **solo el audio**, lo transcribe, propone **todos los candidatos**
   (hasta 20, repartidos por todo el video) y el usuario elige cuáles
   renderizar. La duración la decide el selector, no un rango nuestro.
3. Cada clip es **1080×1920** (sin estirar ni barras).
4. Los subtítulos se ven y están sincronizados (**±150 ms**).
5. El audio se escucha, sin clicks en los bordes.
6. Queda un `job.json` con los metadatos de la corrida.

Todo lo demás —YouTube, crop por cara, auto-descarga de ffmpeg, instaladores,
CI y **UI pulida**— **no es MVP**.

## Flujo actual

1. **Setup.** La app pide la key de AssemblyAI y verifica ffmpeg (libass +
   libx264). ChatGPT es opcional. No deja avanzar si falta algo.
2. **Elegir video.** Explorador nativo del SO (`rfd`) o pegar una ruta.
3. **Analizar.** `ffprobe` lee duración, resolución y audio; la UI muestra el
   recorte antes de gastar una transcripción
   (`1920×1080 → recorte 606×1080 → salida 1080×1920`).
4. **Buscar candidatos.** Se extrae el audio a `.m4a`, se sube a AssemblyAI
   (bytes crudos, `application/octet-stream`), se transcribe con timestamps por
   palabra y se proponen hasta 20 candidatos con la heurística o con ChatGPT
   (suscripción, sin API key de OpenAI).
5. **Elegir.** Todos los candidatos vienen tildados; el usuario destilda los
   que no quiere. “Generar” solo renderiza los elegidos.
6. **Renderizar.** ffmpeg hace crop centrado a 9:16, quema los subtítulos
   `.ass` y escribe los `.mp4` + `job.json` en
   `clips/run-<timestamp>/`.
7. **Resultado.** Lista de clips, “Abrir carpeta de clips” y “Elegir otros
   clips” para volver a la selección sin volver a transcribir.

## Estado actual

| Área | Estado | Dónde / nota |
|---|---|---|
| Setup: key + ffmpeg | ✅ | `src/app.rs`, `bin/main.rs` |
| Explorador nativo + analizar | ✅ | `rfd`, `ffmpeg::probe_video` |
| Transcripción AssemblyAI | ✅ | `src/transcribe.rs`; audio-only |
| Selección heurística | ✅ | `src/select.rs` |
| ChatGPT (suscripción) | ✅ | `src/chatgpt.rs`; OAuth/PKCE + Responses API |
| Selección con API key (OpenAI/Anthropic/Google/Ollama) | ✅ código, ❌ UI | `src/select.rs`; no cableado a la UI |
| Candidatos + selección del usuario | ✅ | Hasta 20; todos tildados por defecto |
| Render 9:16 + subtítulos | ✅ | `src/render.rs`, `src/subtitle.rs` |
| `job.json` | ✅ | `src/pipeline.rs`; incluye transcript |
| UI iced funcional | ✅ | `bin/main.rs`; **pulirla no es MVP** |
| Tests | ✅ | **156 unitarios + 9 de integración = 165**, verificado |
| `cargo clippy --all-targets` | ✅ | Sin warnings de nuestro código; aviso de futura incompatibilidad de `block` |
| `cargo fmt --check` | ✅ | Limpio |
| **Verificación real con key** | ❌ **pendiente** | T10/T11; requiere una key del usuario |
| YouTube / yt-dlp | ❌ | Diferido |
| Crop por cara (YuNet) | ❌ | Solo spike en `examples/` |
| Auto-descarga de ffmpeg | ❌ | Se usa el del sistema, `FREEREELS_FFMPEG` o `tools_dir` si el usuario lo puso |
| CI matrix | ❌ | Windows/Linux no verificados |
| Instaladores / firma | ❌ | Release |
| Licencia | ❌ | Bloquea el primer release; no el MVP |

### Suite

```bash
cargo test --lib              # 156 unitarios, sin ffmpeg ni red
cargo test                    # + 9 de integración contra ffmpeg real
cargo clippy --all-targets
cargo fmt --check
```

El pipeline se prueba de punta a punta con un transcriptor de fixture
(`transcribe::Fixture`): no hay red ni costo de AssemblyAI.

## Decisiones tomadas

| Decisión | Elección actual | Por qué |
|---|---|---|
| Interfaz | **iced 0.14**, UI desde el día 1 | Un solo binario nativo; la UI es el producto |
| Entrada | **`rfd`** + input de ruta | El explorador nativo es lo esperable en escritorio |
| ffmpeg | **Del sistema** / `FREEREELS_FFMPEG` / `tools_dir` | No hay auto-descarga todavía; el doctor verifica libass + libx264 |
| Key de AssemblyAI | **Keychain en release**, archivo `0600` en debug | Evita los diálogos del llavero en cada recompilación |
| Transcripción | **AssemblyAI**, solo audio | Un podcast de 2 h sube ~60–100 MB, no el video |
| Selección | **Heurística** o **ChatGPT** (suscripción) | Sin servidor propio ni API key extra; los proveedores con API key existen pero no están en la UI |
| Candidatos | **Hasta 20**, todos tildados | El usuario decide; no imponemos 2–5 ni un rango de duración |
| Crop | **Centrado** | YuNet queda para después; cubre el caso de una cámara |
| Salida | `clips/run-<unix>/` + `job.json` | Cada corrida aislada; el JSON cachea el transcript |
| Secretos en debug | `FileStore` 0600 | El binario sin firma estable dispara el llavero en macOS |

## Tareas del plan original

| Tarea | Estado | Qué quedó |
|---|---|---|
| T1. `tempfile` | ✅ | En `Cargo.toml`; `.ass` temporal |
| T2. `ffmpeg::exec` + `probe_duration` | ✅ | `src/ffmpeg.rs`; stderr real, `CREATE_NO_WINDOW` |
| T3. Parseo + `Transcriber` | ✅ | `parse_transcript`, `AssemblyAi`, `Fixture` |
| T4. `render_clip` | ✅ | Crop, ASS, audio, `-ss` a la entrada, faststart |
| T5. Clamp de duración | ✅ | Test de integración con segmento que excede el video |
| T6. `pipeline.rs` | ✅ | `prepare` + `render` + progreso |
| T7. `job.json` | ✅ | `RunMetadata` con transcript y clips |
| T8. `slugify` | ✅ | `src/paths.rs`; acentos, emojis, Windows |
| T9. Setup (key + ffmpeg) | ✅ | `src/app.rs` + UI |
| T9b. Elegir y analizar video | ✅ | Picker nativo + `probe_video` + resumen de crop |
| T10. Corrida real corta | ⏳ | **Requiere key** |
| T11. Podcast largo (tiempo/costo) | ⏳ | **Requiere key** |
| T12. Setup UI | ✅ | Se solapó con T9; se hizo una sola vez |
| T13. Picker + progreso | ✅ | `rfd` + `tokio` + mensajes de progreso |
| T14. Lista de clips + abrir carpeta | ✅ | `Screen::Done` + “Abrir carpeta” |
| T15. README + licencia | ◐ | README ✅; licencia pendiente |
| T16. Revisar docs | ◐ | PLAN y TESTING actualizados; AGENTS describe el último tramo. Este MVP es el update |

### Fuera del plan original, ya hecho

- Subida de **solo audio** (`.m4a` +faststart) en vez del video.
- **Todos los candidatos** en la UI, con selección por checkbox.
- **“Sign in with ChatGPT”** (OAuth + PKCE + loopback) y selección con la
  suscripción.
- **`FileStore`** para debug y lectura de secretos una sola vez.
- **165 tests** y tests de integración con ffmpeg real (píxeles incluidos).

## Lo que falta para cerrar el MVP

El único bloqueante funcional es la **verificación real**. No hay features
nuevas planificadas; si algo falla, se corrige el bug:

- [ ] Correr con una key real y un video de **2–3 min**; completar el checklist
      de [`docs/TESTING.md`](TESTING.md): sync ±150 ms, encuadre, audio, tamaño.
- [ ] Correr con un **podcast de 10–15 min**; medir tiempo total y costo de
      transcripción.
- [ ] Anotar los números en [`docs/PLAN.md`](PLAN.md).
- [ ] Si algo falla, atacar en este orden: **sync → encuadre → audio → tamaño →
      costo**.

La app ya hace el flujo completo; lo que falta es la prueba con un video y una
key reales. **Requiere una key del usuario.**

## Lo que cambió respecto del plan original

- El **CLI** desapareció: la UI existe desde el día 1.
- No se esperó a T10/T11 para hacer la UI; se construyó en paralelo. La
  verificación real sigue pendiente y es lo que cierra el MVP.
- La cantidad de clips ya no es “2–5”: se proponen hasta 20 y el usuario elige.
- Se agregó **ChatGPT** como selector opcional; la heurística sigue siendo el
  default sin red.
- Se agregó **audio-only** antes de subir, para bajar costo y tiempo.
- **No se usa `ffmpeg-sidecar`** todavía: se usa el ffmpeg del sistema, el
  override o uno puesto en `tools_dir`. `AGENTS.md`/`PLAN.md` lo mencionan como
  stack; el código no lo usa. Corregir esa línea cuando se toque el empaquetado.
- Los secretos en debug van a archivo `0600`, no al llavero.

## Riesgos

| Riesgo | Impacto | Mitigación |
|---|---|---|
| **Sin verificación real todavía** | No sabemos si el MVP sirve | T10/T11 con key; es el único bloqueante |
| ffmpeg sin `libass` (el de Homebrew) | Subtítulos invisibles | El doctor lo detecta; README indica `ffmpeg-full` |
| ChatGPT OAuth en preview | El flujo puede cambiar | Es opcional; la heurística no depende de eso |
| Windows/Linux sin CI | Código `#[cfg]` y rutas sin verificar | CI matrix post-MVP; mientras tanto, pruebas manuales |
| Costo de transcribir 1 h | Caro para iterar | T10 con clip corto; `job.json` cachea el transcript |
| Videos sin audio / streams raros | Render falla | `-map 0:a?` + test con video mudo |
| Subtítulos fuera de cuadro | Feature central rota | Test de píxeles; ya corregido una vez |

## Fuera de alcance / diferido

| Qué | Cuándo | Por qué |
|---|---|---|
| YouTube (`yt-dlp`) | post-MVP | Agrega descarga y sus fallos; el archivo local valida el pipeline |
| Crop por cara (YuNet) | post-MVP | El spike anda; el crop centrado cubre el caso común |
| Auto-descarga de ffmpeg | empaquetado | Hoy alcanza con el del sistema o el override |
| Instaladores / firma | release | No aporta al MVP |
| CI matrix | post-MVP | Riesgo aceptado; Windows no se verifica hasta tener CI |
| Validar firma del ID token de ChatGPT (JWKS) | post-MVP | Hoy se validan emisor, audiencia, nonce y expiración |
| Proveedores LLM con API key en la UI | post-MVP | El código existe en `select.rs`; no está cableado |
| Cache de transcript entre corridas | post-MVP | `job.json` lo guarda, pero no se reutiliza |
| UI pulida / design system | post-MVP | La UI funcional ya está; el rediseño es otro frente |
| Licencia | **release** | Bloquea el primer release, no el MVP |

## Referencias

- [`docs/PLAN.md`](PLAN.md) — arquitectura, estado por módulo, próximos pasos.
- [`docs/TESTING.md`](TESTING.md) — estrategia y checklist manual.
- [`README.md`](../README.md) — cómo correr y qué hace hoy.
- [`AGENTS.md`](../AGENTS.md) — convenciones del repo.
