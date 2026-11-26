//! Localización y verificación del binario de ffmpeg.
//!
//! FreeReels depende de dos cosas del binario: poder **codificar** (libx264) y
//! poder **quemar subtítulos** (filtro `ass`, que requiere libass). Las builds
//! varían: si la que se descargó no trae libass, la feature central del producto
//! no existe y el usuario no puede saberlo hasta que todo falla.
//!
//! Por eso hay un *doctor* (`probe`) que se corre una vez y cachea el resultado.

use crate::paths;
use anyhow::Context;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Clave de la variable de entorno: permite apuntar a un ffmpeg propio.
pub const ENV_OVERRIDE: &str = "FREEREELS_FFMPEG";

/// Capacidades que la app necesita del binario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities {
    pub has_ass_filter: bool,
    pub has_libx264: bool,
}

impl Capabilities {
    /// Todo lo que el pipeline exige hoy.
    pub fn is_ready(&self) -> bool {
        self.has_ass_filter && self.has_libx264
    }

    /// Qué falta, en lenguaje humano (para la pantalla de setup).
    pub fn missing(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if !self.has_ass_filter {
            missing.push("libass (subtítulos quemados)");
        }
        if !self.has_libx264 {
            missing.push("libx264 (codificación H.264)");
        }
        missing
    }
}

/// De dónde salió el binario elegido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// `FREEREELS_FFMPEG` apuntó a este path.
    Override(PathBuf),
    /// Es el que descargó la app en su directorio de tools.
    Managed(PathBuf),
    /// Está en el PATH del sistema (`/usr/local/bin`, Homebrew, apt...).
    SystemPath(PathBuf),
}

/// `origin` + la ruta concreta a ejecutar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub program: PathBuf,
    pub origin: Origin,
}

impl Resolved {
    pub fn program(&self) -> &Path {
        &self.program
    }
}

/// Busca el ffmpeg a usar, en este orden de precedencia:
///
/// 1. `FREEREELS_FFMPEG` (prueba y override explícito del usuario).
/// 2. El binario descargado por la app en `tools_dir()`.
/// 3. Builds completas conocidas del sistema (ej. `ffmpeg-full` en macOS) y
///    el `PATH`.
///
/// No descarga nada: la descarga es una acción de red que la UI decide y
/// muestra, no un efecto colateral de resolver una ruta.
pub fn resolve() -> Option<Resolved> {
    let name = paths::exe_name("ffmpeg");

    if let Some(path) = std::env::var_os(ENV_OVERRIDE).map(PathBuf::from)
        && path.is_file()
    {
        return Some(Resolved {
            program: path.clone(),
            origin: Origin::Override(path),
        });
    }

    let managed = paths::tools_dir().join(&name);
    if managed.is_file() {
        return Some(Resolved {
            origin: Origin::Managed(managed.clone()),
            program: managed,
        });
    }

    for dir in paths::Platform::host().system_tool_dirs() {
        let candidate = dir.join(&name);
        if candidate.is_file() {
            return Some(Resolved {
                origin: Origin::SystemPath(candidate.clone()),
                program: candidate,
            });
        }
    }

    find_in_path(&name, env_path())
}

/// Separador de la variable PATH: `;` en Windows, `:` en el resto.
fn path_list_separator() -> char {
    if cfg!(windows) { ';' } else { ':' }
}

fn env_path() -> Option<std::ffi::OsString> {
    std::env::var_os("PATH")
}

/// Busca un ejecutable en un PATH dado. Separado del entorno para poder
/// probarlo sin tocar variables de proceso.
fn find_in_path(name: &str, path_var: Option<std::ffi::OsString>) -> Option<Resolved> {
    let path_var = path_var?;
    let separator = path_list_separator();
    for dir in path_var.to_string_lossy().split(separator) {
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(dir).join(name);
        if candidate.is_file() {
            return Some(Resolved {
                origin: Origin::SystemPath(candidate.clone()),
                program: candidate,
            });
        }
    }
    None
}

