//! Estado de la aplicación (arquitectura Elm de iced: State / Message / update).
//!
//! La UI existe desde el primer día, pero **la lógica de estado vive acá y no
//! en los widgets**: así se puede probar sin abrir una ventana. `view` solo
//! dibuja lo que el estado ya decidió.

use crate::config::{self, SecretId, SecretStore};
use crate::ffmpeg;
use crate::model::JobStatus;
use crate::paths;
use crate::render;
use iced::Task;
use std::path::PathBuf;

/// En qué pantalla está la app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Screen {
    /// Falta la key o ffmpeg: hay que resolverlo antes de nada.
    #[default]
    Setup,
    /// Todo listo para elegir un video.
    Ready,
    /// Analizando el video (probe de ffmpeg).
    Analyzing,
    /// Video analizado: se puede generar.
    SourceReady,
    /// El pipeline está corriendo.
    Working,
    /// Terminó y hay clips.
    Done,
}

/// Estado del chequeo de ffmpeg.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FfmpegState {
    #[default]
    Unknown,
    Checking,
    Ready {
        path: String,
    },
    Broken {
        message: String,
    },
}

/// Mensajes que disparan transiciones. Todo efecto externo (disco, red, ffmpeg)
/// entra por acá, nunca desde `view`.
#[derive(Debug, Clone)]
pub enum Message {
    /// Chequeo inicial: key en el keychain + doctor de ffmpeg.
    Boot,
    /// Releer si hay key guardada.
    RefreshKey,
    KeyRefreshed(bool),
    KeyChanged(String),
    SaveKey,
    KeySaved(Result<(), String>),
    FfmpegChecked(Box<FfmpegState>),
    SourceChanged(String),
    Analyze,
    SourceAnalyzed(Result<SourceInfo, String>),
    Generate,
    Reset,
}

/// Lo que se sabe del video elegido.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub crop: render::CropRect,
}

