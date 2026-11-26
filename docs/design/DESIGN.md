# FreeReels — propuesta de rediseño

> Estado: **propuesta para aprobar**. No hay cambios de código todavía.
> Artefactos: `docs/design/freereels-redesign.html` (tres pantallas) y
> `docs/design/{setup,workspace,clips}.png` (capturas a 2×).
> Fecha: 2026-11-23.

---

## 1. Recomendación en una frase

**Seguí el sistema visual de Linear** (fondo casi negro, filas densas, hairlines
de 1 px, un solo acento, cero sombras en las filas) y **la estructura del editor
de OpusClip 4.0** (candidatos/transcripción a la izquierda, encuadre al centro,
ajustes a la derecha, tira de tiempo abajo). La piel es nuestra: **carbón cálido
+ hueso + ámbar sodio + serif editorial**, con un elemento firma que no tiene
ningún competidor: **el mapa del episodio**.

No es un rediseño de landing page. Es convertir el formulario vertical actual
(`Configuración → Video → Candidatos → Clips`) en una **mesa de corte** de una
sola ventana, donde el video y los momentos elegidos son los protagonistas.

### Por qué no shadcn/Tailwind

No aplican: FreeReels es iced + Rust, no web. Lo que sí se puede hacer es
**portar tokens** (color, tipografía, spacing, radios) y construir los widgets
con `iced::widget` + style closures. `iced-themer` existe para cargar temas
TOML en runtime, pero para este caso conviene tener los tokens en código:
menos dependencias, menos indirección, y el tema es parte del producto.

La alternativa "diseño ya hecho, sin inventar nada" es **OpenScreen** (sistema
de diseño de una app de grabación/edición open source). Tiene una estructura
muy parecida y tokens listos, pero su acento mint + near-black se siente
genérico. Lo uso como referencia de **métricas de editor de escritorio**, no
como piel.

---

## 2. Lo que encontré (Google + Context7)

### Referencias de producto

