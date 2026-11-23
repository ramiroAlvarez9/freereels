//! Transcription via AssemblyAI (word-level timestamps).
//!
//! Flow: upload local file → submit transcript job → poll → `Vec<Word>`.
//! Requires a real AssemblyAI key to run (integration-tested separately).

use crate::model::Word;
use anyhow::Context;
use reqwest::multipart;
use std::path::Path;
use std::time::Duration;

const BASE: &str = "https://api.assemblyai.com/v2";

#[derive(Debug, serde::Deserialize)]
struct UploadResponse {
    upload_url: String,
}

#[derive(Debug, serde::Deserialize)]
struct TranscriptResponse {
    id: String,
    status: String,
    words: Option<Vec<Word>>,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .build()
        .expect("failed to build http client")
}

/// Upload a local media file and return its hosted URL.
async fn upload(client: &reqwest::Client, key: &str, path: &Path) -> anyhow::Result<String> {
    let bytes = tokio::fs::read(path)
        .await
        .with_context(|| format!("no se pudo leer {}", path.display()))?;

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "input.mp4".to_string());

    let part = multipart::Part::bytes(bytes).file_name(file_name);
    let form = multipart::Form::new().part("file", part);

    let resp: UploadResponse = client
        .post(format!("{BASE}/upload"))
        .header("authorization", key)
        .multipart(form)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(resp.upload_url)
}

/// Submit a transcript job for a hosted audio URL.
async fn submit(client: &reqwest::Client, key: &str, audio_url: &str) -> anyhow::Result<String> {
    let resp: TranscriptResponse = client
        .post(format!("{BASE}/transcript"))
        .header("authorization", key)
        .json(&serde_json::json!({ "audio_url": audio_url }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(resp.id)
}

/// Poll until the job finishes and return word-level timestamps.
async fn poll(client: &reqwest::Client, key: &str, id: &str) -> anyhow::Result<Vec<Word>> {
    loop {
        let resp: TranscriptResponse = client
            .get(format!("{BASE}/transcript/{id}"))
            .header("authorization", key)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        match resp.status.as_str() {
            "completed" => return Ok(resp.words.unwrap_or_default()),
            "error" => anyhow::bail!("AssemblyAI devolvió un error en la transcripción"),
            _ => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    }
}

/// Full transcription: local file → word-level timestamps.
pub async fn transcribe_file(key: &str, path: &Path) -> anyhow::Result<Vec<Word>> {
    let client = client();
    let audio_url = upload(&client, key, path).await?;
    let id = submit(&client, key, &audio_url).await?;
    poll(&client, key, &id).await
}
