//! Orquestación del pipeline: transcribir → proponer candidatos → renderizar.
//!
//! Está partido en dos fases a propósito:
//!
//! - [`Pipeline::prepare`] transcribe y propone **candidatos** (segmentos).
//! - [`Pipeline::render`] renderiza solo los que el usuario eligió.
//!
//! Así, en un video de 2 h, el usuario ve la lista completa de candidatos y
//! decide qué clips gastar antes de renderizar nada. El módulo orquesta, no
//! implementa: transcribir, seleccionar y renderizar viven en sus módulos.

use crate::chatgpt;
use crate::config::LlmProvider;
use crate::ffmpeg;
use crate::model::{Clip, Segment, Word};
use crate::paths;
use crate::render::{self, RenderRequest};
use crate::select;
use crate::subtitle::CaptionStyle;
use crate::transcribe::Transcriber;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Nombre del archivo de metadatos que se escribe junto a los clips.
pub const JOB_FILE: &str = "job.json";

/// Versión del formato de `job.json`.
pub const METADATA_SCHEMA: u32 = 3;

/// Etapas que la UI puede mostrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Transcribing,
    Selecting,
    Rendering { done: usize, total: usize },
    Finished { clips: usize },
}

impl Progress {
    pub fn label(&self) -> String {
        match self {
            Progress::Transcribing => "Transcribiendo…".to_string(),
            Progress::Selecting => "Buscando clips candidatos…".to_string(),
            Progress::Rendering { done, total } => format!("Renderizando clip {done} de {total}…"),
            Progress::Finished { clips } => format!("Listo: {clips} clip(s) generados."),
        }
    }
}

/// Resultado de la fase de análisis: todo lo necesario para renderizar sin
/// volver a transcribir.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub source_duration_secs: f64,
    pub transcript: Vec<Word>,
    pub candidates: Vec<Segment>,
    /// Quién propuso los candidatos (queda en `job.json`).
    pub selector: String,
    /// Modelo de LLM usado, si aplica (hoy: el modelo sol de ChatGPT).
    pub model: Option<String>,
    /// Sesión de ChatGPT después de usarla (los tokens rotan al refrescar).
    /// La UI la conserva en memoria para no volver a leer el keychain.
    pub session: Option<chatgpt::Session>,
}

/// Metadatos de una corrida completa, serializados a `job.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunMetadata {
    pub schema_version: u32,
    pub source: String,
    pub created_at_unix: u64,
    pub selector: String,
    /// Modelo de LLM con el que se eligieron los candidatos, si aplica.
    #[serde(default)]
    pub model: Option<String>,
    pub source_duration_secs: f64,
    /// Candidatos que se le mostraron al usuario.
    pub candidates: Vec<Segment>,
    /// Clips efectivamente renderizados (los elegidos).
    pub clips: Vec<Clip>,
    /// Cache del transcript: permite re-renderizar sin volver a pagar AssemblyAI.
    pub transcript: Vec<Word>,
}

impl RunMetadata {
    pub fn to_json(&self) -> anyhow::Result<String> {
        serde_json::to_string_pretty(self).context("no se pudo serializar el JSON de la corrida")
    }

    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        serde_json::from_str(json).context("JSON de la corrida inválido")
    }

    pub fn job_path(out_dir: &Path) -> PathBuf {
        out_dir.join(JOB_FILE)
    }
}

/// Cómo se proponen los candidatos.
#[derive(Debug, Clone)]
pub enum Selection {
    /// Sin LLM ni red: ventanas repartidas por todo el video. Es el default.
    Heuristic,
    /// Un proveedor de LLM con API key (OpenAI/Anthropic/Google/Ollama).
    Llm {
        provider: LlmProvider,
        key: String,
        base_url: Option<String>,
    },
    /// Suscripción de ChatGPT vía "Sign in with ChatGPT".
    ChatGpt { session: chatgpt::Session },
}

