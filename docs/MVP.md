# Plan de tareas — MVP funcional

> **Actualización posterior:** el flujo cambió por pedido del usuario. Ahora hay
> selector de archivos nativo, se extrae **solo el audio** antes de subir, la
> app propone **todos los candidatos** y el usuario elige cuáles renderizar, y
> se puede usar la **suscripción de ChatGPT** para proponerlos (ver
> `docs/PLAN.md` y `src/chatgpt.rs`). El resto del plan sigue siendo la
> referencia del alcance.

> Objetivo: que una persona pueda tomar un video largo y obtener 2-5 clips
> verticales 9:16 con subtítulos quemados, sin tocar la terminal más allá de
> un comando.

## Definición de "MVP funciona"

Con un video local de 5-15 min y una key de AssemblyAI, **desde la ventana de
la app**:

1. La app corre sin intervención ni terminal.
2. Salen clips en una carpeta. **La cantidad y la duración las decide el LLM**
   (o la heurística si no hay LLM); nosotros no imponemos un rango. Lo único
   que garantizamos es que cada clip entre en el video y no sea un error de
   parseo.
3. Cada clip es **1080×1920** (no estirado, no con barras).
4. Los subtítulos se ven y están sincronizados (±150 ms).
5. El audio se escucha, sin clicks en los bordes.
6. Un JSON con los metadatos de la corrida.

Todo lo demás (YouTube, caras, auto-descarga de ffmpeg, instaladores, UI
pulida) **no es MVP**.

## Decisiones tomadas para el MVP

| Decisión | Elección | Por qué |
|---|---|---|
| Interfaz | **UI desde el día 1**, muy básica | El producto es una app de escritorio. Un CLI validaría el pipeline antes, pero deja todo el riesgo de integración con la UI para el final. |
| ffmpeg | **Del sistema** (PATH) o `FREEREELS_FFMPEG` | Ya hay doctor que lo detecta y avisa. Auto-descarga es empaquetado, no MVP. |
| API key | **Pantalla de setup + keychain** | Es la primera cosa que ve el usuario y define si la app arranca o no. |
| Transcripción | AssemblyAI | Ya está implementada; solo le falta separar el parseo. |
| Selección | **Heurística** | Ya tiene tests. El LLM se conecta después sin cambiar el pipeline. |
| Crop | **Centrado** | YuNet queda para después. Centrado es correcto para entrevistas a una cámara. |

## Fases

Cada tarea tiene: qué, qué archivos toca, y cómo sé que está terminada
(*DoD*). Las estimaciones son de trabajo efectivo, no de calendario.

---

### Fase 0 — Fundaciones (medio día)

**T1. Dependencias de soporte** · `Cargo.toml` · 15 min

- Agregar `tempfile` (para el `.ass` temporal).
- Nada más: el CLI parsea argumentos a mano (3 flags no justifican `clap`).
- *DoD*: `cargo tree` no crece más de 1 crate nuevo.

**T2. Helper de ejecución de ffmpeg** · `src/ffmpeg.rs` · 1 h

- Exponer `ffmpeg::exec(program, args) -> Result<Output>` con:
  - `CREATE_NO_WINDOW` en Windows (ya está el patrón en `run()`).
  - Captura de stderr para reportar el error real de ffmpeg, no solo "falló".
- `ffprobe_duration(program, file) -> Result<f64>`.
- *DoD*: test unitario de que un comando inválido devuelve el stderr en el error.

**T3. Separar parseo de transporte en transcripción** · `src/transcribe.rs` · 2 h

- Extraer `parse_transcript(&str) -> Result<Vec<Word>>` (pura).
- Definir trait de una sola función:

```rust
pub trait Transcriber {
    async fn transcribe(&self, path: &Path) -> anyhow::Result<Vec<Word>>;
}
```

- Implementaciones: `AssemblyAi { key }` y `Fixture(Vec<Word>)` para tests.
- Mover un JSON de respuesta real a `tests/fixtures/transcript.json`.
- *DoD*: test unitario que parsea el fixture y devuelve las palabras;
  test de que un JSON roto da error con contexto.