/// Consulta `ffmpeg -hide_banner -filters` y `-encoders` para saber si el
/// binario sirve. Es la única forma confiable: el nombre del binario no dice
/// nada y las builds varían.
pub fn probe(program: &Path) -> anyhow::Result<Capabilities> {
    let version = run(program, &["-hide_banner", "-version"])?;
    let filters = run(program, &["-hide_banner", "-filters"])?;
    let encoders = if version.contains("--enable-libx264") {
        // La build declara libx264: no hace falta listar encoders.
        String::new()
    } else {
        run(program, &["-hide_banner", "-encoders"])?
    };

    Ok(Capabilities {
        has_ass_filter: lists_token(&filters, "ass"),
        has_libx264: version.contains("--enable-libx264") || lists_token(&encoders, "libx264"),
    })
}

/// Ejecuta un programa y exige que termine con éxito.
///
/// La razón de existir: cuando ffmpeg falla, `Command::output()` no dice nada
/// útil. Sin el stderr real, el usuario (y el test) solo ve "falló" y no puede
/// distinguir un filtro mal armado de un archivo inexistente. El error incluye
/// la cola del log, acotada para no volcar megabytes en la UI.
pub fn exec<I, S>(program: &Path, args: I) -> anyhow::Result<Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<OsString> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_os_string())
        .collect();

    let mut command = Command::new(program);
    command.args(&args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Sin esto, cada corrida abre una consola negra en Windows.
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .output()
        .map_err(|e| anyhow::anyhow!("no se pudo ejecutar {}: {e}", program.display()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        // ffmpeg escribe el detalle en stderr; si no hubo, stdout es el plan B.
        let log = if stderr.trim().is_empty() {
            &stdout
        } else {
            &stderr
        };
        anyhow::bail!(
            "{} falló ({}):\n{}",
            program.display(),
            output.status,
            tail(log, MAX_ERROR_LOG_CHARS)
        );
    }
    Ok(output)
}

/// Cuántos caracteres del log de ffmpeg viajan en un error.
const MAX_ERROR_LOG_CHARS: usize = 4_000;

/// Últimos `max_chars` caracteres, respetando límites de UTF-8. El log de
/// ffmpeg termina con el error real; el principio es ruido de build.
fn tail(text: &str, max_chars: usize) -> &str {
    let total = text.chars().count();
    if total <= max_chars {
        return text;
    }
    let start = text
        .char_indices()
        .nth(total - max_chars)
        .map(|(index, _)| index)
        .unwrap_or(0);
    &text[start..]
}

fn run(program: &Path, args: &[&str]) -> anyhow::Result<String> {
    let output = exec(program, args)?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(text)
}

/// `true` si `needle` aparece como token suelto, no como substring. Evita que
/// `ass` matchee `class`, `pass` o `measure`.
fn lists_token(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| c.is_whitespace() || c == ',' || c == '|')
        .any(|token| token == needle)
}

/// Datos de un archivo de video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    /// Si no hay pista de audio, el render no debe intentar mapearla ni
    /// aplicarle fades: un video mudo es un caso válido, no un error.
    pub has_audio: bool,
}

/// Argumentos para extraer solo el audio, mono a 16 kHz.
///
/// AssemblyAI transcribe habla: no necesita el video. Extraer el audio antes de
/// subir convierte un archivo de 2 h y varios GB (que excede el límite de
/// 2.2 GB de `/v2/upload`) en ~60-100 MB, y evita leer el video entero en RAM.
pub fn audio_extract_args(source: &Path, out: &Path) -> Vec<OsString> {
    vec![
        "-hide_banner".into(),
        "-y".into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
        "-vn".into(),
        // Sin pista de audio no hay nada que transcribir: que falle acá y no
        // con un error críptico de AssemblyAI.
        "-map".into(),
        "0:a:0".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "16000".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "64k".into(),
        // `moov` al principio: algunos decodificadores solo miran la cabecera y
        // con el átomo al final no reconocen el archivo.
        "-movflags".into(),
        "+faststart".into(),
        out.as_os_str().to_os_string(),
    ]
}