impl Selection {
    pub fn label(&self) -> String {
        match self {
            Selection::Heuristic => "heuristic".to_string(),
            Selection::Llm { provider, .. } => provider.label().to_string(),
            Selection::ChatGpt { .. } => "ChatGPT (suscripción)".to_string(),
        }
    }

    /// Devuelve el modelo usado (si aplica) y los candidatos.
    ///
    /// Toma `&mut self` porque la sesión de ChatGPT se refresca en el lugar:
    /// el refresh token rota y la copia nueva tiene que quedar en `self`.
    async fn candidates(
        &mut self,
        words: &[Word],
        max_candidates: usize,
    ) -> anyhow::Result<(Option<String>, Vec<Segment>)> {
        match self {
            Selection::Heuristic => Ok((None, select::candidate_segments(words, max_candidates))),
            Selection::Llm {
                provider,
                key,
                base_url,
            } => {
                let segments =
                    select::select_with_llm(*provider, key, base_url.as_deref(), words).await?;
                Ok((None, segments.into_iter().take(max_candidates).collect()))
            }
            Selection::ChatGpt { session } => {
                let suggested = chatgpt::suggest_candidates(session, words, max_candidates).await?;
                Ok((Some(suggested.model), suggested.candidates))
            }
        }
    }
}

/// El pipeline configurado. No tiene estado interno: cada `prepare`/`render`
/// es independiente.
pub struct Pipeline {
    pub transcriber: Box<dyn Transcriber>,
    pub ffmpeg: PathBuf,
    pub selection: Selection,
    pub max_candidates: usize,
    pub style: CaptionStyle,
}

impl Pipeline {
    pub fn new(transcriber: Box<dyn Transcriber>, ffmpeg: impl Into<PathBuf>) -> Self {
        Self {
            transcriber,
            ffmpeg: ffmpeg.into(),
            selection: Selection::Heuristic,
            max_candidates: select::DEFAULT_MAX_CANDIDATES,
            style: CaptionStyle::default(),
        }
    }

    /// Fase 1: transcribir y proponer candidatos. No renderiza nada.
    pub async fn prepare(
        &mut self,
        source: &Path,
        mut on_progress: impl FnMut(Progress) + Send,
    ) -> anyhow::Result<Prepared> {
        if !source.is_file() {
            anyhow::bail!("el video no existe: {}", source.display());
        }

        let source_duration_secs = self.probe_duration(source).await?;

        on_progress(Progress::Transcribing);
        let words = self
            .transcriber
            .transcribe(source)
            .await
            .with_context(|| format!("no se pudo transcribir {}", source.display()))?;
        if words.is_empty() {
            anyhow::bail!(
                "la transcripción de {} no tiene palabras: ¿el video tiene audio hablado?",
                source.display()
            );
        }

        on_progress(Progress::Selecting);
        let source_duration_ms = (source_duration_secs * 1000.0).round() as u64;
        let (model, segments) = self
            .selection
            .candidates(&words, self.max_candidates)
            .await?;
        let candidates =
            select::sanitize_segments(segments, source_duration_ms, self.max_candidates);
        if candidates.is_empty() {
            anyhow::bail!(
                "no se encontraron segmentos utilizables en {} ({} palabras transcritas)",
                source.display(),
                words.len()
            );
        }

        Ok(Prepared {
            source_duration_secs,
            transcript: words,
            candidates,
            selector: self.selection.label(),
            model,
            session: match &self.selection {
                Selection::ChatGpt { session } => Some(session.clone()),
                _ => None,
            },
        })
    }

    /// Fase 2: renderizar los segmentos elegidos por el usuario.
    pub async fn render(
        &self,
        source: &Path,
        out_dir: &Path,
        prepared: &Prepared,
        chosen: &[Segment],
        on_progress: impl FnMut(Progress) + Send,
    ) -> anyhow::Result<RunMetadata> {
        render_selected(
            &self.ffmpeg,
            &self.style,
            source,
            out_dir,
            prepared,
            chosen,
            self.selection.label(),
            on_progress,
        )
        .await
    }

