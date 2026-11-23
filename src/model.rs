//! Shared data types for FreeReels.

use serde::{Deserialize, Serialize};

/// Where the source video comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Youtube,
    File,
}

/// One transcript word with timing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    /// AssemblyAI returns these as `start`/`end` (milliseconds).
    #[serde(rename = "start")]
    pub start_ms: u64,
    #[serde(rename = "end")]
    pub end_ms: u64,
}

/// A candidate segment selected from the transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub title: String,
    pub reason: String,
}

/// A generated clip on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub path: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub title: String,
    /// Duración real del archivo, medida con ffmpeg (no la pedida).
    pub duration_secs: f64,
}

/// Lifecycle of a processing job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Queued,
    Downloading,
    Transcribing,
    Selecting,
    Rendering,
    Completed,
    Failed(String),
}

/// One processing job: a source video → a set of clips.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub source: String,
    pub kind: SourceKind,
    pub status: JobStatus,
    pub clips: Vec<Clip>,
}
