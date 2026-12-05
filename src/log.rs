//! Logger liviano sin dependencias externas: ring buffer en memoria + archivo
//! `freereels.log` en `paths::data_dir()`.
//!
//! Existe porque en Windows release (`#![windows_subsystem = "windows"]`) el
//! proceso no tiene `stderr` adjunto, y porque el usuario necesita ver en la
//! misma UI qué está haciendo cada etapa (ffmpeg, subida HTTP, polling de
//! AssemblyAI, selección de candidatos y posibles panics en hilos de fondo).
//!
//! Regla: **nunca** pasar claves de API ni tokens OAuth a este módulo.

use crate::paths;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Cantidad máxima de entradas conservadas en memoria para la consola de la UI.
pub const MAX_ENTRIES: usize = 500;

/// Si `freereels.log` supera este tamaño al iniciar, se recorta conservando la cola.
const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn tag(self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub seq: u64,
    /// Hora UTC `HH:MM:SS.mmm` legible en ambas plataformas.
    pub timestamp: String,
    /// Milisegundos desde el arranque del proceso.
    pub elapsed_ms: u64,
    pub level: LogLevel,
    pub message: String,
}

impl LogEntry {
    pub fn format_line(&self) -> String {
        format!(
            "[{} +{:>6.1}s] {:<5} {}",
            self.timestamp,
            self.elapsed_ms as f64 / 1000.0,
            self.level.tag(),
            self.message
        )
    }
}

struct LogStore {
    boot: Instant,
    seq: u64,
    entries: VecDeque<LogEntry>,
}

impl LogStore {
    fn new() -> Self {
        Self {
            boot: Instant::now(),
            seq: 0,
            entries: VecDeque::with_capacity(128),
        }
    }

    fn push(&mut self, level: LogLevel, message: String) -> LogEntry {
        self.seq += 1;
        let entry = LogEntry {
            seq: self.seq,
            timestamp: utc_hms_millis(SystemTime::now()),
            elapsed_ms: self.boot.elapsed().as_millis() as u64,
            level,
            message,
        };
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(entry.clone());
        entry
    }
}

static STORE: OnceLock<Mutex<LogStore>> = OnceLock::new();
static PANIC_HOOK: Once = Once::new();
static FILE_INIT: Once = Once::new();

fn store() -> &'static Mutex<LogStore> {
    STORE.get_or_init(|| Mutex::new(LogStore::new()))
}

/// Instala un hook de panic (idempotente) que deja constancia en `freereels.log`
/// y en la consola de debug si cualquier tarea de fondo panickea.
pub fn init() {
    FILE_INIT.call_once(|| {
        let log_path = paths::log_file();
        rotate_if_oversized(&log_path, MAX_LOG_FILE_BYTES);
    });

    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "<ubicación desconocida>".to_string());
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "panic sin mensaje".to_string()
            };
            let thread = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            error(format!("PANIC en hilo '{thread}' ({location}): {payload}"));
            previous(info);
        }));
    });
}

pub fn record(level: LogLevel, message: impl Into<String>) {
    let clean = sanitize_single_line(&message.into());
    let entry = {
        let mut guard = match store().lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.push(level, clean)
    };
    let line = entry.format_line();
    #[cfg(debug_assertions)]
    eprintln!("{line}");
    let _ = append_line_to_file(&paths::log_file(), &line);
}

pub fn info(message: impl Into<String>) {
    record(LogLevel::Info, message);
}

pub fn warn(message: impl Into<String>) {
    record(LogLevel::Warn, message);
}

pub fn error(message: impl Into<String>) {
    record(LogLevel::Error, message);
}

/// Instantánea actual de las entradas en memoria (de más vieja a más nueva).
pub fn entries() -> Vec<LogEntry> {
    match store().lock() {
        Ok(guard) => guard.entries.iter().cloned().collect(),
        Err(poisoned) => poisoned.into_inner().entries.iter().cloned().collect(),
    }
}

/// Número de secuencia actual (permite saber rápido si hubo nuevas líneas).
pub fn current_seq() -> u64 {
    match store().lock() {
        Ok(guard) => guard.seq,
        Err(poisoned) => poisoned.into_inner().seq,
    }
}

/// ¿Hubo algún error registrado en la sesión?
pub fn has_errors() -> bool {
    match store().lock() {
        Ok(guard) => guard.entries.iter().any(|e| e.level == LogLevel::Error),
        Err(poisoned) => poisoned
            .into_inner()
            .entries
            .iter()
            .any(|e| e.level == LogLevel::Error),
    }
}

/// Limpia las entradas visibles en la consola de la UI (no borra el archivo en disco).
pub fn clear_memory() {
    let mut guard = match store().lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.entries.clear();
    guard.seq += 1;
}

/// Texto completo listo para copiar al portapapeles y compartir en un reporte.
pub fn export_text() -> String {
    let snapshot = entries();
    let mut out = format!(
        "FreeReels v{} ({}/{})\nLog: {}\n---\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        paths::log_file().display()
    );
    if snapshot.is_empty() {
        out.push_str("(sin eventos registrados)\n");
    } else {
        for entry in &snapshot {
            out.push_str(&entry.format_line());
            out.push('\n');
        }
    }
    out
}

fn sanitize_single_line(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn append_line_to_file(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

fn rotate_if_oversized(path: &Path, max_bytes: u64) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.len() <= max_bytes {
        return;
    }
    if let Ok(bytes) = fs::read(path) {
        let keep = (max_bytes / 2) as usize;
        let start = bytes.len().saturating_sub(keep);
        // Avanzar hasta el próximo salto de línea para no dejar media línea rota.
        let aligned = bytes[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(start, |offset| start + offset + 1);
        let _ = fs::write(path, &bytes[aligned..]);
    }
}

fn utc_hms_millis(now: SystemTime) -> String {
    let dur = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs_day = dur.as_secs() % 86_400;
    let hours = secs_day / 3_600;
    let mins = (secs_day % 3_600) / 60;
    let secs = secs_day % 60;
    let millis = dur.subsec_millis();
    format!("{hours:02}:{mins:02}:{secs:02}.{millis:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_caps_ring_buffer_and_advances_sequence() {
        let mut local = LogStore::new();
        for i in 0..(MAX_ENTRIES + 25) {
            local.push(LogLevel::Info, format!("evento {i}"));
        }
        assert_eq!(local.entries.len(), MAX_ENTRIES);
        assert_eq!(local.seq, (MAX_ENTRIES + 25) as u64);
        assert_eq!(local.entries.front().unwrap().message, "evento 25");
        assert_eq!(
            local.entries.back().unwrap().message,
            format!("evento {}", MAX_ENTRIES + 24)
        );
    }

    #[test]
    fn sanitize_collapses_multiline_logs_cleanly() {
        assert_eq!(
            sanitize_single_line("falló ffmpeg:\n  línea 1\n\n  línea 2\n"),
            "falló ffmpeg: | línea 1 | línea 2"
        );
    }

    #[test]
    fn append_and_rotate_keep_recent_tail_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("freereels.log");
        for i in 0..50 {
            append_line_to_file(&path, &format!("linea-{i:03}-contenido")).unwrap();
        }
        let before = fs::metadata(&path).unwrap().len();
        assert!(before > 400);

        rotate_if_oversized(&path, 300);
        let after = fs::read_to_string(&path).unwrap();
        assert!(after.len() <= 300);
        assert!(after.contains("linea-049-contenido"));
        assert!(!after.starts_with('-'), "debe cortar en límite de línea");
    }
}