    /// Atajo de punta a punta: prepara y renderiza todos los candidatos.
    pub async fn run(
        &mut self,
        source: &Path,
        out_dir: &Path,
        mut on_progress: impl FnMut(Progress) + Send,
    ) -> anyhow::Result<RunMetadata> {
        let prepared = self.prepare(source, &mut on_progress).await?;
        let chosen = prepared.candidates.clone();
        self.render(source, out_dir, &prepared, &chosen, &mut on_progress)
            .await
    }

    async fn probe_duration(&self, source: &Path) -> anyhow::Result<f64> {
        let ffmpeg = self.ffmpeg.clone();
        let source = source.to_path_buf();
        let info = tokio::task::spawn_blocking(move || ffmpeg::probe_video(&ffmpeg, &source))
            .await
            .context("el análisis del video se cortó")??;
        Ok(info.duration_secs)
    }
}

/// Renderiza `chosen` sin necesitar un [`Pipeline`] completo (la UI ya tiene
/// el transcript de la fase de análisis).
#[allow(clippy::too_many_arguments)]
pub async fn render_selected(
    ffmpeg: &Path,
    style: &CaptionStyle,
    source: &Path,
    out_dir: &Path,
    prepared: &Prepared,
    chosen: &[Segment],
    selector: String,
    mut on_progress: impl FnMut(Progress) + Send,
) -> anyhow::Result<RunMetadata> {
    if chosen.is_empty() {
        anyhow::bail!("no elegiste ningún candidato para renderizar");
    }
    let source_duration_ms = (prepared.source_duration_secs * 1000.0).round() as u64;
    // Un solo lugar acota los tiempos al video real, venga de donde venga.
    let chosen = select::sanitize_segments(chosen.to_vec(), source_duration_ms, chosen.len());
    if chosen.is_empty() {
        anyhow::bail!("los segmentos elegidos no son válidos para este video");
    }

    paths::ensure_dir(out_dir)
        .with_context(|| format!("no se pudo crear {}", out_dir.display()))?;

    let total = chosen.len();
    let words = Arc::new(prepared.transcript.clone());
    let mut clips: Vec<Clip> = Vec::with_capacity(total);

    for (index, segment) in chosen.iter().enumerate() {
        let out = out_dir.join(paths::clip_filename(index, &segment.title));
        let receipt = render_one(ffmpeg, style, source, segment, Arc::clone(&words), &out).await?;
        clips.push(Clip {
            path: receipt.path.display().to_string(),
            start_ms: receipt.start_ms,
            end_ms: receipt.end_ms,
            title: segment.title.clone(),
            duration_secs: receipt.duration_secs,
        });
        on_progress(Progress::Rendering {
            done: index + 1,
            total,
        });
    }

    let metadata = RunMetadata {
        schema_version: METADATA_SCHEMA,
        source: source.display().to_string(),
        created_at_unix: now_unix(),
        selector,
        model: prepared.model.clone(),
        source_duration_secs: prepared.source_duration_secs,
        candidates: prepared.candidates.clone(),
        clips: clips.clone(),
        transcript: words.as_ref().clone(),
    };
    let json = metadata.to_json()?;
    let job_path = RunMetadata::job_path(out_dir);
    std::fs::write(&job_path, json)
        .with_context(|| format!("no se pudo escribir {}", job_path.display()))?;

    on_progress(Progress::Finished { clips: clips.len() });
    Ok(metadata)
}

