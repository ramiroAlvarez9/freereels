//! Rutas de la app. **Toda** ruta del proyecto sale de este módulo.
//!
//! Regla del proyecto: nunca construyas rutas con strings ni con `/`. Usá
//! `PathBuf::join`. En Windows el separador es `\` y en mac/Linux `/`, y un
//! `format!("{dir}/clips")` "funciona" en Mac y rompe o genera nombres raros
//! en Windows.
//!
//! Los binarios externos (ffmpeg) **no** van al lado del ejecutable: en macOS
//! el `.app` es un bundle firmado (escribir adentro lo invalida) y en Windows
//! la instalación típica es `C:\Program Files`, que es de solo lectura para un
//! usuario común.

use std::path::{Path, PathBuf};

/// Subcarpeta que identifica a la app en los directorios de datos y de caché.
const APP_DIR: &str = "freereels";

/// Directorio de datos del usuario.
///
/// - macOS: `~/Library/Application Support/freereels`
/// - Windows: `%APPDATA%\freereels`
/// - Linux: `~/.local/share/freereels`
///
/// `FREEREELS_DATA_DIR` lo pisa (tests y modo portable).
pub fn data_dir() -> PathBuf {
    std::env::var_os("FREEREELS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Platform::host().data_root().join(APP_DIR))
}

/// Superficie del SO detrás de `data_dir` y `exe_name`. Existe como enum para
/// poder probar las tres plataformas en la de desarrollo: un error de
/// separador o de extensión en Windows hoy no lo detectaría nadie acá.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    /// La plataforma de esta compilación.
    pub fn host() -> Self {
        match std::env::consts::OS {
            "macos" => Platform::MacOs,
            "windows" => Platform::Windows,
            _ => Platform::Linux,
        }
    }

    /// Base sobre la que cuelga el directorio de la app.
    pub fn data_root(self) -> PathBuf {
        match self {
            Platform::MacOs => home().join("Library").join("Application Support"),
            Platform::Windows => std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home().join("AppData").join("Roaming")),
            Platform::Linux => std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home().join(".local").join("share")),
        }
    }

    /// Extensión de un ejecutable en esta plataforma.
    pub fn exe_name(self, stem: &str) -> String {
        match self {
            Platform::Windows => format!("{stem}.exe"),
            _ => stem.to_string(),
        }
    }

    /// Directorios adicionales de herramientas del sistema que no suelen estar
    /// en `PATH`.
    ///
    /// En macOS, la fórmula estándar `ffmpeg` de Homebrew no incluye `libass`
    /// y la que sí lo trae (`ffmpeg-full`) se instala como *keg-only* fuera de
    /// `/opt/homebrew/bin`. Ponerla primero permite que `ffmpeg::resolve` elija
    /// la build completa aunque ambas estén instaladas.
    pub fn system_tool_dirs(self) -> Vec<PathBuf> {
        match self {
            Platform::MacOs => ["/opt/homebrew", "/usr/local"]
                .into_iter()
                .map(|prefix| {
                    PathBuf::from(prefix)
                        .join("opt")
                        .join("ffmpeg-full")
                        .join("bin")
                })
                .collect(),
            Platform::Windows => {
                let local_app_data = std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| home().join("AppData").join("Local"));
                vec![
                    local_app_data
                        .join("Microsoft")
                        .join("WinGet")
                        .join("Links"),
                ]
            }
            Platform::Linux => Vec::new(),
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Directorio donde viven los binarios externos descargados (ffmpeg, yt-dlp).
pub fn tools_dir() -> PathBuf {
    data_dir().join("tools")
}

/// Archivo JSON donde se guardan las preferencias no sensibles del usuario.
pub fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

/// Archivo de log de diagnóstico persistente (`freereels.log`).
pub fn log_file() -> PathBuf {
    data_dir().join("freereels.log")
}

pub fn clips_dir() -> PathBuf {
    data_dir().join("clips")
}

pub fn cache_dir() -> PathBuf {
    data_dir().join("cache")
}

/// Directorio donde se guardan las transcripciones cacheadas por huella SHA-256
/// del archivo de video.
pub fn transcript_cache_dir() -> PathBuf {
    cache_dir().join("transcripts")
}

/// Nombre de la carpeta de una corrida. Incluye el timestamp para que dos
/// corridas no se pisen los clips (`01-...mp4` se repite en todas).
pub fn run_dir_name(created_at_unix: u64) -> String {
    format!("run-{created_at_unix}")
}

/// Carpeta donde caen los clips de una corrida: `clips/run-<unix>/`.
pub fn run_dir(created_at_unix: u64) -> PathBuf {
    clips_dir().join(run_dir_name(created_at_unix))
}

/// Creación perezosa: solo se toca el disco cuando hace falta, para que
/// `data_dir()` sea pura (y testeable sin efectos).
pub fn ensure_dir(dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    Ok(dir.to_path_buf())
}

/// Nombre del ejecutable de un tool, con la extensión correcta por SO.
/// `ffmpeg` → `ffmpeg.exe` en Windows, `ffmpeg` en mac/Linux.
pub fn exe_name(stem: &str) -> String {
    Platform::host().exe_name(stem)
}

/// Largo máximo de la parte descriptiva de un nombre de archivo.
pub const MAX_SLUG_CHARS: usize = 60;

/// Convierte un título en un nombre de archivo seguro para Windows, macOS y
/// Linux: minúsculas ASCII, palabras separadas por `-`, sin acentos, sin
/// emojis y sin ninguno de los caracteres reservados `<>:"/\|?*`.
///
/// Un título vacío o puramente simbólico devuelve `"clip"`: es preferible un
/// nombre feo a un archivo llamado `01-.mp4` (o a un error de creación).
pub fn slugify(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    let mut separator_pending = false;

    for character in title.chars() {
        let folded = fold_to_ascii(character);
        if folded.is_ascii_alphanumeric() {
            if separator_pending && !slug.is_empty() {
                slug.push('-');
            }
            separator_pending = false;
            slug.push(folded.to_ascii_lowercase());
        } else {
            // Espacios, puntuación, emojis y acentos no mapeables son un
            // separador; varios seguidos producen uno solo.
            separator_pending = true;
        }
    }

    let truncated: String = slug.chars().take(MAX_SLUG_CHARS).collect();
    let truncated = truncated.trim_end_matches('-');
    if truncated.is_empty() {
        "clip".to_string()
    } else {
        truncated.to_string()
    }
}

/// Nombre del clip `index` (0-based) para un título: `01-como-empezar.mp4`.
///
/// El prefijo numérico ordena los clips en la carpeta y evita colisiones entre
/// dos títulos iguales o vacíos.
pub fn clip_filename(index: usize, title: &str) -> String {
    format!("{:02}-{}.mp4", index + 1, slugify(title))
}

/// Reduce los acentos latinos más comunes a su letra base. No es una
/// transliteración completa (eso necesitaría una dependencia); cubre el
/// castellano, que es el idioma de los títulos de este producto.
fn fold_to_ascii(character: char) -> char {
    match character {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_and_subdirs_follow_the_override() {
        // Un solo test: las variables de entorno son estado global del proceso
        // y dos tests en paralelo se pisan (carrera real que apareció acá).
        unsafe { std::env::set_var("FREEREELS_DATA_DIR", "/tmp/freereels-test") };
        assert_eq!(data_dir(), PathBuf::from("/tmp/freereels-test"));
        assert_eq!(tools_dir(), PathBuf::from("/tmp/freereels-test/tools"));
        assert_eq!(clips_dir(), PathBuf::from("/tmp/freereels-test/clips"));

        unsafe { std::env::remove_var("FREEREELS_DATA_DIR") };
        let root = data_dir();
        assert_eq!(tools_dir(), root.join("tools"));
        assert!(root.ends_with(APP_DIR));
    }

    #[test]
    fn exe_name_adds_extension_only_on_windows() {
        assert_eq!(Platform::Windows.exe_name("ffmpeg"), "ffmpeg.exe");
        assert_eq!(Platform::MacOs.exe_name("ffmpeg"), "ffmpeg");
        assert_eq!(Platform::Linux.exe_name("ffmpeg"), "ffmpeg");
        assert_eq!(exe_name("ffmpeg"), Platform::host().exe_name("ffmpeg"));
    }

    #[test]
    fn every_platform_gets_a_non_empty_data_root() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let root = platform.data_root();
            assert!(!root.as_os_str().is_empty(), "{platform:?}");
            assert!(root.join(APP_DIR).ends_with(APP_DIR));
        }
    }

    #[test]
    fn system_tool_dirs_cover_macos_homebrew_and_windows_winget() {
        let mac_dirs = Platform::MacOs.system_tool_dirs();
        assert_eq!(mac_dirs.len(), 2);
        assert!(mac_dirs.iter().all(|dir| dir.ends_with("bin")));
        let win_dirs = Platform::Windows.system_tool_dirs();
        assert_eq!(win_dirs.len(), 1);
        assert!(win_dirs[0].ends_with("Links"));
        assert!(Platform::Linux.system_tool_dirs().is_empty());
    }

    #[test]
    fn slugify_folds_spanish_accents() {
        assert_eq!(slugify("Cómo empezar en IA"), "como-empezar-en-ia");
        assert_eq!(slugify("Añadir ünidades"), "anadir-unidades");
        assert_eq!(
            slugify("Programación en Español"),
            "programacion-en-espanol"
        );
    }

    #[test]
    fn slugify_strips_emojis_and_punctuation() {
        assert_eq!(slugify("🎬 ¡Hola, mundo! 🔥"), "hola-mundo");
        assert_eq!(slugify("¿Qué es la IA? (2026)"), "que-es-la-ia-2026");
        assert_eq!(slugify("50% de descuento"), "50-de-descuento");
    }

    #[test]
    fn slugify_falls_back_to_clip_when_nothing_survives() {
        assert_eq!(slugify(""), "clip");
        assert_eq!(slugify("   "), "clip");
        assert_eq!(slugify("🔥🎬✨"), "clip");
        assert_eq!(slugify("///:::"), "clip");
    }

    #[test]
    fn slugify_removes_reserved_windows_characters() {
        // Ninguno de estos puede aparecer en un nombre de archivo en Windows.
        let slug = slugify(r#"a<b>c:d"e/f\g|h?i*j"#);
        assert_eq!(slug, "a-b-c-d-e-f-g-h-i-j");
        for forbidden in ['<', '>', ':', '"', '/', '\\', '|', '?', '*'] {
            assert!(!slug.contains(forbidden), "{slug}");
        }
    }

    #[test]
    fn slugify_collapses_separators_and_trims_edges() {
        assert_eq!(slugify("  hola    mundo  "), "hola-mundo");
        assert_eq!(slugify("---hola---"), "hola");
    }

    #[test]
    fn slugify_truncates_without_a_trailing_dash() {
        let slug = slugify(&"palabra ".repeat(20));
        assert!(slug.chars().count() <= MAX_SLUG_CHARS, "{slug}");
        assert!(!slug.ends_with('-'), "{slug}");
        assert!(slug.starts_with("palabra-palabra"));
    }

    #[test]
    fn run_dir_name_is_stable_and_sortable() {
        assert_eq!(run_dir_name(1_760_000_000), "run-1760000000");
        // Sin separadores de ruta: siempre se combina con `join`.
        assert!(!run_dir_name(1).contains(['/', '\\']));
    }

    #[test]
    fn clip_filename_prefixes_with_a_stable_index() {
        assert_eq!(
            clip_filename(0, "Cómo empezar en IA"),
            "01-como-empezar-en-ia.mp4"
        );
        assert_eq!(clip_filename(9, "Otra cosa"), "10-otra-cosa.mp4");
        // Dos títulos vacíos no colisionan: el índice los distingue.
        assert_ne!(clip_filename(0, ""), clip_filename(1, ""));
    }

    #[test]
    fn ensure_dir_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("freereels-ensure-{}", std::process::id()));
        assert!(ensure_dir(&dir).is_ok());
        assert!(ensure_dir(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