> Esta tarea es la que desbloquea testear todo el pipeline sin red ni gastar
> plata. Hacerla **antes** que el pipeline, no después.

---

### Fase 1 — Render (un día)

**T4. `render_clip`: el corazón que falta** · `src/render.rs` · 4 h

```rust
pub struct RenderRequest<'a> {
    pub source: &'a Path,
    pub segment: &'a Segment,
    pub words: &'a [Word],
    pub out: &'a Path,
    pub style: &'a CaptionStyle,
}

pub struct RenderReceipt {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub had_audio: bool,
}

pub fn render_clip(ffmpeg: &Path, req: &RenderRequest) -> anyhow::Result<RenderReceipt>
```

Detalles que **tienen** que estar bien:

- **`-ss` antes de `-i`** y `-t` con la duración. Con `-ss` a la entrada, los
  timestamps del clip arrancan en 0, que es exactamente lo que asumen los cues
  del `.ass`. Si se busca a la salida, los subtítulos se van de sync +N segundos.
- `-map 0:a?` — el `?` es obligatorio: un video sin audio no debe romper.
- `-movflags +faststart`.
- `.ass` en un `tempfile::TempDir` que se libera solo.
- Escapar la ruta del `.ass` para el filtro (en Windows `C:\...` tiene `:` que
  rompe el filtergraph; hay que usar `/` y escapar).
- *DoD*: test de integración que verifica **geometría del resultado** (1080×1920),
  duración ≈ esperada, y que existe pista de audio.

**T5. `probe_duration` + rechazo temprano** · `src/ffmpeg.rs` · 1 h

- Si el segmento pedido excede la duración del video, recortarlo y avisar.
- *DoD*: test de integración con un video de 2 s y un segmento de 10 s.

---

### Fase 2 — Pipeline (un día)

**T6. `pipeline.rs`** · `src/pipeline.rs` (nuevo) · 4 h

```rust
pub enum Progress {
    Transcribing,
    Selecting,
    Rendering { done: usize, total: usize },
    Finished { clips: usize },
}

pub struct Pipeline { transcriber: Box<dyn Transcriber>, max_clips: usize }

impl Pipeline {
    pub fn run(&self, source: &Path, out_dir: &Path, on_progress: impl FnMut(Progress))
        -> anyhow::Result<Vec<Clip>>;
}
```

- Responsabilidad: orquestar, no implementar. Si una etapa crece, va a su módulo.
- *DoD*: test de integración con `Transcriber::Fixture` + video sintético de
  10 s → produce ≥1 clip válido.

**T7. Metadatos de la corrida** · `src/pipeline.rs` · 1 h

- Escribir `job.json` junto a los clips: fuente, fecha, modelo, segmentos,
  tiempos, duración de cada clip.
- *DoD*: el JSON se parsea de vuelta a una struct (`serde` roundtrip test).

**T8. Nombres de archivo seguros** · `src/paths.rs` · 1 h

- `slugify(title)` → `01-como-empezar-en-ia.mp4`, sin acentos ni caracteres
  inválidos en Windows (`<>:"/\|?*`), máximo 60 chars.
- *DoD*: tests con títulos en español con acentos, emojis, y título vacío.

---

### Fase 3 — CLI (medio día)

**T9. Pantalla de setup** · `src/app.rs` + `bin/main.rs` · 3 h

- Estado: key en keychain ✅/❌, doctor de ffmpeg ✅/❌ con **qué falta**.
- Input de la key (oculto) + "Guardar" → `config::Keychain`.
- "Generar" deshabilitado hasta que ambos estén OK.
- *DoD*: sin key y sin ffmpeg, la app explica exactamente qué falta y no deja
  avanzar. Con ambos, pasa a "elegí un video".

**T9b. Elegir y analizar video** · `src/app.rs` + `bin/main.rs` · 3 h

- Input de ruta + "Analizar" → `ffmpeg::probe_video` en `spawn_blocking`.
- Muestra `1920×1080 → recorte 606×1080 → salida 1080×1920` **antes** de
  generar: si el encuadre va a estar mal, el usuario lo ve antes de esperar
  10 minutos.
- *DoD*: elegir un archivo inválido muestra el error de ffmpeg, no un panic.

---

