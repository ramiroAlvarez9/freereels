//! Configuration: LLM provider choice + API keys stored in the OS keychain.
//!
//! Keys are kept in the platform secure store (macOS Keychain, Windows
//! Credential Manager, Linux Secret Service) via the `keyring` crate, never in
//! plaintext on disk.

use crate::subtitle::{CaptionPreset, TITLE_FONT_SIZE_DEFAULT, TitlePosition};
use keyring::Entry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SERVICE: &str = "freereels";
const USER_ASSEMBLYAI: &str = "assemblyai";
const USER_LLM: &str = "llm";
/// Sesión OAuth de "Sign in with ChatGPT" (JSON: tokens + identidad).
const USER_CHATGPT_SESSION: &str = "chatgpt";
/// Identificador estable de este host para el flujo OSS de OpenAI.
const USER_CHATGPT_HOST: &str = "chatgpt-host";

/// Which LLM provider the user chose for segment selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LlmProvider {
    #[default]
    OpenAi,
    Anthropic,
    Google,
    Ollama,
}

impl LlmProvider {
    pub fn label(&self) -> &'static str {
        match self {
            LlmProvider::OpenAi => "OpenAI",
            LlmProvider::Anthropic => "Anthropic",
            LlmProvider::Google => "Google (Gemini)",
            LlmProvider::Ollama => "Ollama (local)",
        }
    }
}

/// Rango de duración objetivo para los reels propuestos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ReelDuration {
    /// 7 s a 45 s.
    Short,
    /// 30 s a 45 s (valor por defecto).
    #[default]
    Medium,
    /// 30 s a 1 minuto 30 s.
    Long,
}

impl ReelDuration {
    pub const ALL: [ReelDuration; 3] = [
        ReelDuration::Short,
        ReelDuration::Medium,
        ReelDuration::Long,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ReelDuration::Short => "7s a 45s",
            ReelDuration::Medium => "30s a 45s",
            ReelDuration::Long => "30s a 1 minuto 30s",
        }
    }

    /// `(min_ms, max_ms)` para armar candidatos y acotar la selección.
    pub fn bounds_ms(self) -> (u64, u64) {
        match self {
            ReelDuration::Short => (7_000, 45_000),
            ReelDuration::Medium => (30_000, 45_000),
            ReelDuration::Long => (30_000, 90_000),
        }
    }

    /// Rango en inglés para los prompts de LLM.
    pub fn prompt_range(self) -> &'static str {
        match self {
            ReelDuration::Short => "7-45 seconds",
            ReelDuration::Medium => "30-45 seconds",
            ReelDuration::Long => "30-90 seconds",
        }
    }
}

fn default_title_font_size() -> u32 {
    TITLE_FONT_SIZE_DEFAULT
}

/// User preferences. API keys are NOT stored here — only in the keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub llm_provider: LlmProvider,
    #[serde(default)]
    pub ollama_base_url: Option<String>,
    #[serde(default)]
    pub reel_duration: ReelDuration,
    #[serde(default)]
    pub caption_preset: CaptionPreset,
    #[serde(default = "default_title_font_size")]
    pub title_font_size: u32,
    #[serde(default)]
    pub title_position: TitlePosition,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            llm_provider: LlmProvider::default(),
            ollama_base_url: None,
            reel_duration: ReelDuration::default(),
            caption_preset: CaptionPreset::default(),
            title_font_size: TITLE_FONT_SIZE_DEFAULT,
            title_position: TitlePosition::default(),
        }
    }
}

pub fn load_settings_from(path: &Path) -> Settings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_settings_to(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

pub fn load_settings() -> Settings {
    load_settings_from(&crate::paths::settings_file())
}

pub fn save_settings(settings: &Settings) -> std::io::Result<()> {
    save_settings_to(&crate::paths::settings_file(), settings)
}

/// One API key, addressed by a stable id. `Display` returns the id — nunca el
/// valor — así se puede loguear o mostrar en errores sin filtrar el secreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretId {
    AssemblyAi,
    Llm,
    ChatGptSession,
    ChatGptHost,
}

impl SecretId {
    pub fn as_str(self) -> &'static str {
        match self {
            SecretId::AssemblyAi => USER_ASSEMBLYAI,
            SecretId::Llm => USER_LLM,
            SecretId::ChatGptSession => USER_CHATGPT_SESSION,
            SecretId::ChatGptHost => USER_CHATGPT_HOST,
        }
    }
}

impl std::fmt::Display for SecretId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Almacén de secretos. La app usa el keychain del SO; los tests usan una
/// implementación en memoria, así el pipeline se prueba sin tocar credenciales
/// reales del usuario.
pub trait SecretStore {
    fn get(&self, id: SecretId) -> Result<Option<String>, keyring::Error>;
    fn set(&self, id: SecretId, value: &str) -> Result<(), keyring::Error>;
    fn delete(&self, id: SecretId) -> Result<(), keyring::Error>;
}