async fn render_one(
    ffmpeg: &Path,
    style: &CaptionStyle,
    source: &Path,
    segment: &Segment,
    words: Arc<Vec<Word>>,
    out: &Path,
) -> anyhow::Result<render::RenderReceipt> {
    let ffmpeg = ffmpeg.to_path_buf();
    let style = *style;
    let source = source.to_path_buf();
    let segment = segment.clone();
    let out = out.to_path_buf();

    tokio::task::spawn_blocking(move || {
        let request = RenderRequest {
            source: &source,
            segment: &segment,
            words: &words,
            out: &out,
            style: &style,
        };
        render::render_clip(&ffmpeg, &request)
    })
    .await
    .context("el render del clip se cortó")?
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: u64, end: u64) -> Word {
        Word {
            text: text.to_string(),
            start_ms: start,
            end_ms: end,
        }
    }

    fn segment(start: u64, end: u64) -> Segment {
        Segment {
            start_ms: start,
            end_ms: end,
            title: format!("clip {start}"),
            reason: "test".into(),
        }
    }

    fn clip() -> Clip {
        Clip {
            path: "/tmp/clips/01-hola.mp4".into(),
            start_ms: 1_000,
            end_ms: 4_000,
            title: "Hola".into(),
            duration_secs: 3.0,
        }
    }

    #[test]
    fn metadata_survives_a_json_roundtrip() {
        let metadata = RunMetadata {
            schema_version: METADATA_SCHEMA,
            source: "/videos/podcast.mp4".into(),
            created_at_unix: 1_760_000_000,
            selector: "heuristic".into(),
            model: None,
            source_duration_secs: 600.5,
            candidates: vec![segment(0, 30_000), segment(40_000, 70_000)],
            clips: vec![clip()],
            transcript: vec![word("hola", 0, 500), word("mundo", 500, 1_000)],
        };
        let json = metadata.to_json().unwrap();
        assert_eq!(RunMetadata::from_json(&json).unwrap(), metadata);
    }

    #[test]
    fn invalid_metadata_json_fails_with_context() {
        let error = RunMetadata::from_json("{").unwrap_err();
        assert!(error.to_string().contains("JSON de la corrida inválido"));
    }

    #[test]
    fn job_path_is_inside_the_output_directory() {
        assert_eq!(
            RunMetadata::job_path(Path::new("/clips/run-1")),
            PathBuf::from("/clips/run-1/job.json")
        );
    }

    #[test]
    fn selection_labels_distinguish_heuristic_llm_and_chatgpt() {
        assert_eq!(Selection::Heuristic.label(), "heuristic");
        let llm = Selection::Llm {
            provider: LlmProvider::Anthropic,
            key: "k".into(),
            base_url: None,
        };
        assert_eq!(llm.label(), "Anthropic");
        let chatgpt = Selection::ChatGpt {
            session: chatgpt::Session {
                email: Some("ana@example.com".into()),
                subject: "sub".into(),
                client_id: "oaiapp_1".into(),
                ext_agent_host_id: "urn:uuid:x".into(),
                id_token: "i".into(),
                access_token: "a".into(),
                refresh_token: "r".into(),
                token_type: "Bearer".into(),
                expires_at_unix: u64::MAX,
                scopes: vec![],
            },
        };
        assert!(chatgpt.label().contains("ChatGPT"));
    }

    #[test]
    fn progress_labels_read_like_ui_text() {
        assert!(Progress::Transcribing.label().contains("Transcribiendo"));
        assert!(Progress::Selecting.label().contains("candidatos"));
        assert_eq!(
            Progress::Rendering { done: 2, total: 5 }.label(),
            "Renderizando clip 2 de 5…"
        );
        assert_eq!(
            Progress::Finished { clips: 3 }.label(),
            "Listo: 3 clip(s) generados."
        );
    }

    #[tokio::test]
    async fn heuristic_candidates_span_the_video_and_respect_the_cap() {
        let words: Vec<Word> = (0..100)
            .map(|i| word("frase.", i * 20_000, i * 20_000 + 16_000))
            .collect();
        let mut selection = Selection::Heuristic;
        let (model, candidates) = selection.candidates(&words, 5).await.unwrap();
        assert!(model.is_none());
        assert_eq!(candidates.len(), 5);
        assert!(candidates.last().unwrap().start_ms > 500_000);
    }

    #[tokio::test]
    async fn missing_source_fails_before_any_external_call() {
        let mut pipeline = Pipeline::new(Box::new(crate::transcribe::Fixture::default()), "ffmpeg");
        let error = pipeline
            .prepare(Path::new("/no/existe/video.mp4"), |_| {})
            .await
            .unwrap_err();
        assert!(error.to_string().contains("no existe"));
    }
}