impl SourceInfo {
    /// Lo que va a pasar con el encuadre, en lenguaje humano.
    pub fn crop_summary(&self) -> String {
        format!(
            "{}×{} → recorte {}×{} en ({}, {}) → salida {}×{}",
            self.width,
            self.height,
            self.crop.w,
            self.crop.h,
            self.crop.x,
            self.crop.y,
            render::OUT_W,
            render::OUT_H,
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub screen: Screen,
    pub ffmpeg: FfmpegState,
    /// La key se pide en la pantalla de setup; al guardarla no se vuelve a leer.
    pub key_input: String,
    pub has_assemblyai_key: bool,
    pub source_input: String,
    pub source: Option<SourceInfo>,
    pub status: String,
    pub job_status: Option<JobStatus>,
}

impl State {
    /// ¿Puede arrancar un job? Es la única definición; `view` la consulta en vez
    /// de repetir la condición en cada botón.
    pub fn can_generate(&self) -> bool {
        matches!(self.screen, Screen::SourceReady | Screen::Done)
            && self.source.is_some()
            && self.has_assemblyai_key
            && matches!(self.ffmpeg, FfmpegState::Ready { .. })
    }

    /// Setup completo = key + ffmpeg.
    pub fn setup_complete(&self) -> bool {
        self.has_assemblyai_key && matches!(self.ffmpeg, FfmpegState::Ready { .. })
    }

    /// Línea de estado derivada de los requisitos. Al ser derivada no puede
    /// quedar desactualizada cuando se resuelve el último bloqueo.
    pub fn readiness_line(&self) -> &'static str {
        if self.setup_complete() {
            "Listo. Elegí un video."
        } else {
            "Completá la configuración para empezar."
        }
    }

    /// Lo que falta para poder trabajar, en orden de importancia.
    pub fn blockers(&self) -> Vec<String> {
        let mut blockers = Vec::new();
        if !self.has_assemblyai_key {
            blockers.push("Falta la key de AssemblyAI".to_string());
        }
        match &self.ffmpeg {
            FfmpegState::Ready { .. } => {}
            FfmpegState::Broken { message } => blockers.push(message.clone()),
            FfmpegState::Checking => blockers.push("Verificando ffmpeg…".to_string()),
            FfmpegState::Unknown => blockers.push("Falta verificar ffmpeg".to_string()),
        }
        blockers
    }
}

/// Aplica un mensaje y devuelve el efecto a ejecutar (nada, o una `Task`).
///
/// Función libre (no método) para poder testearla sin construir el
/// `Application` de iced: los tests llaman a `update` y descartan la `Task`.
pub fn update(state: &mut State, message: Message) -> Task<Message> {
    match message {
        Message::Boot | Message::RefreshKey => {
            state.ffmpeg = FfmpegState::Checking;
            state.status.clear();
            Task::batch([
                Task::perform(check_ffmpeg(), |state| {
                    Message::FfmpegChecked(Box::new(state))
                }),
                Task::perform(read_key(), Message::KeyRefreshed),
            ])
        }
        Message::KeyRefreshed(present) => {
            state.has_assemblyai_key = present;
            apply_readiness(state);
            Task::none()
        }
        Message::KeyChanged(value) => {
            state.key_input = value;
            Task::none()
        }
        Message::SaveKey => {
            let value = state.key_input.clone();
            Task::perform(save_key_async(value), Message::KeySaved)
        }
        Message::KeySaved(result) => {
            match result {
                Ok(()) => {
                    state.has_assemblyai_key = true;
                    // No dejamos la key en la memoria de la UI más de lo necesario.
                    state.key_input.clear();
                    state.status = "Key guardada en el keychain.".to_string();
                }
                Err(err) => {
                    state.status = format!("No se pudo guardar la key: {err}");
                }
            }
            apply_readiness(state);
            Task::none()
        }
        Message::FfmpegChecked(ffmpeg) => {
            state.ffmpeg = *ffmpeg;
            apply_readiness(state);
            Task::none()
        }
        Message::SourceChanged(value) => {
            state.source_input = value;
            // Elegir otro video invalida el análisis anterior.
            state.source = None;
            if state.screen == Screen::SourceReady {
                state.screen = Screen::Ready;
            }
            Task::none()
        }
        Message::Analyze => {
            let path = state.source_input.trim().to_string();
            if path.is_empty() {
                state.status = "Elegí un archivo primero.".to_string();
                return Task::none();
            }
            state.screen = Screen::Analyzing;
            state.status = "Analizando video…".to_string();
            Task::perform(analyze_source(PathBuf::from(path)), Message::SourceAnalyzed)
        }
        Message::SourceAnalyzed(result) => {
            match result {
                Ok(info) => {
                    state.status = format!("Video listo. {}", info.crop_summary());
                    state.source = Some(info);
                    state.screen = Screen::SourceReady;
                }
                Err(err) => {
                    state.status = format!("No se pudo leer el video: {err}");
                    state.source = None;
                    state.screen = Screen::Ready;
                }
            }
            Task::none()
        }
        Message::Generate => {
            if !state.can_generate() {
                state.status = "Todavía falta configuración.".to_string();
                return Task::none();
            }
            // El motor de render llega en la próxima tarea. No simulamos clips:
            // es preferible decir la verdad que mostrar progreso falso.
            state.screen = Screen::Working;
            state.job_status = Some(JobStatus::Queued);
            state.status =
                "Motor de render pendiente (próxima tarea): ya está todo lo demás.".to_string();
            Task::none()
        }
        Message::Reset => {
            state.source = None;
            state.source_input.clear();
            state.job_status = None;
            state.status.clear();
            apply_readiness(state);
            Task::none()
        }
    }
}

/// Recalcula pantalla y mensaje según los requisitos. Un solo lugar decide
/// "¿puedo trabajar?", así no hay dos verdades que se desincronicen.
fn apply_readiness(state: &mut State) {
    // El mensaje de "qué falta" es derivado (`readiness_line`), así que acá solo
    // se mueve la pantalla. Un solo lugar decide, no dos que se contradicen.
    state.screen = if state.setup_complete() {
        Screen::Ready
    } else {
        Screen::Setup
    };
}

/// Lee si hay key guardada. El keychain es bloqueante: va a un hilo aparte.
pub async fn read_key() -> bool {
    tokio::task::spawn_blocking(|| config::get_assemblyai_key().ok().flatten().is_some())
        .await
        .unwrap_or(false)
}

/// Guarda la key en el keychain real, desde un hilo de bloqueo.
pub async fn save_key_async(value: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || match save_key(&config::Keychain, &value) {
        Message::KeySaved(result) => result,
        _ => Err("resultado inesperado al guardar la key".to_string()),
    })
    .await
    .map_err(|err| format!("la operación se cortó: {err}"))?
}