fn entry(user: &str) -> Result<Entry, keyring::Error> {
    Entry::new(SERVICE, user)
}

/// Read a secret from the keychain, returning `None` when it isn't set.
fn get_secret(user: &str) -> Result<Option<String>, keyring::Error> {
    match entry(user)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(err),
    }
}

fn set_secret(user: &str, value: &str) -> Result<(), keyring::Error> {
    entry(user)?.set_password(value)
}

/// Keychain del sistema (Keychain de macOS / Credential Manager / Secret
/// Service). Requiere las features de plataforma de `keyring`: sin ellas el
/// crate compila el store `mock`, que no persiste nada.
#[derive(Debug, Clone, Copy, Default)]
pub struct Keychain;

/// Prefijo del valor "índice" cuando un secreto se guarda partido en trozos.
const CHUNK_HEADER: &str = "freereels-chunks:";
/// Caracteres por trozo. El Credential Manager de Windows limita el blob a
/// 2560 bytes y `keyring` lo guarda en UTF-16 (2 bytes por unidad): la sesión
/// de ChatGPT (id/access/refresh token) lo supera y `set_password` falla con
/// `TooLong`. 1000 caracteres ASCII = 2000 bytes, con margen.
const CHUNK_CHARS: usize = 1000;

/// Parte un valor en trozos de a lo sumo `CHUNK_CHARS` caracteres (`None` si
/// entra en una sola entrada).
fn split_chunks(value: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= CHUNK_CHARS && !value.starts_with(CHUNK_HEADER) {
        return None;
    }
    Some(
        chars
            .chunks(CHUNK_CHARS)
            .map(|c| c.iter().collect())
            .collect(),
    )
}

fn parse_chunk_header(value: &str) -> Option<usize> {
    value.strip_prefix(CHUNK_HEADER)?.parse().ok()
}

fn chunk_user(user: &str, index: usize) -> String {
    format!("{user}#{index}")
}

fn delete_entry(user: &str) -> Result<(), keyring::Error> {
    match entry(user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(err),
    }
}

fn delete_chunks(user: &str) -> Result<(), keyring::Error> {
    if let Some(count) = get_secret(user)?.as_deref().and_then(parse_chunk_header) {
        for index in 0..count {
            delete_entry(&chunk_user(user, index))?;
        }
    }
    Ok(())
}

impl SecretStore for Keychain {
    fn get(&self, id: SecretId) -> Result<Option<String>, keyring::Error> {
        let user = id.as_str();
        let Some(value) = get_secret(user)? else {
            return Ok(None);
        };
        let Some(count) = parse_chunk_header(&value) else {
            return Ok(Some(value));
        };
        let mut joined = String::new();
        for index in 0..count {
            match get_secret(&chunk_user(user, index))? {
                Some(part) => joined.push_str(&part),
                // Trozo faltante: el secreto está corrupto, se trata como ausente.
                None => return Ok(None),
            }
        }
        Ok(Some(joined))
    }

    fn set(&self, id: SecretId, value: &str) -> Result<(), keyring::Error> {
        let user = id.as_str();
        delete_chunks(user)?;
        match split_chunks(value) {
            None => set_secret(user, value),
            Some(parts) => {
                for (index, part) in parts.iter().enumerate() {
                    set_secret(&chunk_user(user, index), part)?;
                }
                set_secret(user, &format!("{CHUNK_HEADER}{}", parts.len()))
            }
        }
    }

    fn delete(&self, id: SecretId) -> Result<(), keyring::Error> {
        delete_chunks(id.as_str())?;
        delete_entry(id.as_str())
    }
}

/// Nombre del archivo que usa [`FileStore`] dentro del directorio de datos.
const DEV_SECRETS_FILE: &str = "dev-secrets.json";

/// Almacén local para desarrollo: lo usan las builds de debug por defecto.
///
/// macOS identifica cada binario recompilado como una app distinta y vuelve a
/// pedir la contraseña del llavero cada vez que se lee un secreto. Mientras se
/// itera, esto cambia el keychain por un archivo con permisos `0600`.
///
/// ⚠️ **No es para producción**: las keys quedan en texto plano. El release
/// usa siempre el keychain.
#[derive(Debug, Clone)]
pub struct FileStore {
    path: PathBuf,
}

impl FileStore {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_all(&self) -> Result<HashMap<String, String>, keyring::Error> {
        match std::fs::read_to_string(&self.path) {
            Ok(raw) => serde_json::from_str(&raw).map_err(platform_failure),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(err) => Err(platform_failure(err)),
        }
    }

