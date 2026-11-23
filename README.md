# FreeReels

App de escritorio open source y minimalista que convierte videos largos
(podcasts, entrevistas, charlas) en **clips verticales 9:16 con subtítulos
quemados**, sin servidores, cuentas ni base de datos.

Un solo binario nativo en Rust. La lógica vive en `src/` (librería) y el
binario (`bin/main.rs`) solo dibuja la UI de iced.

## Qué hace hoy

- Elegís el video con el **explorador nativo** del SO (o pegás la ruta).
- Extrae **solo el audio** con ffmpeg y lo transcribe con **AssemblyAI**
  (timestamps por palabra). Un podcast de 2 h sube ~60-100 MB, no el video.
- Propone hasta **20 candidatos repartidos por todo el video** con la
  heurística, o con **ChatGPT usando tu suscripción** ("Sign in with ChatGPT",
  sin API key de OpenAI). Usa el modelo **`sol` más nuevo** que exponga tu
  cuenta; el nombre se muestra al analizar y queda en `job.json`.
- Vos **destildás** los candidatos que no querés y renderizás solo los elegidos.
- Cada clip sale **1080×1920** con crop centrado y subtítulos `.ass` quemados.
- Escribe los clips y un `job.json` (candidatos, elegidos, transcript) en el
  directorio de datos.

## Qué no hace todavía

- YouTube / yt-dlp (solo archivos locales).
- Crop por detección de cara (YuNet): el crop es centrado.
- Auto-descarga de ffmpeg, instaladores y firma.
- Validación de la firma del ID token de ChatGPT contra el JWKS de OpenAI
  (se validan emisor, audiencia, nonce y expiración).

## Requisitos

- Rust 1.88 o posterior.
- **ffmpeg** con `libass` (filtro `ass`) y `libx264`. Tiene que estar en el
  `PATH` o apuntado con `FREEREELS_FFMPEG=/ruta/a/ffmpeg`. La app verifica ambas
  capacidades al arrancar y no deja avanzar si falta algo.

  En macOS, el `ffmpeg` de Homebrew **no incluye libass**; instalá `ffmpeg-full`
  y apuntalo (es keg-only):

  ```bash
  brew install ffmpeg-full
  export FREEREELS_FFMPEG="$(brew --prefix ffmpeg-full)/bin/ffmpeg"
  ```
- Una API key de **AssemblyAI**. Se guarda en el keychain del sistema
  (Keychain en macOS, Credential Manager en Windows, Secret Service en Linux),
  nunca en texto plano.
  Las builds de desarrollo (`cargo run`) guardan los secretos en
  `dev-secrets.json` (permisos 0600) para no pelear con los diálogos de macOS
  al recompilar; el release usa el keychain. `FREEREELS_SECRETS=keychain`
  fuerza el llavero también en desarrollo.
- Opcional: una cuenta de ChatGPT Plus/Pro/Business para elegir candidatos con
  la suscripción (el flujo de OpenAI para apps open source está en preview).
  La sesión OAuth también se guarda en el keychain.

## Cómo correr

```bash
cargo run
```

1. Pegá la key de AssemblyAI y guardala.
2. Opcional: **Conectar con ChatGPT** para que proponga los candidatos usando
   tu suscripción. Si no, se usa la heurística local.
3. **Elegir…** abre el explorador de archivos; después **Analizar** muestra el
   encuadre antes de gastar una transcripción
   (`1920×1080 → recorte 606×1080 → 1080×1920`).
4. **Buscar candidatos** transcribe y propone los clips.
5. Destildá los que no te sirvan y tocá **Generar N clip(s)**.
6. **Abrir carpeta de clips** te lleva al resultado.

Los datos viven en:

- macOS: `~/Library/Application Support/freereels`
- Windows: `%APPDATA%\freereels`
- Linux: `~/.local/share/freereels`

Cada corrida escribe `clips/run-<timestamp>/`. `FREEREELS_DATA_DIR` pisa el
directorio base (útil para pruebas y modo portable).

## Tests

```bash
cargo test --lib              # unitarios, sin ffmpeg ni red
cargo test                    # + integración contra ffmpeg real
cargo clippy --all-targets    # debe quedar limpio
cargo fmt
```

Hoy hay **142 tests unitarios + 9 de integración**. La estrategia y qué NO se
prueba están en [`docs/TESTING.md`](docs/TESTING.md).
El pipeline se prueba de punta a punta con un transcriptor de fixture
(`transcribe::Fixture`), sin red y sin gastar transcripciones.

El estado y los próximos pasos están en [`docs/PLAN.md`](docs/PLAN.md).

## Licencia

**Pendiente de definir** antes del primer release. Candidatas: MIT (permisiva)
o AGPL-3.0 (copyleft, coherente con la herencia de SupoClip).
