# Estrategia de testing — FreeReels

> Documento de referencia. Responde a "¿qué se prueba, con qué, y qué NO se
> prueba?" para que las decisiones no se re-litiguen en cada PR.

## Principio rector

**Cada capa se prueba con la herramienta más barata que todavía pruebe algo
real.**

El orden de preferencia, y la razón de cada nivel:

| Nivel | Herramienta | Velocidad | Qué atrapa |
|---|---|---|---|
| 1. Función pura | `#[test]` en el módulo | microsegundos | Lógica, bordes, casos raros |
| 2. Integración | `tests/*.rs` + binario real | segundos | Que el filtro generado funcione |
| 3. Humo manual | Script + video real | minutos | Que se vea bien |
| 4. Red | Ninguna por ahora | — | Ver "Lo que no se prueba" |

No saltamos niveles. Un test de integración que no tiene un unit test detrás
suele estar probando lo que la librería hace, no lo que nosotros hacemos.

## 1. Tests unitarios (dentro del módulo)

Viven junto al código, en `#[cfg(test)] mod tests`. Son la mayoría.

### Qué se prueba

- **`render.rs`** — matemática de crop. Los casos que rompen de verdad:
  - Fuente 16:9, 4:3, 9:16 exacto, cuadrada, extremadamente vertical.
  - Que **todo** ancho/alto/offset salga par (H.264 4:2:0 lo exige).
  - Que el crop nunca se salga de la fuente.
  - Que `scale` + `crop` aterricen exactamente en 1080×1920.
- **`subtitle.rs`** — generación ASS:
  - Timestamps en centésimas, no milisegundos (el bug clásico).
  - Tiempos relativos al inicio del segmento, no a la fuente.
  - Palabras fuera del rango descartadas.
  - Escape de llaves (un `{` sin escapar hace que libass interprete un override).
  - `PlayResX/Y` coincide con la resolución real.
- **`paths.rs`** — rutas por plataforma, con `Platform` como enum para probar
  las tres en una sola máquina; y `slugify` para nombres de archivo seguros
  (acentos, emojis, caracteres reservados de Windows, títulos vacíos, tope de
  60 caracteres).
- **`ffmpeg.rs`** — `exec` incluye el **stderr real** en el error (un filtro mal
  armado no puede confundirse con "falló"); parseo de metadata: dimensiones,
  duración y presencia de audio.
- **`chatgpt.rs`** — PKCE contra el vector del RFC 7636, URL de autorización
  (registro nuevo y reconexión), callback, claims del ID token (nonce,
  audiencia, emisor, expiración), refresh, elección de modelo y parseo del
  stream SSE de la Responses API. El flujo con navegador **no** se testea
  automáticamente: requiere una cuenta real.
- **`transcribe.rs`** — `parse_transcript` sobre un fixture real de AssemblyAI
  (`tests/fixtures/transcript.json`), JSON roto con contexto, respuesta sin
  palabras, campos desconocidos ignorados.
- **`config.rs`** — `MemoryStore` permite probar el pipeline sin tocar el
  keychain real del usuario.
- **`select.rs`** — agrupado de frases, heurística, **generación de candidatos
  repartidos por todo el video** (sin solaparse), muestreo parejo y corte del
  transcript en slices para el LLM.
- **`render.rs`** — además de la geometría: `clip_timing` (recorte de un
  segmento que excede el video), escape de rutas para el filtergraph,
  `build_filter_chain`, `audio_filter` y `render_args` (verifica que `-ss` vaya
  **antes** de `-i` y que `-map 0:a?` sea opcional).
- **`pipeline.rs`** — `job.json` con roundtrip serde (incluye candidatos),
  etiquetas de progreso, tope de candidatos, y que un archivo inexistente falle
  **antes** de gastar una transcripción.
- **`app.rs`** — transiciones del flujo completo: picker → analizar → buscar
  candidatos → destildar → renderizar solo los elegidos → volver a candidatos.
  También que un progreso tardío no pise el estado final.

### Convenciones

- **Nombre del test = qué se prueba, no qué función se llama.**
  `square_source_crops_width_to_nine_sixteen` ✓ / `test_crop` ✗.
- **Un `assert` conceptual por test.** Si falla, el nombre ya dice qué pasó.
- **Los bordes son el test.** Un caso feliz prueba poco; agregá el cero, el
  impar, el extremo, el vacío.
- **Nada de IO en tests unitarios.** Si necesitás disco o red, es integración.

## 2. Tests de integración (carpeta `tests/`)

### `tests/ffmpeg_integration.rs`

Ejecutan **ffmpeg de verdad**. Prueban lo que un unit test no puede: que los
filtros que generamos producen un archivo válido.

- Generan el video de entrada con `lavfi` (no dependen de archivos externos).
- Verifican la **geometría del archivo resultante**, no solo que el comando
  salga con código 0. Un ffmpeg puede "funcionar" y producir 1080×1920
  estirado cuando queríamos crop.