/// Extrae el audio de un video a `out` (m4a/AAC). Ver [`audio_extract_args`].
pub fn extract_audio(program: &Path, source: &Path, out: &Path) -> anyhow::Result<()> {
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("no se pudo crear {}", parent.display()))?;
    }
    exec(program, audio_extract_args(source, out)).with_context(|| {
        format!(
            "no se pudo extraer el audio de {} (¿tiene pista de audio?)",
            source.display()
        )
    })?;
    Ok(())
}

/// Duración en segundos de un archivo, vía `ffmpeg -i`.
///
/// No usamos `ffprobe` aparte a propósito: la app resuelve **un** binario de
/// ffmpeg (`ffmpeg::resolve`) y no hay garantía de que `ffprobe` esté al lado.
/// El `-i` de ffmpeg imprime la misma metadata.
pub fn ffprobe_duration(program: &Path, file: &Path) -> anyhow::Result<f64> {
    probe_video(program, file).map(|info| info.duration_secs)
}

/// Lee ancho, alto y duración con `ffmpeg -i`. No decodifica: ffmpeg imprime
/// la metadata del stream y sale con error (no hay salida especificada), lo
/// cual es esperado y no un fallo.
pub fn probe_video(program: &Path, file: &Path) -> anyhow::Result<VideoInfo> {
    let mut command = Command::new(program);
    command.args(["-hide_banner", "-i"]).arg(file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command
        .output()
        .map_err(|e| anyhow::anyhow!("no se pudo ejecutar {}: {e}", program.display()))?;
    let log = String::from_utf8_lossy(&output.stderr);
    parse_video_info(&log).ok_or_else(|| {
        anyhow::anyhow!(
            "no se pudieron leer dimensiones/duración de {}",
            file.display()
        )
    })
}

/// Extrae `WxH` y `Duration: HH:MM:SS.cc` del log de ffmpeg. Puro, para poder
/// testearlo con logs reales y rotos sin ejecutar nada.
pub fn parse_video_info(log: &str) -> Option<VideoInfo> {
    let mut width = None;
    let mut height = None;

    for token in log.split(|c: char| c.is_whitespace() || c == ',') {
        // Los tokens de dimensiones son del estilo "1920x1080" y aparecen junto
        // a "Video:", mientras que "0x1f" o "2x2" en otros contextos no.
        let Some((w, h)) = token.split_once('x') else {
            continue;
        };
        let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) else {
            continue;
        };
        if w >= 16 && h >= 16 {
            width = Some(w);
            height = Some(h);
            break;
        }
    }

    let duration_secs = log
        .split("Duration:")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .and_then(parse_hms);

    Some(VideoInfo {
        width: width?,
        height: height?,
        duration_secs: duration_secs?,
        has_audio: parse_has_audio(log),
    })
}

/// ¿El log de `ffmpeg -i` lista una pista de audio?
///
/// Busca "Audio:" dentro de una línea de stream, no en cualquier lado: un
/// archivo de subtítulos o un metadato que diga "Audio:" no es una pista.
fn parse_has_audio(log: &str) -> bool {
    log.lines()
        .any(|line| line.contains("Stream #") && line.contains("Audio:"))
}

/// `HH:MM:SS.cc` → segundos. `N/A` y basura devuelven `None`.
fn parse_hms(text: &str) -> Option<f64> {
    let text = text.trim();
    let mut parts = text.split(':');
    let hours: f64 = parts.next()?.trim().parse().ok()?;
    let minutes: f64 = parts.next()?.trim().parse().ok()?;
    let seconds: f64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let total = hours * 3600.0 + minutes * 60.0 + seconds;
    total.is_finite().then_some(total)
}

