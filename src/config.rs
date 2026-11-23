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

/// AssemblyAI API key (transcription).
pub fn get_assemblyai_key() -> Result<Option<String>, keyring::Error> {
    get_secret(USER_ASSEMBLYAI)
}

pub fn set_assemblyai_key(value: &str) -> Result<(), keyring::Error> {
    set_secret(USER_ASSEMBLYAI, value)
}

/// LLM API key (segment selection). Not needed for Ollama (local).
pub fn get_llm_key() -> Result<Option<String>, keyring::Error> {
    get_secret(USER_LLM)
}

pub fn set_llm_key(value: &str) -> Result<(), keyring::Error> {
    set_secret(USER_LLM, value)
}