    fn write_all(&self, map: &HashMap<String, String>) -> Result<(), keyring::Error> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(platform_failure)?;
        }
        let json = serde_json::to_string_pretty(map).map_err(platform_failure)?;
        // Se escribe un temporal con los permisos ya puestos y se renombra:
        // el archivo final nunca llega a existir con permisos amplios.
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, json).map_err(platform_failure)?;
        restrict_to_owner(&tmp)?;
        std::fs::rename(&tmp, &self.path).map_err(platform_failure)?;
        Ok(())
    }
}

impl SecretStore for FileStore {
    fn get(&self, id: SecretId) -> Result<Option<String>, keyring::Error> {
        Ok(self.read_all()?.get(id.as_str()).cloned())
    }

    fn set(&self, id: SecretId, value: &str) -> Result<(), keyring::Error> {
        let mut map = self.read_all()?;
        map.insert(id.as_str().to_string(), value.to_string());
        self.write_all(&map)
    }

    fn delete(&self, id: SecretId) -> Result<(), keyring::Error> {
        let mut map = self.read_all()?;
        map.remove(id.as_str());
        self.write_all(&map)
    }
}

fn platform_failure(err: impl std::error::Error + Send + Sync + 'static) -> keyring::Error {
    keyring::Error::PlatformFailure(Box::new(err))
}

fn restrict_to_owner(path: &Path) -> Result<(), keyring::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(platform_failure)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Qué store usar, separado del entorno para poder testear la decisión.
#[derive(Debug, PartialEq, Eq)]
enum StoreChoice {
    Keychain,
    File,
}

fn store_choice(choice: Option<&str>, debug_build: bool) -> StoreChoice {
    match choice {
        Some("keychain") => StoreChoice::Keychain,
        Some("file") => StoreChoice::File,
        // En debug el binario no tiene una firma estable: macOS lo trata como
        // una app distinta en cada recompilación y pide la contraseña del
        // llavero una y otra vez. El archivo local evita ese diálogo.
        _ if debug_build => StoreChoice::File,
        _ => StoreChoice::Keychain,
    }
}

/// Elige dónde guardar los secretos.
///
/// - `FREEREELS_SECRETS=keychain` fuerza el keychain incluso en debug.
/// - `FREEREELS_SECRETS=file` fuerza el archivo local incluso en release.
/// - Sin variable: debug usa [`FileStore`] (sin diálogos de macOS) y release
///   usa siempre el keychain del SO.
pub fn secret_store() -> Box<dyn SecretStore> {
    let forced = std::env::var("FREEREELS_SECRETS").ok();
    match store_choice(forced.as_deref(), cfg!(debug_assertions)) {
        StoreChoice::File => Box::new(FileStore::at(
            crate::paths::data_dir().join(DEV_SECRETS_FILE),
        )),
        StoreChoice::Keychain => Box::new(Keychain),
    }
}

/// Store en memoria: solo para tests. No persiste nada entre procesos.
#[derive(Debug, Default)]
pub struct MemoryStore(std::sync::Mutex<HashMap<&'static str, String>>);

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, id: SecretId, value: &str) {
        // `unwrap` acá es aceptable: solo un panic previo con el lock tomado
        // puede envenenarlo, y en ese caso el test ya falló.
        self.0
            .lock()
            .expect("lock envenenado")
            .insert(id.as_str(), value.to_string());
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, id: SecretId) -> Result<Option<String>, keyring::Error> {
        Ok(self
            .0
            .lock()
            .expect("lock envenenado")
            .get(id.as_str())
            .cloned())
    }

    fn set(&self, id: SecretId, value: &str) -> Result<(), keyring::Error> {
        self.insert(id, value);
        Ok(())
    }

    fn delete(&self, id: SecretId) -> Result<(), keyring::Error> {
        self.0.lock().expect("lock envenenado").remove(id.as_str());
        Ok(())
    }
}

/// AssemblyAI API key (transcription).
pub fn get_assemblyai_key() -> Result<Option<String>, keyring::Error> {
    secret_store().get(SecretId::AssemblyAi)
}

pub fn set_assemblyai_key(value: &str) -> Result<(), keyring::Error> {
    secret_store().set(SecretId::AssemblyAi, value)
}

/// LLM API key (segment selection). Not needed for Ollama (local).
pub fn get_llm_key() -> Result<Option<String>, keyring::Error> {
    secret_store().get(SecretId::Llm)
}

pub fn set_llm_key(value: &str) -> Result<(), keyring::Error> {
    secret_store().set(SecretId::Llm, value)
}

/// Sesión de ChatGPT (JSON serializado): tokens e identidad.
pub fn get_chatgpt_session() -> Result<Option<String>, keyring::Error> {
    secret_store().get(SecretId::ChatGptSession)
}

pub fn set_chatgpt_session(value: &str) -> Result<(), keyring::Error> {
    secret_store().set(SecretId::ChatGptSession, value)
}