/// Todo lo que la UI necesita para decidir si puede correr.
#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub resolved: Option<Resolved>,
    pub capabilities: Option<Capabilities>,
    pub error: Option<String>,
}

impl DoctorReport {
    pub fn is_ready(&self) -> bool {
        self.capabilities.is_some_and(|c| c.is_ready())
    }
}

/// Resuelve + verifica en un paso.
pub fn doctor() -> DoctorReport {
    let Some(resolved) = resolve() else {
        return DoctorReport {
            resolved: None,
            capabilities: None,
            error: Some("ffmpeg no encontrado (ni en tools/ ni en PATH)".to_string()),
        };
    };
    match probe(resolved.program()) {
        Ok(caps) => DoctorReport {
            resolved: Some(resolved),
            capabilities: Some(caps),
            error: None,
        },
        Err(err) => DoctorReport {
            resolved: Some(resolved),
            capabilities: None,
            error: Some(err.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_executable_in_given_path_list() {
        let dir = std::env::temp_dir().join(format!("freereels-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(paths::exe_name("fake-ffmpeg"));
        std::fs::write(&exe, b"").unwrap();

        let path_var = Some(std::ffi::OsString::from(dir.to_string_lossy().into_owned()));
        let found = find_in_path(&paths::exe_name("fake-ffmpeg"), path_var);
        assert_eq!(found.map(|r| r.program), Some(exe));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_binary_yields_none() {
        let empty = Some(std::ffi::OsString::from(
            std::env::temp_dir().to_string_lossy().into_owned(),
        ));
        assert!(find_in_path("definitivamente-no-existe-xyz", empty).is_none());
        assert!(find_in_path("ffmpeg", None).is_none());
    }

    #[test]
    fn token_matching_is_exact() {
        // `ass` debe matchear solo el token suelto.
        assert!(lists_token(
            "  .S ass              V->V       Render ASS subtitles",
            "ass"
        ));
        assert!(!lists_token(" assclass    pass   measure", "ass"));
        assert!(lists_token("V....D libx264", "libx264"));
    }

    #[test]
    fn capabilities_report_what_is_missing() {
        let c = Capabilities::default();
        assert!(!c.is_ready());
        assert_eq!(c.missing().len(), 2);

        let c = Capabilities {
            has_ass_filter: true,
            has_libx264: true,
        };
        assert!(c.is_ready());
        assert!(c.missing().is_empty());
    }

    #[test]
    fn parses_video_info_from_real_ffmpeg_log() {
        // Extracto real del stderr de `ffmpeg -i`.
        let log = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'clip.mp4':
  Metadata:
    major_brand     : isom
  Duration: 00:01:32.45, start: 0.000000, bitrate: 1234 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p(tv, progressive), 1920x1080, 30 fps
  Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz, stereo, fltp, 128 kb/s
";
        let info = parse_video_info(log).expect("debe parsear");
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
        assert!((info.duration_secs - 92.45).abs() < 1e-6);
        assert!(info.has_audio);
    }

    #[test]
    fn detects_a_video_without_an_audio_stream() {
        let log = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'mudo.mp4':
  Duration: 00:00:02.00, start: 0.000000, bitrate: 200 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p(tv, progressive), 1280x720, 30 fps
";
        let info = parse_video_info(log).expect("debe parsear");
        assert!(!info.has_audio, "no hay línea de Audio:");
    }

    #[test]
    fn audio_metadata_alone_is_not_an_audio_stream() {
        // "Audio:" puede aparecer en un tag o en el nombre de un archivo; solo
        // cuenta si está en una línea de stream.
        let log = "\
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'Audio: demo.mp4':
  Metadata:
    comment         : Audio: grabado en vivo
  Duration: 00:00:10.00, start: 0.000000, bitrate: 200 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p(tv, progressive), 640x360, 30 fps
";
        let info = parse_video_info(log).expect("debe parsear");
        assert!(!info.has_audio);
    }

    #[cfg(unix)]
    fn shell() -> PathBuf {
        PathBuf::from("sh")
    }

    #[cfg(windows)]
    fn shell() -> PathBuf {
        PathBuf::from("cmd")
    }

    #[cfg(unix)]
    fn fail_args() -> Vec<&'static str> {
        vec!["-c", "echo 'boom real' >&2; exit 3"]
    }

    #[cfg(windows)]
    fn fail_args() -> Vec<&'static str> {
        vec!["/C", "echo boom real 1>&2 & exit /b 3"]
    }

    #[test]
    fn audio_extraction_drops_video_and_downmixes() {
        let args: Vec<String> = audio_extract_args(
            Path::new("/videos/podcast.mp4"),
            Path::new("/tmp/audio.m4a"),
        )
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
        assert!(args.contains(&"-vn".to_string()));
        assert!(args.windows(2).any(|w| w == ["-map", "0:a:0"]));
        assert!(args.windows(2).any(|w| w == ["-ac", "1"]));
        assert!(args.windows(2).any(|w| w == ["-ar", "16000"]));
        assert!(args.windows(2).any(|w| w == ["-movflags", "+faststart"]));
        assert_eq!(args.last().unwrap(), "/tmp/audio.m4a");
        assert!(args.iter().any(|a| a == "-i"));
        assert!(
            args.iter().position(|a| a == "-i").unwrap()
                < args.iter().position(|a| a == "-map").unwrap()
        );
    }

    #[test]
    fn exec_failure_reports_the_real_stderr() {
        // DoD de T2: el error de un comando inválido incluye el stderr, no
        // solo "falló". Sin esto, un filtro mal armado es indistinguible de un
        // archivo inexistente.
        let error = exec(&shell(), fail_args()).expect_err("debe fallar");
        let message = error.to_string();
        assert!(
            message.contains("boom real"),
            "mensaje sin stderr: {message}"
        );
        assert!(message.contains("3"), "mensaje sin exit code: {message}");
    }

    #[test]
    fn exec_success_returns_stdout() {
        #[cfg(unix)]
        let args = ["-c", "printf hola"];
        #[cfg(windows)]
        let args = ["/C", "echo hola"];

        let output = exec(&shell(), args).expect("debe funcionar");
        assert!(String::from_utf8_lossy(&output.stdout).contains("hola"));
    }

    #[test]
    fn exec_reports_a_missing_binary_clearly() {
        let error = exec(Path::new("no-existe-este-binario-xyz"), ["-v"]).expect_err("debe fallar");
        assert!(error.to_string().contains("no se pudo ejecutar"));
    }

    #[test]
    fn tail_keeps_the_end_of_a_long_log() {
        let text = "x".repeat(100);
        assert_eq!(tail(&text, 10), "x".repeat(10));
        assert_eq!(tail("corto", 10), "corto");
    }

    #[test]
    fn tail_respects_utf8_boundaries() {
        let text = "áéíóúáéíóú";
        let kept = tail(text, 3);
        assert_eq!(kept, "íóú");
        assert_eq!(kept.chars().count(), 3, "no debe partir un carácter");
    }

    #[test]
    fn rejects_logs_without_video_stream() {
        let log = "Input #0, mp3:\n  Duration: 00:03:00.00, bitrate: 128 kb/s\n";
        assert!(
            parse_video_info(log).is_none(),
            "sin dimensiones no hay info"
        );
    }

    #[test]
    fn duration_na_is_rejected() {
        let log = "Duration: N/A, start: 0.0\n Video: h264, 1280x720";
        assert!(parse_video_info(log).is_none());
    }

    #[test]
    fn hms_parsing_is_strict() {
        assert_eq!(parse_hms("00:00:02.00"), Some(2.0));
        assert_eq!(parse_hms("01:02:03.50"), Some(3723.5));
        assert_eq!(parse_hms("N/A"), None);
        assert_eq!(parse_hms("1:2"), None);
        assert_eq!(parse_hms("1:2:3:4"), None);
    }
}
