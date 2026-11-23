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
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Donde viven los binarios externos descargados (ffmpeg, yt-dlp).
pub fn tools_dir() -> PathBuf {
    data_dir().join("tools")
}

pub fn clips_dir() -> PathBuf {
    data_dir().join("clips")
}

pub fn cache_dir() -> PathBuf {
    data_dir().join("cache")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_honours_override() {
        // Safety: variable de entorno de proceso, en un test que no corre en
        // paralelo con otros que lean la misma var (ver `subdirs_hang_off_data_dir`).
        unsafe { std::env::set_var("FREEREELS_DATA_DIR", "/tmp/freereels-test") };
        assert_eq!(data_dir(), PathBuf::from("/tmp/freereels-test"));
        assert_eq!(tools_dir(), PathBuf::from("/tmp/freereels-test/tools"));
        assert_eq!(clips_dir(), PathBuf::from("/tmp/freereels-test/clips"));
        unsafe { std::env::remove_var("FREEREELS_DATA_DIR") };
    }

    #[test]
    fn subdirs_hang_off_data_dir() {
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
    fn ensure_dir_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("freereels-ensure-{}", std::process::id()));
        assert!(ensure_dir(&dir).is_ok());
        assert!(ensure_dir(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