| Referencia | Qué aporta | Link |
|---|---|---|
| **Linear** | Densidad, hairlines, un solo acento, jerarquía tipográfica, estados | [linear.app](https://linear.app) · [tokens del sistema](https://github.com/feimacode/open-design-agent-kit/blob/f99b3caeb91b7410d54610f3a2e41744adfccff7/packages/content/assets/open-design/design-systems/linear-ios/DESIGN.md) |
| **OpusClip 4.0** | Layout izquierda→centro→derecha, timeline abajo, foco en el clip | [editor upgrade](https://opusclip.canny.io/changelog/editor-upgrade) |
| **OpenScreen** | Métricas de editor de escritorio (titlebar 34, rail 48, paneles 320, grid 4 px) | [design/DESIGN.md](https://github.com/getopenscreen/openscreen/blob/main/design/DESIGN.md) |
| **Descript** | Referencia de edición por transcript, tono más amable | [descript.com](https://www.descript.com) |

### iced 0.14 (Context7 + código local)

Consulté `/iced-rs/iced/0.14.0` en Context7 y verifiqué la API en el código
fuente que ya está en `target/cargo-home`:

- `Theme::custom(name, Palette)` y `Theme::custom_with_fn` — `iced_core 0.14`.
- `Palette { background, text, primary, success, warning, danger }`.
- Style closures por widget: `container::Style` (incluye `Shadow`), `button::Style`,
  `text_input::Style`, `checkbox::Style`, `scrollable::Style`,
  `progress_bar::Style`.
- `application().font(include_bytes!(...))` y `.default_font(Font::with_name(...))`.
- Features necesarias si usamos iconos e imágenes: `svg`, `image` (hoy el
  `Cargo.toml` solo habilita `tokio`).
- `Color::from_rgb8`, `svg::Handle::from_memory`, `container(...).clip(true)`.
- `window::drag(id)` / `drag_resize` existen si algún día hacemos chrome propio.
- `window::Event::FileDropped(PathBuf)` existe: se puede soltar un archivo.
- `Progress::Rendering { done, total }` ya existe en `pipeline.rs`; la barra de
  progreso por clip no requiere lógica nueva.
- `image` no tiene `Style`; el redondeo de miniaturas hay que resolverlo con
  `container.clip` (clip rectangular) o con `canvas`. Es el único detalle visual
  que puede quedar a deber.

**Conclusión técnica:** no hay un "shadcn para iced". La inversión real está en
un módulo de tema + style functions, y en dos widgets propios: la fila de
candidato y el mapa del episodio.

---

## 3. Dirección visual: “Sala de corte”

### Principios

1. **Densidad de herramienta, no de dashboard.** Filas de 72 px, tipografía de
   11–13 px, información en dos niveles (título + timecode). Se ve más y se
   scrollea menos.
2. **Un solo acento.** El ámbar marca acción primaria, selección y foco. Nada
   más. El verde sage se reserva para “listo/ok”; el rojo, para errores.
3. **Elevación por línea, no por sombra.** Superficies con un paso de color y
   borde de 1 px. Sombra solo en el marco del video y en overlays.
4. **La tipografía hace la identidad.** Serif editorial para títulos de pantalla
   y números; sans para la UI; mono para tiempo, duración y rutas. Es lo que
   separa a FreeReels de un dashboard genérico.
5. **El objeto del producto es visible.** El video vertical 9:16 y el mapa del
   episodio ocupan el centro; los ajustes no tapan el contenido.

### Por qué ámbar + hueso + serif

El imaginario del producto es una **sala de edición**: luz de sodio, film
leader, marcas de corte, contact sheets. El ámbar `#F0A24A` es el color de una
luz de tungsteno/sodio y funciona como acento sobre carbón sin caer en el
"near-black + acid green" que hoy usa todo el mundo. El serif `Instrument Serif`
aporta la parte editorial/curaduría: no estamos procesando archivos, estamos
eligiendo historias. Se usa con restricción (títulos y cifras), nunca en botones
ni en párrafos.

### Firma: el mapa del episodio

La tira de tiempo del episodio completo, con **todos** los candidatos marcados
como bandas ámbar y el clip activo con su número. Resuelve tres cosas a la vez:

- muestra que los candidatos están repartidos por todo el video (no todos del
  minuto 3);
- permite saltar de momento sin un timeline complejo;
- le da al producto una imagen que se puede recordar.

En el estado vacío se reemplaza por un **film leader** (marcas de conteo) en vez
de un spinner o un emoji.

---

## 4. Tokens

### Color

| Rol | Token | Hex | Uso |
|---|---|---|---|
| Canvas | `canvas` | `#0B0A08` | Fondo de la ventana |
| Panel | `panel` | `#12110E` | Sidebar de candidatos, inspector |
| Raised | `raised` | `#191713` | Filas hover, tarjetas |
| Raised 2 | `raised-2` | `#221F19` | Segmentado activo, inputs |
| Línea | `line` | `#2A261F` | Bordes de 1 px |
| Línea suave | `line-soft` | `#1E1B16` | Divisores de filas |
| Texto | `text` | `#F4EFE4` | Títulos y valores |
| Texto 2 | `text-2` | `#A79F90` | Cuerpo, labels |
| Texto 3 | `text-3` | `#6F6759` | Metadata, placeholders |
| Acento | `accent` | `#F0A24A` | CTA, selección, foco |
| Acento hover | `accent-2` | `#FFB866` | Hover, palabra activa |
| Acento ink | `accent-ink` | `#1B1206` | Texto sobre ámbar |
| Éxito | `ok` | `#9BC49A` | “Listo”, archivos escritos |
| Error | `danger` | `#E2604C` | Errores, ffmpeg roto |
| Foco | `focus` | `#FFC178` | Anillo de foco (1 px) |

Contraste: `text` sobre `canvas` ≈ 17:1; `text-2` ≈ 8:1; `accent` sobre `canvas`
≈ 9:1; `accent-ink` sobre `accent` ≈ 9:1. Cumple AA de sobra.

### Tipografía

| Rol | Familia | Tamaño / peso | Uso |
|---|---|---|---|
| Display | **Instrument Serif** 400 | 22 / 29 / 50 / 60 px | Títulos de pantalla, cifras grandes, wordmark |
| UI | **Instrument Sans** 400/500/600 | 11 / 12 / 13 / 14 px | Filas, labels, botones, párrafos |
| Datos | **JetBrains Mono** 400/500 | 8 / 9 / 10 / 11 px | Timecodes, duraciones, rutas, scores |

Reglas:
- Serif solo en títulos y números; nunca en labels de formulario.
- `font-variant-numeric: tabular-nums` en todo lo mono.
- Nada por debajo de 7.5 px (a 2× se lee; en iced usar 10–11 px reales para
  metadata, el mockup está a 1360×860).
- Tracking negativo solo en display (-0.01 a -0.02 em).

Las tres familias son OFL y se pueden embeber. En el mockup están en
`docs/design/fonts/`; para el binario conviene subsetear o usar instancias
estáticas si el tamaño importa.

### Espacio, radios, bordes

- Base 4 px: 4, 6, 8, 10, 12, 16, 18, 22, 28, 34.
- Radios: 4 (checkbox/thumb), 6 (inputs/botones), 8 (tarjetas), 10 (marco 9:16),
  12 (ventana).
- Bordes: 1 px siempre. No usar 2 px salvo la barra de selección activa.
- Sombra: solo el marco del video (`0 18 44 rgba(0,0,0,.5)`) y overlays.
- Motion: 120 ms hover, 180 ms cambio de panel; sin springs. Nada bloquea la
  lectura.

---

## 5. Layout

### Ventana

- Default: **1280 × 860** (el mockup está a 1360 × 860).
- Mínimo: **1100 × 820**. Por debajo de 840 de alto, el setup scrollea; el
  workspace necesita 820 para que el frame 9:16 y el mapa respiren.
- Titlebar nativo en v1 (34 px en macOS; el SO dibuja el de Windows/Linux).
  El mockup integra el titlebar solo como referencia visual.
- App bar 56 px, status bar 30 px, rail 72 px, panel de candidatos 344 px,
  inspector 300 px. El stage se queda con el resto.

### Wireframe

```
┌ titlebar 34 ───────────────────────────────────────────────────────┐
│ appbar 56   FreeReels · EP. 042 · título            estado         │
├──────┬─────────────────┬───────────────────────────┬───────────────┤
│ rail │ Candidatos 344  │ Encuadre (stage)          │ Salida 300    │
│ 72   │ ┌─────────────┐ │  ┌────────┐   info del    │ Formato       │
│      │ │ 01  título  │ │  │ 9:16   │   clip        │ Subtítulos    │
│      │ │ 02  título  │ │  │ frame  │               │ Exportar      │
│      │ │ ...         │ │  └────────┘               │               │
│      │ └─────────────┘ │  mapa del episodio        │ [Generar 6]   │
├──────┴─────────────────┴───────────────────────────┴───────────────┤
│ status 30   AssemblyAI · ffmpeg · 6 de 8 · 4:27                    │
└────────────────────────────────────────────────────────────────────┘
```

### Breakpoints

| Ancho | Cambio |
|---|---|
| ≥ 1280 | Layout completo del mockup |
| 1100–1279 | Inspector 264, panel 312, frame 220×391, info 200 |
| < 1100 | El inspector se convierte en drawer; el rail colapsa a iconos de 48; el stage mantiene el frame 200×356 |

En iced se puede resolver con `responsive` + `Length::Fill`/`FillPortion`; no
hace falta un sistema de grid.

---

## 6. Pantallas

### 01 · Primer arranque (Setup)

**Trabajo:** conectar tres cosas y dar confianza. No es un formulario; es la
puerta de entrada.

- Mitad izquierda editorial: wordmark, eyebrow “OPEN SOURCE · LOCAL FIRST”,
  titular serif “Tu sala de corte, en tu máquina.”, subtítulo, pasos
  `01 Conectar · 02 Elegir video · 03 Generar clips`, y un contact sheet de
  cuatro frames 9:16 con subtítulos de muestra.
- Mitad derecha: “Prepará el estudio”, tres filas de conexión:
  1. **Transcripción** — AssemblyAI, key enmascarada, pill “Conectado”.
  2. **Motor de video** — ffmpeg detectado, pill “Listo”.
  3. **Selección con ChatGPT** — opcional, botón “Conectar”.
- Toggle “Usar ChatGPT para elegir los candidatos” (off por defecto).
- Card de privacidad: la key vive en el llavero; el video se procesa local; a
  AssemblyAI solo va el audio.
- CTA primaria: **Elegir un video**. Link secundario: “¿Cómo consigo una key?”.

**Qué se elimina:** emojis ✅/⚠️, el `text_input` de la key siempre visible, la
lista de estados técnicos mezclada con acciones.

### 02 · Fuente (no mockeada, misma shell)

- Stage: drop zone “Arrastrá un video o elegí un archivo” (soporta
  `FileDropped`), frame 16:9 con overlay de recorte 9:16, metadata (duración,
  resolución, audio, peso) y CTA **Analizar**.
- Inspector: idioma de transcripción, selector (heurística / ChatGPT), cantidad
  de candidatos, rango de duración.
- Estado `Analyzing`: barra de progreso con pasos (“Extrayendo audio”,
  “Transcribiendo”, “Buscando momentos”).
- Estado error: banner inline con causa + “Reintentar”, no texto suelto abajo.

### 03 · Candidatos (la pantalla principal)

- **Rail** de 72 px con labels: Fuente, Candidatos, Clips; abajo Ajustes/Ayuda.
- **Panel 344 px:** header “Candidatos” + `6 / 8`; filas de 72 px con checkbox,
  thumb 42×60, título a dos líneas, timecode + duración en mono, score de hook.
  La fila **activa** (la que se ve en el visor) tiene barra ámbar de 2 px y fondo
  más fuerte; las **seleccionadas** tienen checkbox ámbar y wash suave. Footer:
  “Deseleccionar todo” / “Seleccionar los 8”.
- **Stage:** header “Encuadre · 9:16 · 1080×1920 · 30 fps”; columna de info con
  número de clip, título serif, rango, cita del transcript, tags y “Ver en el
  reproductor”; marco 9:16 con guías de recorte, subtítulo de muestra y caption
  “Centrado · sin seguimiento de cara”. Abajo, **mapa del episodio** con bandas,
  playhead, regla de tiempo y “42:18 · 8 momentos · 6 seleccionados”.
- **Inspector 300 px:** Formato, Duración, Encuadre (Centrado / Cara “pronto”);
  Subtítulos (toggle, estilo Karaoke/Clásico/Minimal, idioma, tamaño); Exportar
  (carpeta, abrir al terminar). Footer sticky: “6 clips · 4:27 · ≈ 4 min” y
  **Generar 6 clips**.
- **Status bar:** AssemblyAI, ffmpeg, selector, duración de la fuente, selección.

**Decisión importante:** la preview es un **fotograma de entrada**, no
reproducción de video. El botón “Ver en el reproductor” abre el archivo en el
reproductor del sistema; el playback embebido queda fuera de alcance (requiere
otro stack: libmpv/ffmpeg a textura). Esto evita prometer lo que iced no hace
hoy.

### 04 · Trabajando

- El stage se atenúa y aparece una barra inferior de 44 px sobre el status bar:
  `Renderizando 3 de 6 · “Grabar con una sola luz” · 42%` + barra de 4 px.
- El panel marca cada clip con estado `en cola / renderizando / listo / error`.
- `Progress::Rendering { done, total }` ya existe; solo hay que mostrar el título
  del clip actual (agregar el índice/título al `Progress` o derivarlo del estado).
- No hay cancelación en v1; no mostrar un botón que no funciona.

### 05 · Clips listos

- Panel izquierdo “Lote”: seis filas con check sage, título, timecode y peso;
  resumen 6 / 4:27 / 1.2 GB.
- Stage: grid 3×2 de tarjetas 9:16 (146×259), duración, play (abre el archivo),
  título a dos líneas, “1080×1920 · listo”. Header con “6 de 6” + “Abrir carpeta”.
- Inspector “Resumen”: 06 clips, 04:27, 1.2 GB, formato, subtítulos, audio,
  encuadre, duración; path de la carpeta; **Abrir carpeta** primario y **Volver a
  candidatos** secundario.
- Status bar: archivos escritos, selección, versión.

### Estados vacíos / error

- Sin clips: “Todavía no hay clips. Elegí un video y generá el primero.” + CTA.
- Sin candidatos: “No encontramos momentos con suficiente gancho. Probá con otra
  duración o revisá la transcripción.”
- Error de key: banner “AssemblyAI rechazó la key (401). Revisala en Ajustes.”
- ffmpeg roto: banner con el path esperado y “Volver a descargar”.
- Nunca usar emojis como estado; usar dot + label + color.

---

## 7. Mapeo a iced 0.14

### Módulos propuestos (UI en el binario)

```
bin/main.rs                 # composición + wiring de Tasks
bin/ui/mod.rs
bin/ui/theme.rs             # tokens + Theme::custom + style fns
bin/ui/icons.rs             # Lucide embebido (svg::Handle)
bin/ui/widgets/             # cand_row, badge, segmented, field, switch, stat
bin/ui/screens/             # setup, source, candidates, working, clips
```

La lógica sigue en `src/app.rs`; la UI solo dibuja estado y emite `Message`.

### Tema y estilos

```rust
use iced::theme::Palette;
use iced::{Color, Theme};

pub const CANVAS: Color = Color::from_rgb8(0x0B, 0x0A, 0x08);
pub const PANEL: Color = Color::from_rgb8(0x12, 0x11, 0x0E);
pub const TEXT: Color = Color::from_rgb8(0xF4, 0xEF, 0xE4);
pub const TEXT_2: Color = Color::from_rgb8(0xA7, 0x9F, 0x90);
pub const LINE: Color = Color::from_rgb8(0x2A, 0x26, 0x1F);
pub const ACCENT: Color = Color::from_rgb8(0xF0, 0xA2, 0x4A);
pub const OK: Color = Color::from_rgb8(0x9B, 0xC4, 0x9A);
pub const DANGER: Color = Color::from_rgb8(0xE2, 0x60, 0x4C);

pub fn theme() -> Theme {
    Theme::custom(
        "FreeReels",
        Palette {
            background: CANVAS,
            text: TEXT,
            primary: ACCENT,
            success: OK,
            warning: ACCENT,
            danger: DANGER,
        },
    )
}
```

Importante: `Theme::custom` genera un `Extended` a partir de esos seis colores.
Para las superficies cálidas (`panel`, `raised`, `line`) **no** usar
`extended_palette()`: usar las constantes en las style functions. Así el tema
base resuelve texto/foco y nosotros controlamos el resto.

```rust
use iced::widget::container;
use iced::{Background, Border};

pub fn panel() -> impl Fn(&Theme) -> container::Style {
    |_| container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border { width: 1.0, color: LINE, radius: 0.0.into() },
        ..Default::default()
    }
}
```

### Fuentes

```rust
iced::application(boot, update, view)
    .font(include_bytes!("../../assets/fonts/InstrumentSans.ttf"))
    .font(include_bytes!("../../assets/fonts/InstrumentSerif-Regular.ttf"))
    .font(include_bytes!("../../assets/fonts/JetBrainsMono.ttf"))
    .default_font(Font::with_name("Instrument Sans"))
    .theme(theme)
    .window_size((1280.0, 860.0))
    .run()
```

Para títulos: `text(...).font(Font::with_name("Instrument Serif")).size(29)`.
Verificar que cosmic-text resuelva la variable font; si no, usar instancias
estáticas (Regular/Medium/SemiBold) y sumar ~200 KB.

### Iconos

- Activar `svg` en `iced` y embeber los SVG de [Lucide](https://lucide.dev)
  (ISC) en `assets/icons/`.
- `svg::Handle::from_memory(include_bytes!(...))`; cachear los handles en
  `LazyLock` para no parsear en cada frame.
- Tamaño 16 px, stroke 1.6; color con `.style(|_, _| svg::Style { color: Some(TEXT_2) })`.
- Set mínimo: film, list-checks, grid, sliders, help, folder, external-link,
  play, check, chevron-down, mic, message.

### Thumbnails y mapa

- Activar `image`; extraer frames con ffmpeg (`-ss`, `-frames:v 1`, `crop` 9:16,
  `scale` 168×299) y cachear en `paths::data_dir()/thumbs/`.
- Para el mapa: 12–24 frames equiespaciados; una sola invocación de ffmpeg con
  `fps=1/…` o varias en paralelo. Cachear por hash de path + mtime.
- El mapa se puede armar con `stack![fila_de_images, bandas, playhead]` o con un
  `canvas` propio. El canvas da posicionamiento exacto; el stack es más simple
  para el prototipo.
- Las bandas se derivan de `Segment.start_ms/end_ms` y `source_duration_secs`.
  No hace falta tocar el pipeline.
- Redondeo de imágenes: `container(image).clip(true)` recorta rectangular. Si se
  quiere esquina redondeada real, usar `canvas` o aceptar 2 px de radio. Es el
  único punto donde el mockup puede no ser 1:1.

### Estado nuevo (mínimo)

- `State.active_candidate: Option<usize>` + `Message::PreviewCandidate(usize)`.
- `State.thumbs: Vec<Option<PathBuf>>` (o `HashMap<usize, PathBuf>`).
- `State.source_keyframes: Vec<PathBuf>`.
- `State.last_error: Option<UiError>` para el banner.
- `Progress` con el título del clip actual (o derivarlo de `clips` + `done`).
- Nada de playback: `Message::OpenSourceAt(u64)` abre el archivo en el SO.

### Ventana

- v1: `decorations: true` (nativo). El mockup integra el titlebar solo como
  referencia.
- Si más adelante se quiere chrome propio: `decorations: false` +
  `mouse_area` en la barra → `window::drag(id)`, y `drag_resize` en los bordes.
  Es una fase aparte; no bloquea el rediseño.

---

## 8. Plan de implementación

| Fase | Qué | Días | Resultado |
|---|---|---|---|
| **0. Sistema** | `theme.rs`, fuentes, style fns, iconos base, ventana 1280×860 | 0.5–1 | La app actual ya se ve “FreeReels” sin cambiar layout |
| **1. Shell + Setup + Fuente** | Rail, appbar, status bar, pantalla de setup, drop zone, estados | 1.5–2 | Flujo de entrada completo; se elimina el formulario tosco |
| **2. Candidatos + mapa** | Filas, activo/selección, marco 9:16, guías, subtítulo, mapa, thumbs | 2–3 | La pantalla principal del mockup, funcionando |
| **3. Trabajando + Clips** | Cola, barra por clip, grid de resultados, abrir carpeta | 1–2 | Cierre del flujo |
| **4. Pulido** | Foco teclado, atajos, empty/error, responsive, QA visual | 1–2 | Se siente terminado |

Total: **6–9 días** de una persona. La fase 0 + 1 ya cambia el 80% de la
percepción; el mapa y las thumbnails son la fase 2.

### Orden sugerido para el primer PR

1. `bin/ui/theme.rs` + fuentes + `application().font(...)`.
2. Restyle de los widgets existentes (container, button, text_input, checkbox,
   progress_bar, scrollable) con los tokens.
3. Ventana 1280×860 + status bar.
4. `cargo fmt`, `cargo clippy --all-targets`, `cargo test`.

Sin tocar `src/app.rs` ni `pipeline.rs` en ese PR.

### Qué es piel y qué es lógica nueva

| Solo piel (sin lógica) | Lógica chica | Feature nueva (diferir) |
|---|---|---|
| Paleta, tipo, spacing, bordes | Thumbnails con ffmpeg | Karaoke palabra por palabra |
| Shell de 3 paneles + rail | Fila activa vs seleccionada | Seguimiento de cara (YuNet) |
| Setup y tarjetas de conexión | Drop de archivo (`FileDropped`) | Presets de subtítulos |
| Mapa con bandas de candidatos | Abrir clip/fuente en el SO | Playback embebido |
| Barra de progreso (`Progress` ya existe) | Atajos ⌘O / ⌘Enter | Command palette |
| Grid de clips listos | Cache de thumbs | Tema claro |

**Ojo:** el mockup muestra dos cosas que hoy no están y están marcadas como
“pronto” o fase 2: el resaltado de la palabra activa en ámbar (hoy los cues son
de 4 palabras, sin color por palabra) y el seguimiento de cara. El resto es
piel sobre datos que ya existen.

---

## 9. Riesgos y decisiones abiertas

1. **Esquinas redondeadas en imágenes.** `container.clip` recorta rectangular.
   Si el radio es importante, canvas; si no, thumbnails con 2 px de radio o
   rectos. Verificar en el spike antes de prometerlo.
2. **Fuentes variables.** Probar `InstrumentSans.ttf` en iced/cosmic-text; si
   falla, instancias estáticas. Pesar el binario: ~460 KB las tres familias.
3. **Costo de thumbnails.** 8 candidatos + 24 frames del mapa = 32 frames. Con
   caché y una sola pasada de ffmpeg es aceptable; medir en un video de 2 h.
4. **Ventana mínima.** 1100×720 es el piso para que el frame 9:16 y el inspector
   respiren. Por debajo, drawer.
5. **Serif vs sans en títulos.** Es la decisión más “de gusto”. Si el usuario
   prefiere algo más neutro, se cambia `Instrument Serif` por `Instrument Sans`
   SemiBold sin tocar el resto del sistema.
6. **Chrome propio.** No entra en v1. El mockup lo muestra integrado, pero la
   implementación usa el titlebar nativo; la diferencia visual es de 34 px.

---

## 10. Cómo ver los mockups

```bash
# Abrir el HTML (tres pantallas apiladas)
open docs/design/freereels-redesign.html

# Una sola pantalla, para captura
open "docs/design/freereels-redesign.html?board=setup"
open "docs/design/freereels-redesign.html?board=work"
open "docs/design/freereels-redesign.html?board=done"
```

Los PNG están a 2× (2720×1720). El HTML usa fuentes locales en
`docs/design/fonts/` e imágenes de Unsplash **solo como maqueta**; en la app
real esos frames salen del video del usuario.

---

## 11. Referencias

- Linear: <https://linear.app> · tokens: <https://github.com/feimacode/open-design-agent-kit/blob/f99b3caeb91b7410d54610f3a2e41744adfccff7/packages/content/assets/open-design/design-systems/linear-ios/DESIGN.md>
- OpusClip editor upgrade: <https://opusclip.canny.io/changelog/editor-upgrade>
- OpenScreen design system: <https://github.com/getopenscreen/openscreen/blob/main/design/DESIGN.md>
- iced 0.14 docs: <https://docs.rs/iced/0.14.0/iced/> · Context7: `/iced-rs/iced/0.14.0`
- iced-themer: <https://crates.io/crates/iced-themer>
- Lucide icons: <https://lucide.dev>
- Instrument Sans/Serif: <https://fonts.google.com/specimen/Instrument+Sans> · <https://fonts.google.com/specimen/Instrument+Serif>
- JetBrains Mono: <https://fonts.google.com/specimen/JetBrains+Mono>