/// Guarda la key en el store configurado. Devuelve el mensaje de resultado.
pub fn save_key(store: &dyn SecretStore, value: &str) -> Message {
    let value = value.trim();
    if value.is_empty() {
        return Message::KeySaved(Err("la key está vacía".to_string()));
    }
    match store.set(SecretId::AssemblyAi, value) {
        Ok(()) => Message::KeySaved(Ok(())),
        Err(err) => Message::KeySaved(Err(err.to_string())),
    }
}

/// Analiza el video en un hilo de bloqueo (ffmpeg es un proceso, no async).
pub async fn analyze_source(path: PathBuf) -> Result<SourceInfo, String> {
    tokio::task::spawn_blocking(move || -> Result<SourceInfo, String> {
        let resolved = ffmpeg::resolve().ok_or("no se encontró ffmpeg")?;
        let info = ffmpeg::probe_video(resolved.program(), &path).map_err(|err| err.to_string())?;
        let crop = render::centered_crop(info.width, info.height);
        Ok(SourceInfo {
            path,
            width: info.width,
            height: info.height,
            duration_secs: info.duration_secs,
            crop,
        })
    })
    .await
    .map_err(|err| format!("el análisis se cortó: {err}"))?
}

/// Chequeo de ffmpeg en background.
pub async fn check_ffmpeg() -> FfmpegState {
    tokio::task::spawn_blocking(|| {
        let report = ffmpeg::doctor();
        match (report.resolved, report.capabilities, report.error) {
            (Some(resolved), Some(caps), _) if caps.is_ready() => FfmpegState::Ready {
                path: resolved.program().display().to_string(),
            },
            (_, _, Some(err)) => FfmpegState::Broken { message: err },
            (_, Some(caps), None) => FfmpegState::Broken {
                message: format!("ffmpeg incompleto: falta {}", caps.missing().join(", ")),
            },
            _ => FfmpegState::Broken {
                message: "ffmpeg no disponible".to_string(),
            },
        }
    })
    .await
    .unwrap_or_else(|err| FfmpegState::Broken {
        message: format!("no se pudo verificar ffmpeg: {err}"),
    })
}