- `render_clip` completo: 1080×1920, audio presente, y un segmento de 10 s
  sobre un video de 2 s **recortado** en vez de fallar. También un video mudo.
- El pipeline completo con `Fixture` + video sintético de 20 s: `prepare` no
  escribe clips, `render` genera solo lo elegido, orden del progreso, y
  `job.json` que se parsea de vuelta.
- Extracción de audio previa al upload: el `.m4a` tiene audio y **no** video.
- El filtro `ass=` sobrevive a una ruta con `:`, espacios, comas, corchetes,
  `;`, `=` y comillas (el escape necesita **tres** barras: filtro + opciones).
- **Los subtítulos se ven**: sobre una fuente negra, el test cuenta píxeles
  claros en el frame. Un clip puede salir 1080×1920 con exit 0 y no mostrar
  texto si `MarginV` queda fuera de cuadro o libass no encuentra fuente.
- El test guardia `bad_filter_produces_a_clear_failure` comprueba que un filtro
  inválido **sí** falla: si ffmpeg aceptara basura, los otros tests no
  probarían nada.

### Manejo de dependencias externas

Si ffmpeg no está, los tests **se saltean con mensaje**, no fallan. La
distinción importa: un rojo por "falta una herramienta" entrena a la gente a
ignorar el rojo. Emiten `SKIP: ...` por stderr.

Lo mismo con libass: un ffmpeg sin `ass` saltea los tests que queman
subtítulos. En macOS el `ffmpeg` estándar de Homebrew **no trae libass**;
`ffmpeg::resolve` busca primero `ffmpeg-full` (`/opt/homebrew/opt/ffmpeg-full/bin`
y `/usr/local/opt/ffmpeg-full/bin`), o podés apuntar la variable manualmente:

```bash
FREEREELS_FFMPEG="$(brew --prefix ffmpeg-full)/bin/ffmpeg" cargo test
```

### Por qué los tests de red NO están todavía

`transcribe.rs` y `select.rs` pegan a APIs que cuestan plata y necesitan keys
reales. El **parseo ya está separado del transporte** (`parse_transcript`), así
que la parte que puede fallar por un cambio de formato está cubierta con el
fixture. Lo que falta es el flujo HTTP completo, y para eso haría falta:
- claves de test (AssemblyAI y cada proveedor de LLM), o
- un servidor HTTP local (wiremock) que replique las respuestas.

Hoy no bloquea el prototipo y no se paga en cada corrida.

## 3. Humo manual (checklist)

Antes de cada release, con un video real de 10-15 min (podcast horizontal):

- [ ] El clip sale 1080×1920 (no estirado).
- [ ] Los subtítulos se ven, legibles, sin cortarse en los bordes.
- [ ] La sincronización de subtítulos está en ±150 ms.
- [ ] El audio no tiene cortes ni clicks.
- [ ] El crop no corta caras (este es el punto que los tests no pueden cubrir).
- [ ] Funciona en macOS **y** Windows.

El último punto es el único que necesita hardware físico. Se resuelve con un
`cargo check` en CI (ver más abajo) **más** una corrida real.

## 4. Nivel de red (futuro)

Cuando se encare:

1. Extraer el parseo de respuesta a funciones puras:
   `parse_transcript(&str) -> Result<Vec<Word>>`. Test unitario con JSON
   guardado en `tests/fixtures/`.
2. Tests de wiremock opcional para el flujo HTTP completo.
3. Nunca en CI sin claves de test: un test de integración que requiere
   credenciales pagas es un flake caro.

## Lo que NO se prueba (y por qué)

| Qué | Por qué no | Qué se hace en su lugar |
|---|---|---|
| UI (iced) | Costo/beneficio malo para una ventana chica | Script de humo manual |
| La calidad del crop en caras | No hay oráculo objetivo | Revisión visual con 3 videos |
| El keychain real | Requiere permisos del SO; en CI es frágil | `MemoryStore` + el doctor de ffmpeg |
| La descarga de ffmpeg | Depende de sitios de terceros | Test del `resolve` solo |

## CI (pendiente de crear)

Matrix `ubuntu / macos-latest / windows-latest` con:

```yaml
cargo check --all-targets   # atrapa roturas de compilación por SO
cargo test --lib            # unitarios
cargo test --test ffmpeg_integration  # instalar ffmpeg antes
```

El `cargo check` en Windows es **el** test más importante que no tenemos:
detecta que `#[cfg(windows)]` compile, que las rutas sean válidas y que no haya
código dependiente de Unix.

## Estado actual

```
156 tests unitarios    (lib)
  9 tests integración  (ffmpeg real)
────────────────────────────────────
 154 total, todos en verde
```

## Reglas para agregar tests

1. **¿La lógica tiene un borde claro?** → unit test, siempre.
2. **¿Genera un comando o filtro para una herramienta externa?** → integración.
3. **¿Requiere una key o una cuenta?** → no todavía; primero separar el parseo.
4. **¿Es una preferencia visual?** → checklist manual, no test.