### Fase 4 — Verificación real (medio día, requiere key)

**T10. Corrida con video real corto** · sin código · 2 h

- Video de 2-3 min (barato en AssemblyAI).
- Revisar: sync, encuadre, audio, tamaño.
- *DoD*: checklist de `docs/TESTING.md` completo, con notas de lo que falló.

**T11. Corrida con podcast largo** · sin código · 2 h

- 10-15 min. Medir tiempo total y costo de transcripción.
- *DoD*: números anotados en el PLAN (cuánto tarda, cuánto cuesta).

> Estas dos tareas son las que de verdad definen si el MVP sirve. Todo lo
> anterior es preparación. **No** avanzar a la UI sin haberlas hecho: si el
> crop centrado corta caras en un dos-shots, la UI no lo arregla.

---

### Fase 5 — UI mínima (dos días) — *solo si Fase 4 salió bien*

**T12. Pantalla de setup** · `bin/main.rs` · 4 h

- Estado del doctor de ffmpeg (✅/❌ con qué falta).
- Campo de API key → `config::Keychain`.
- Botón "Continuar" habilitado solo si ambas cosas están OK.

**T13. Elegir archivo + progreso** · `bin/main.rs` · 4 h

- File picker (`rfd` crate, 1 dep nueva) o input de ruta (0 deps).
- Lanzar `Pipeline` en `tokio::spawn`, progreso vía `Message`.
- *DoD*: la barra avanza y la UI no se congela durante el render.

**T14. Lista de clips + abrir carpeta** · `bin/main.rs` · 2 h

- Mostrar los clips, botón que abre `paths::clips_dir()`.
- *DoD*: prueba manual en macOS.

---

### Fase 6 — Cierre (medio día)

**T15. README + licencia** · 1 h

- Cómo correr, qué necesita, qué no hace todavía.
- Decidir MIT vs AGPL (bloquea cualquier release).

**T16. Revisión de `PLAN.md` y `AGENTS.md`** · 30 min

- El estado real, no el que queríamos.

---

## Camino crítico

```
T3 (parseo) → T4 (render_clip) → T6 (pipeline) → T13 (wiring UI) → T10 (verificar)

T9/T9b (setup + analizar) ya están hechos y no bloquean: la UI existe desde el
principio, y el botón "Generar" espera al motor de render.
```

Nada de esto se puede saltear ni paralelizar. Todo lo demás (UI, títulos,
metadatos) puede ir en paralelo o después.

**Estimación total:** ~4-5 días de trabajo efectivo hasta "MVP que funciona"
con UI (la UI base ya está: T9 y T9b hechos).

## Riesgos y mitigación

| Riesgo | Impacto | Mitigación |
|---|---|---|
| **Fuentes**: el ffmpeg descargado puede no tener fontconfig y libass no encuentra "Sans" | Subtítulos invisibles | T4 debe revisar **visualmente** un frame; si falla, embeber una fuente con `fontsdir` |
| **Sync**: buscar con `-ss` a la salida desplaza los cues | Subtítulos corridos | Ya definido: `-ss` antes de `-i`. Test que verifique |
| **Costo**: transcribir 1 h cuesta plata | Caro para iterar | T10 con clip corto primero; cachear el transcript en `job.json` |
| **ffmpeg del sistema ausente** en otra máquina | No arranca | El doctor lo dice claro antes de fallar |
| **Videos sin audio o con streams raros** | Render falla | `-map 0:a?` + test con video mudo |

## Lo que se difiere (y por qué)

| Qué | Cuándo | Por qué no ahora |
|---|---|---|
| Crop por cara (YuNet) | post-MVP | El spike anda, pero el crop centrado resuelve el caso común |
| YouTube (yt-dlp) | post-MVP | Agrega una descarga y sus fallos; el archivo local valida el pipeline |
| Auto-descarga de ffmpeg | post-MVP | Es empaquetado; en dev alcanza con el del sistema |
| Selección por LLM | post-MVP | El código existe; la heurística alcanza para validar |
| CI matrix | post-MVP | **Riesgo aceptado**: Windows no se puede verificar hasta tener CI |
| Instaladores / firma | release | No aporta al MVP; suma fricción |