/// Directorio donde van a caer los clips.
pub fn output_dir() -> String {
    paths::clips_dir().display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ejecuta una transición descartando la `Task`: los tests verifican el
    /// estado, no los efectos externos (esos se prueban aparte).
    fn send(state: &mut State, message: Message) {
        let _ = update(state, message);
    }

    fn ready_state() -> State {
        State {
            screen: Screen::Ready,
            ffmpeg: FfmpegState::Ready {
                path: "/usr/bin/ffmpeg".into(),
            },
            has_assemblyai_key: true,
            ..State::default()
        }
    }

    fn source_info() -> SourceInfo {
        SourceInfo {
            path: PathBuf::from("/tmp/video.mp4"),
            width: 1920,
            height: 1080,
            duration_secs: 600.0,
            crop: render::centered_crop(1920, 1080),
        }
    }

    #[test]
    fn fresh_state_is_setup_and_blocked() {
        let state = State::default();
        assert_eq!(state.screen, Screen::Setup);
        assert!(!state.setup_complete());
        assert!(!state.can_generate());
        // Arranca con dos bloqueos: key y ffmpeg.
        assert_eq!(state.blockers().len(), 2);
    }

    #[test]
    fn a_ready_state_cannot_generate_without_a_source() {
        let state = ready_state();
        assert!(state.setup_complete());
        assert!(!state.can_generate(), "falta elegir video");
    }

    #[test]
    fn source_analysis_moves_to_source_ready() {
        let mut state = ready_state();
        send(&mut state, Message::SourceChanged("/tmp/v.mp4".into()));
        send(&mut state, Message::Analyze);
        assert_eq!(state.screen, Screen::Analyzing);

        send(&mut state, Message::SourceAnalyzed(Ok(source_info())));
        assert_eq!(state.screen, Screen::SourceReady);
        assert!(state.can_generate());
        assert!(state.status.contains("1920×1080"));
    }

    #[test]
    fn analysis_failure_keeps_the_user_in_ready() {
        let mut state = ready_state();
        send(
            &mut state,
            Message::SourceAnalyzed(Err("archivo roto".into())),
        );
        assert_eq!(state.screen, Screen::Ready);
        assert!(state.source.is_none());
        assert!(state.status.contains("archivo roto"));
    }

    #[test]
    fn empty_path_is_rejected_before_analyzing() {
        let mut state = ready_state();
        send(&mut state, Message::SourceChanged("   ".into()));
        send(&mut state, Message::Analyze);
        assert_eq!(state.screen, Screen::Ready, "no debe entrar en Analyzing");
        assert!(state.status.contains("Elegí un archivo"));
    }

    #[test]
    fn changing_source_invalidates_previous_analysis() {
        let mut state = ready_state();
        send(&mut state, Message::SourceChanged("/a.mp4".into()));
        send(&mut state, Message::SourceAnalyzed(Ok(source_info())));
        assert_eq!(state.screen, Screen::SourceReady);

        send(&mut state, Message::SourceChanged("/b.mp4".into()));
        assert!(state.source.is_none());
        assert_eq!(state.screen, Screen::Ready);
    }

    #[test]
    fn ffmpeg_broken_shows_the_reason_and_blocks() {
        let mut state = State::default();
        send(
            &mut state,
            Message::FfmpegChecked(Box::new(FfmpegState::Broken {
                message: "ffmpeg incompleto: falta libass (subtítulos quemados)".into(),
            })),
        );
        assert_eq!(state.screen, Screen::Setup);
        assert!(!state.setup_complete());
        let blockers = state.blockers();
        assert!(blockers.iter().any(|b| b.contains("libass")));
    }

    #[test]
    fn boot_is_effectful_and_ready_arrives_with_the_results() {
        // Boot no resuelve nada por sí solo: dispara los chequeos y deja la app
        // en "verificando". La pantalla Ready llega cuando llegan los efectos.
        let mut state = State {
            has_assemblyai_key: true,
            ffmpeg: FfmpegState::Ready {
                path: "/usr/bin/ffmpeg".into(),
            },
            ..State::default()
        };
        send(&mut state, Message::Boot);
        assert_eq!(state.ffmpeg, FfmpegState::Checking);
        assert_eq!(state.screen, Screen::Setup);

        send(&mut state, Message::KeyRefreshed(true));
        send(
            &mut state,
            Message::FfmpegChecked(Box::new(FfmpegState::Ready {
                path: "/usr/bin/ffmpeg".into(),
            })),
        );
        assert_eq!(state.screen, Screen::Ready);
        assert!(state.readiness_line().contains("Listo"));
    }

    #[test]
    fn readiness_needs_both_key_and_ffmpeg() {
        let mut state = State::default();
        send(&mut state, Message::KeyRefreshed(true));
        assert_eq!(state.screen, Screen::Setup, "falta ffmpeg");

        send(
            &mut state,
            Message::FfmpegChecked(Box::new(FfmpegState::Ready {
                path: "/usr/bin/ffmpeg".into(),
            })),
        );
        assert_eq!(state.screen, Screen::Ready);
    }

    #[test]
    fn saving_an_empty_key_fails_without_touching_the_store() {
        let store = config::MemoryStore::new();
        match save_key(&store, "   ") {
            Message::KeySaved(Err(err)) => assert!(err.contains("vacía")),
            other => panic!("esperaba error, llegó {other:?}"),
        }
        assert!(store.get(SecretId::AssemblyAi).unwrap().is_none());
    }

    #[test]
    fn saving_a_key_persists_it_and_marks_it_present() {
        let store = config::MemoryStore::new();
        let message = save_key(&store, " sk-123 ");
        let mut state = ready_state();
        state.has_assemblyai_key = false;
        send(&mut state, message);

        assert!(state.has_assemblyai_key);
        assert!(
            state.key_input.is_empty(),
            "no dejamos la key en memoria de UI"
        );
        assert_eq!(
            store.get(SecretId::AssemblyAi).unwrap().as_deref(),
            Some("sk-123"),
            "se guarda sin espacios"
        );
    }

    #[test]
    fn generate_without_prerequisites_is_rejected() {
        let mut state = State::default();
        send(&mut state, Message::Generate);
        assert_eq!(state.screen, Screen::Setup);
        assert!(state.status.contains("falta configuración"));
    }

    #[test]
    fn crop_summary_reads_like_a_sentence() {
        let summary = source_info().crop_summary();
        assert!(summary.contains("1920×1080"));
        assert!(summary.contains("1080×1920"));
    }
}
