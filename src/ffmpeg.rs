//! Localización y verificación del binario de ffmpeg.
//!
//! FreeReels depende de dos cosas del binario: poder **codificar** (libx264) y
//! poder **quemar subtítulos** (filtro `ass`, que requiere libass). Las builds
//! varían: si la que se descargó no trae libass, la feature central del producto
//! no existe y el usuario no puede saberlo hasta que todo falla.
//!
//! Por eso hay un *doctor* (`probe`) que se corre una vez y cachea el resultado.

use crate::paths;
use std::path::{Path, PathBuf};
use std::process::Command;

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
/// 3. Uno que esté en el PATH.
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

fn run(program: &Path, args: &[&str]) -> anyhow::Result<String> {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Sin esto, cada corrida abre una consola negra en Windows.
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .output()
        .map_err(|e| anyhow::anyhow!("no se pudo ejecutar {}: {e}", program.display()))?;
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
}
