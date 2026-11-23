//! Configuration: LLM provider choice + API keys stored in the OS keychain.
//!
//! Keys are kept in the platform secure store (macOS Keychain, Windows
//! Credential Manager, Linux Secret Service) via the `keyring` crate, never in
//! plaintext on disk.

use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE: &str = "freereels";
const USER_ASSEMBLYAI: &str = "assemblyai";
const USER_LLM: &str = "llm";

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

/// User preferences. API keys are NOT stored here — only in the keychain.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Settings {
    pub llm_provider: LlmProvider,
    pub ollama_base_url: Option<String>,
}

/// One API key, addressed by a stable id. `Display` returns the id — nunca el
/// valor — así se puede loguear o mostrar en errores sin filtrar el secreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretId {
    AssemblyAi,
    Llm,
}

impl SecretId {
    pub fn as_str(self) -> &'static str {
        match self {
            SecretId::AssemblyAi => USER_ASSEMBLYAI,
            SecretId::Llm => USER_LLM,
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

impl SecretStore for Keychain {
    fn get(&self, id: SecretId) -> Result<Option<String>, keyring::Error> {
        get_secret(id.as_str())
    }

    fn set(&self, id: SecretId, value: &str) -> Result<(), keyring::Error> {
        set_secret(id.as_str(), value)
    }

    fn delete(&self, id: SecretId) -> Result<(), keyring::Error> {
        match entry(id.as_str())?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// Store en memoria: solo para tests. No persiste nada entre procesos.
#[derive(Debug, Default)]
pub struct MemoryStore(std::sync::Mutex<std::collections::HashMap<&'static str, String>>);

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
    Keychain.get(SecretId::AssemblyAi)
}

pub fn set_assemblyai_key(value: &str) -> Result<(), keyring::Error> {
    Keychain.set(SecretId::AssemblyAi, value)
}

/// LLM API key (segment selection). Not needed for Ollama (local).
pub fn get_llm_key() -> Result<Option<String>, keyring::Error> {
    Keychain.get(SecretId::Llm)
}

pub fn set_llm_key(value: &str) -> Result<(), keyring::Error> {
    Keychain.set(SecretId::Llm, value)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