pub fn delete_chatgpt_session() -> Result<(), keyring::Error> {
    secret_store().delete(SecretId::ChatGptSession)
}

/// ID estable de este host (`urn:uuid:...`), requerido por el flujo OSS.
pub fn get_chatgpt_host() -> Result<Option<String>, keyring::Error> {
    secret_store().get(SecretId::ChatGptHost)
}

pub fn set_chatgpt_host(value: &str) -> Result<(), keyring::Error> {
    secret_store().set(SecretId::ChatGptHost, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_secrets_are_split_under_the_windows_blob_limit() {
        assert_eq!(split_chunks("short"), None);
        let long = "x".repeat(CHUNK_CHARS * 2 + 5);
        let parts = split_chunks(&long).unwrap();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.encode_utf16().count() * 2 <= 2560));
        assert_eq!(parts.concat(), long);
        assert_eq!(parse_chunk_header("freereels-chunks:3"), Some(3));
        assert_eq!(parse_chunk_header("sk-abc"), None);
    }

    #[test]
    fn memory_store_roundtrips_and_deletes() {
        let store = MemoryStore::new();
        assert!(store.get(SecretId::AssemblyAi).unwrap().is_none());

        store.set(SecretId::AssemblyAi, "sk-test").unwrap();
        assert_eq!(
            store.get(SecretId::AssemblyAi).unwrap().as_deref(),
            Some("sk-test")
        );

        // Las keys son independientes entre sí.
        assert!(store.get(SecretId::Llm).unwrap().is_none());

        store.delete(SecretId::AssemblyAi).unwrap();
        assert!(store.get(SecretId::AssemblyAi).unwrap().is_none());
        // Borrar dos veces no es un error.
        store.delete(SecretId::AssemblyAi).unwrap();
    }

    #[test]
    fn secret_id_never_prints_the_value() {
        // El id es la *dirección* del secreto, no el secreto: se puede loguear.
        assert_eq!(SecretId::AssemblyAi.to_string(), "assemblyai");
        assert_eq!(SecretId::Llm.to_string(), "llm");
        assert_eq!(SecretId::ChatGptSession.to_string(), "chatgpt");
        assert_eq!(SecretId::ChatGptHost.to_string(), "chatgpt-host");
    }

    #[test]
    fn store_choice_defaults_to_file_in_debug_and_keychain_in_release() {
        // Debug: sin firma estable, el llavero pediría la contraseña siempre.
        assert_eq!(store_choice(None, true), StoreChoice::File);
        // Release: el almacén seguro del SO, siempre.
        assert_eq!(store_choice(None, false), StoreChoice::Keychain);
        // Las variables de entorno mandan en ambos sentidos.
        assert_eq!(store_choice(Some("keychain"), true), StoreChoice::Keychain);
        assert_eq!(store_choice(Some("file"), false), StoreChoice::File);
        // Un valor desconocido no rompe: se usa el default de la build.
        assert_eq!(store_choice(Some("otro"), true), StoreChoice::File);
        assert_eq!(store_choice(Some("otro"), false), StoreChoice::Keychain);
    }

    #[test]
    fn file_store_roundtrips_and_survives_a_new_instance() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::at(dir.path().join("dev-secrets.json"));

        assert!(store.get(SecretId::AssemblyAi).unwrap().is_none());
        store.set(SecretId::AssemblyAi, "sk-test").unwrap();

        // Otra instancia = otro proceso leyendo el mismo archivo.
        let reopened = FileStore::at(store.path());
        assert_eq!(
            reopened.get(SecretId::AssemblyAi).unwrap().as_deref(),
            Some("sk-test")
        );
        // Los secretos son independientes.
        assert!(reopened.get(SecretId::Llm).unwrap().is_none());

        reopened.delete(SecretId::AssemblyAi).unwrap();
        assert!(reopened.get(SecretId::AssemblyAi).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn file_store_keeps_the_file_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::at(dir.path().join("dev-secrets.json"));
        store.set(SecretId::AssemblyAi, "sk-test").unwrap();

        let mode = std::fs::metadata(store.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "el archivo quedó con permisos {mode:o}");
    }

    #[test]
    fn settings_persist_reel_duration_and_default_to_30_45s() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");

        assert_eq!(
            load_settings_from(&path).reel_duration,
            ReelDuration::Medium
        );
        assert_eq!(ReelDuration::Medium.bounds_ms(), (30_000, 45_000));
        assert_eq!(ReelDuration::Short.bounds_ms(), (7_000, 45_000));
        assert_eq!(ReelDuration::Long.bounds_ms(), (30_000, 90_000));

        let custom = Settings {
            reel_duration: ReelDuration::Long,
            ..Settings::default()
        };
        save_settings_to(&path, &custom).unwrap();
        assert_eq!(load_settings_from(&path), custom);
    }
}
