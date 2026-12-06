//! Estado de la aplicación (arquitectura Elm de iced: State / Message / update).
//!
//! La UI existe desde el primer día, pero **la lógica de estado vive acá y no
//! en los widgets**: así se puede probar sin abrir una ventana. `view` solo
//! dibuja lo que el estado ya decidió.
//!
//! El flujo es: setup → elegir video → analizar → **elegir candidatos** →
//! renderizar los elegidos → lista de clips.

use crate::chatgpt::{self, Account};
use crate::config::{self, ReelDuration, SecretId, SecretStore};
use crate::ffmpeg;
use crate::log;
use crate::model::{Clip, JobStatus, Segment, Word};
use crate::paths;
use crate::pipeline::{self, Pipeline, Prepared, Progress, RunMetadata, Selection};
use crate::render;
use crate::subtitle::{
    CaptionPreset, CaptionStyle, TITLE_FONT_SIZE_DEFAULT, TITLE_FONT_SIZE_MAX, TITLE_FONT_SIZE_MIN,
    TitlePosition,
};
use crate::transcribe::{AssemblyAi, TranscribeStep};
use iced::Task;
use std::path::{Path, PathBuf};

/// Dimensiones del cuadro de preview 9:16 vertical (sin subtítulos) en la lista de candidatos.
pub const PREVIEW_W: u32 = 126;
pub const PREVIEW_H: u32 = 224;
/// Dimensiones lógicas (escala exacta 1:4 de 1080×1920) de la preview en el editor de estilo.
pub const STYLE_PREVIEW_W: u32 = 270;
pub const STYLE_PREVIEW_H: u32 = 480;
/// Resolución RGBA 2x Retina del cuadro extraído para la preview del editor de estilo.
const STYLE_PREVIEW_IMG_W: u32 = 540;
const STYLE_PREVIEW_IMG_H: u32 = 960;
/// ID del `text_input` para enfocar el título del candidato al tocar el lápiz.
pub const CANDIDATE_TITLE_INPUT_ID: &str = "candidate-title-input";
/// FPS del preview en vivo de un candidato.
const PREVIEW_FPS: f64 = 12.0;

/// En qué pantalla lógica está la app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Screen {
    /// Falta la key o ffmpeg: hay que resolverlo antes de nada.
    #[default]
    Setup,
    /// Todo listo para elegir un video.
    Ready,
    /// Analizando el video (probe de ffmpeg).
    Analyzing,
    /// Video analizado: se puede buscar candidatos.
    SourceReady,
    /// Transcribiendo y buscando candidatos.
    FindingCandidates,
    /// Hay candidatos y el usuario elige cuáles renderizar.
    Candidates,
    /// Se están renderizando los elegidos.
    Working,
    /// Terminó y hay clips.
    Done,
}

/// Paso del flujo en el sidebar (4 pasos del pipeline; Configuración va en modal con icono).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Video,
    Candidates,
    Render,
    Clips,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Video, Step::Candidates, Step::Render, Step::Clips];

    pub fn number(self) -> u8 {
        match self {
            Step::Video => 1,
            Step::Candidates => 2,
            Step::Render => 3,
            Step::Clips => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Step::Video => "Video",
            Step::Candidates => "Candidatos",
            Step::Render => "Render",
            Step::Clips => "Clips",
        }
    }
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

/// Un candidato propuesto, con su selección actual y su preview de video.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub segment: Segment,
    pub selected: bool,
    /// Recorte 9:16 vertical para el preview (centrado en la cara detectada o en el cuadro).
    pub crop: Option<render::CropRect>,
    /// Frame miniatura vertical 9:16 del segmento (video crudo, sin subtítulos).
    pub poster: Option<iced::widget::image::Handle>,
    /// Frame en vivo mientras se está reproduciendo el preview del candidato.
    pub live_frame: Option<iced::widget::image::Handle>,
}

impl Candidate {
    pub fn preview_frame(&self) -> Option<&iced::widget::image::Handle> {
        self.live_frame.as_ref().or(self.poster.as_ref())
    }
}

/// Mensajes que disparan transiciones. Todo efecto externo (disco, red, ffmpeg)
/// entra por acá, nunca desde `view`.
#[derive(Debug, Clone)]
pub enum Message {
    /// Chequeo inicial: key, ffmpeg y sesión de ChatGPT.
    Boot,
    /// Releer si hay key guardada.
    RefreshKey,
    KeyRefreshed(Option<String>),
    KeyChanged(String),
    SaveKey,
    KeySaved(Result<(), String>),
    FfmpegChecked(Box<FfmpegState>),
    SourceChanged(String),
    /// Abrir el explorador de archivos del SO.
    PickSource,
    SourcePicked(Option<String>),
    Analyze,
    SourceAnalyzed(Result<SourceInfo, String>),
    /// Transcribir y proponer candidatos.
    FindCandidates,
    /// Cancelar la transcripción o búsqueda de candidatos en curso.
    CancelFindCandidates,
    CandidatesReady(Result<Prepared, String>),
    ToggleCandidate(usize),
    SelectAllCandidates,
    SelectNoneCandidates,
    /// Llegó el frame miniatura (poster 9:16) y el recorte de un candidato.
    CandidatePoster(usize, iced::widget::image::Handle, render::CropRect),
    /// Reproducir o detener el preview en vivo (sin subtítulos) de un candidato.
    TogglePreview(usize),
    /// Frame en vivo del preview que se está reproduciendo.
    PreviewFrame(usize, iced::widget::image::Handle),
    /// Terminó la reproducción del preview de un candidato.
    PreviewEnded(usize),
    /// Copiar al portapapeles toda la transcripción perteneciente a un candidato.
    CopyCandidateTranscript(usize),
    /// Abrir la edición manual del título quemado arriba del reel para un candidato.
    StartEditCandidateTitle(usize),
    /// Texto borrador mientras se edita el título de un candidato.
    CandidateTitleChanged(String),
    /// Confirmar el nuevo título del candidato en edición.
    SaveCandidateTitle,
    /// Descartar la edición en curso del título de un candidato.
    CancelEditCandidateTitle,
    /// Renderizar los candidatos elegidos.
    Generate,
    BackToCandidates,
    /// Progreso emitido por la pipeline.
    PipelineProgress(Progress),
    RenderDone(Result<RunMetadata, String>),
    SignInChatGpt,
    SignInFinished(Result<chatgpt::Session, String>),
    DisconnectChatGpt,
    ChatGptDisconnected(Result<(), String>),
    ChatGptRefreshed(Option<chatgpt::Session>),
    ToggleUseChatGpt(bool),
    ToggleSelector,
    /// Elegir el rango de duración objetivo de los reels en Configuración.
    SelectReelDuration(ReelDuration),
    SettingsLoaded(config::Settings),
    SettingsSaved(Result<(), String>),
    /// Elegir el preset de estilo de subtítulos (por defecto `CaptionPreset::Default`).
    SelectCaptionPreset(CaptionPreset),
    /// Abrir la ventana de edición de estilo del reel.
    EditReelStyle,
    /// Cerrar la ventana de edición de estilo del reel.
    CloseStyleEditor,
    /// Llegó el frame vertical 9:16 en alta definición para la preview del editor de estilo.
    StylePreviewReady(Option<iced::widget::image::Handle>),
    /// Cambiar el tamaño del título superior en píxeles (slider).
    TitleFontSizeChanged(u32),
    /// Editar manualmente el valor numérico en `px` del título superior.
    TitleFontSizeInputChanged(String),
    /// Normalizar el campo de texto en `px` del título al confirmar.
    CommitTitleFontSizeInput,
    /// Elegir la posición vertical del título (`Top` o `AboveSubtitles`).
    SelectTitlePosition(TitlePosition),
    /// Frame de animación mientras el switch de ChatGPT transiciona.
    AnimationTick(iced::time::Instant),
    StartEditKey,
    CancelEditKey,
    OpenSettings,
    CloseSettings,
    /// Abrir o cerrar la consola de debug integrada (idéntica en macOS y Windows).
    ToggleDebugConsole,
    CloseDebugConsole,
    CopyDebugLogs,
    ClearDebugLogs,
    OpenLogsFolder,
    Navigate(Step),
    OpenClipsFolder,
    FolderOpened(Result<(), String>),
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

/// Key de AssemblyAI en memoria, con `Debug` redactado.
///
/// `State` deriva `Debug`; si la key fuera un `String`, un `{:?}` accidental la
/// imprimiría entera. El valor solo sale por [`ApiKey::expose`].
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redactada>")
    }
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub screen: Screen,
    /// Paso elegido manualmente en el sidebar (si `None`, manda `screen`).
    pub step_override: Option<Step>,
    pub ffmpeg: FfmpegState,
    /// La key se pide en la pantalla de setup; al guardarla no se vuelve a leer.
    pub key_input: String,
    pub editing_key: bool,
    pub key_error: Option<String>,
    pub has_assemblyai_key: bool,
    /// Copia en memoria de la key. Se lee del keychain una sola vez por
    /// proceso: cada lectura puede disparar el diálogo de macOS.
    assemblyai_key: Option<ApiKey>,
    pub source_input: String,
    pub source: Option<SourceInfo>,
    pub source_error: Option<String>,
    pub candidates_error: Option<String>,
    pub render_error: Option<String>,
    pub status: String,
    pub job_status: Option<JobStatus>,
    /// Resultado del análisis (transcript + candidatos), para renderizar sin
    /// volver a transcribir.
    pub prepared: Option<Prepared>,
    pub candidates: Vec<Candidate>,
    /// Índice del candidato cuyo preview se está reproduciendo ahora mismo.
    pub playing_candidate: Option<usize>,
    /// Handle que aborta la tarea de preparación/transcripción si el usuario cancela.
    prepare_task: Option<iced::task::Handle>,
    /// Handle que aborta la tarea de preview al pausar o cambiar de pantalla.
    preview_task: Option<iced::task::Handle>,
    /// Índice del último candidato cuya transcripción se copió al portapapeles.
    pub copied_candidate: Option<usize>,
    /// Índice del candidato cuyo título se está editando manualmente ahora mismo.
    pub editing_candidate_title: Option<usize>,
    /// Borrador en curso del título del candidato en edición.
    pub candidate_title_input: String,
    /// Cola de segmentos enviados al render actual.
    pub render_queue: Vec<Segment>,
    /// Clips de la corrida terminada.
    pub clips: Vec<Clip>,
    /// Etapa actual, para la barra de progreso.
    pub progress: Option<Progress>,
    /// Cuenta de ChatGPT conectada (solo el label, nunca los tokens).
    pub chatgpt: Option<Account>,
    /// Sesión completa, para no releer el keychain en cada análisis. Puede
    /// quedar `None` aunque `chatgpt` esté poblado si el último intento falló:
    /// en ese caso se relee una vez más (el refresh token rota).
    chatgpt_session: Option<chatgpt::Session>,
    /// Si se usa ChatGPT para proponer candidatos. Opcional.
    pub use_chatgpt: bool,
    /// Rango de duración objetivo elegido en Configuración (por defecto 30s a 45s).
    pub reel_duration: ReelDuration,
    /// Preset de estilo de subtítulos activo (por defecto `CaptionPreset::Default`).
    pub caption_preset: CaptionPreset,
    /// Tamaño del título superior en `px` para 1080×1920 (`0` = `TITLE_FONT_SIZE_DEFAULT`).
    pub title_font_size: u32,
    /// Texto editable del campo `px` del título en el editor de estilo.
    pub title_font_size_input: String,
    /// Posición vertical del título quemado (`Top` por defecto o `AboveSubtitles`).
    pub title_position: TitlePosition,
    /// Si está abierta la ventana modal de edición de estilo del reel.
    pub style_editor_open: bool,
    /// Frame vertical 9:16 nítido cacheado para la preview del editor de estilo.
    pub style_preview_frame: Option<iced::widget::image::Handle>,
    /// Posición animada del switch de ChatGPT (`0.0` = apagado, `1.0` = prendido).
    pub use_chatgpt_progress: f32,
    use_chatgpt_anim: Option<(f32, f32, iced::time::Instant)>,
    pub signing_in: bool,
    /// Último error al conectar ChatGPT, para mostrarlo en Configuración.
    pub chatgpt_error: Option<String>,
    /// Ángulo en grados (`0.0..360.0`) para girar el spinner de carga.
    pub spinner_deg: f32,
    spinner_last_tick: Option<iced::time::Instant>,
    /// Si el usuario abrió el pop-up de Configuración manualmente con el icono.
    pub settings_open: bool,
    /// Si está abierta la consola de debug integrada.
    pub debug_console_open: bool,
    /// Si se acaban de copiar los logs al portapapeles.
    pub debug_logs_copied: bool,
    /// Si el chequeo inicial de la key ya terminó (evita flashear el pop-up en el frame 0).
    key_checked: bool,
}

/// Duración de la transición del switch (compatible con `.switch` del canvas: 160 ms).
const SWITCH_ANIM_SECS: f32 = 0.16;

fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn set_use_chatgpt_instant(state: &mut State, enabled: bool) {
    state.use_chatgpt = enabled;
    state.use_chatgpt_progress = if enabled { 1.0 } else { 0.0 };
    state.use_chatgpt_anim = None;
}

fn animate_use_chatgpt(state: &mut State, enabled: bool, now: iced::time::Instant) {
    state.use_chatgpt = enabled;
    let target = if enabled { 1.0 } else { 0.0 };
    if (state.use_chatgpt_progress - target).abs() <= f32::EPSILON {
        state.use_chatgpt_progress = target;
        state.use_chatgpt_anim = None;
    } else {
        state.use_chatgpt_anim = Some((state.use_chatgpt_progress, target, now));
    }
}

impl State {
    /// Paso natural según el estado del pipeline.
    pub fn natural_step(&self) -> Step {
        match self.screen {
            Screen::Setup | Screen::Ready | Screen::Analyzing | Screen::SourceReady => Step::Video,
            Screen::FindingCandidates | Screen::Candidates => Step::Candidates,
            Screen::Working => Step::Render,
            Screen::Done => Step::Clips,
        }
    }

    /// Paso actualmente visible en la UI.
    pub fn active_step(&self) -> Step {
        self.step_override.unwrap_or_else(|| self.natural_step())
    }

    /// ¿Debe mostrarse el pop-up (modal) de Configuración?
    ///
    /// Se muestra si el usuario lo abrió con el icono (`settings_open`) o
    /// automáticamente cuando falta configurar la key o `ffmpeg` está roto.
    pub fn show_settings_modal(&self) -> bool {
        if self.settings_open {
            return true;
        }
        let missing_key = self.key_checked && !self.has_assemblyai_key;
        let broken_ffmpeg = matches!(self.ffmpeg, FfmpegState::Broken { .. });
        missing_key || broken_ffmpeg
    }

    /// ¿Ese paso del sidebar ya se completó?
    pub fn step_done(&self, step: Step) -> bool {
        if self.active_step() == step {
            return false;
        }
        match step {
            Step::Video => self.source.is_some(),
            Step::Candidates => {
                !self.candidates.is_empty()
                    && (matches!(self.screen, Screen::Working | Screen::Done)
                        || !self.clips.is_empty()
                        || matches!(self.active_step(), Step::Render | Step::Clips))
            }
            Step::Render => !self.clips.is_empty(),
            Step::Clips => false,
        }
    }

    /// ¿El usuario puede navegar a ese paso desde el sidebar?
    ///
    /// Solo se habilitan los pasos cuyos requisitos previos ya se completaron:
    /// - `Video`: cuando la configuración está completa (`setup_complete()`).
    /// - `Candidates`: cuando el video ya fue analizado y se empezó o terminó
    ///   la búsqueda de candidatos (o hubo un error en esa etapa).
    /// - `Render`: cuando se inició un render, hubo un error de render o ya hay
    ///   clips generados.
    /// - `Clips`: cuando ya hay clips generados (`Screen::Done` o `!clips.is_empty()`).
    pub fn step_enabled(&self, step: Step) -> bool {
        match step {
            Step::Video => self.setup_complete(),
            Step::Candidates => {
                self.setup_complete()
                    && self.source.is_some()
                    && (matches!(
                        self.screen,
                        Screen::FindingCandidates
                            | Screen::Candidates
                            | Screen::Working
                            | Screen::Done
                    ) || self.prepared.is_some()
                        || self.candidates_error.is_some())
            }
            Step::Render => {
                self.setup_complete()
                    && self.source.is_some()
                    && (matches!(self.screen, Screen::Working | Screen::Done)
                        || !self.render_queue.is_empty()
                        || self.render_error.is_some()
                        || !self.clips.is_empty())
            }
            Step::Clips => {
                self.setup_complete()
                    && self.source.is_some()
                    && (self.screen == Screen::Done || !self.clips.is_empty())
            }
        }
    }

    /// Nombre corto del archivo de video actual, si hay uno elegido.
    pub fn source_file_name(&self) -> Option<String> {
        let path = if let Some(info) = &self.source {
            info.path.as_path()
        } else {
            let trimmed = self.source_input.trim();
            if trimmed.is_empty() {
                return None;
            }
            std::path::Path::new(trimmed)
        };
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .or_else(|| Some(path.display().to_string()))
    }

    /// ¿Hay una animación de UI en curso que requiera escuchar frames?
    pub fn is_animating(&self) -> bool {
        self.use_chatgpt_anim.is_some()
            || self.is_busy()
            || self.signing_in
            || (self.show_settings_modal()
                && matches!(self.ffmpeg, FfmpegState::Checking | FfmpegState::Unknown))
    }

    /// Etiqueta humana del selector activo para el chip de la toolbar.
    pub fn selector_label(&self) -> &'static str {
        if self.use_chatgpt && self.chatgpt.is_some() {
            "ChatGPT"
        } else {
            "Heurística"
        }
    }

    /// Tamaño efectivo en `px` (sobre lienzo 1080×1920) del título superior del reel.
    pub fn title_px(&self) -> u32 {
        if self.title_font_size == 0 {
            TITLE_FONT_SIZE_DEFAULT
        } else {
            self.title_font_size
                .clamp(TITLE_FONT_SIZE_MIN, TITLE_FONT_SIZE_MAX)
        }
    }

    /// [`CaptionStyle`] completo a aplicar al renderizar (preset + tamaño y posición del título).
    pub fn reel_style(&self) -> CaptionStyle {
        let mut style = self.caption_preset.style();
        style.title_font_size = Some(self.title_px());
        style.title_position = self.title_position;
        style
    }

    /// Imagen de fondo 9:16 para la ventana de estilo (frame HD si ya cargó, o poster de candidato).
    pub fn style_preview_image(&self) -> Option<&iced::widget::image::Handle> {
        self.style_preview_frame
            .as_ref()
            .or_else(|| {
                self.candidates
                    .iter()
                    .find(|c| c.selected && c.poster.is_some())
                    .and_then(|c| c.poster.as_ref())
            })
            .or_else(|| self.candidates.iter().find_map(|c| c.poster.as_ref()))
    }

    /// Título de muestra para la preview del editor de estilo (usa un candidato real si tiene).
    pub fn style_preview_sample_title(&self) -> &str {
        self.candidates
            .iter()
            .find(|c| c.selected && !c.segment.title.trim().is_empty())
            .or_else(|| {
                self.candidates
                    .iter()
                    .find(|c| !c.segment.title.trim().is_empty())
            })
            .map(|c| c.segment.title.as_str())
            .unwrap_or("El secreto clave del 90% hoy")
    }

    /// ¿Está corriendo una tarea pesada?
    pub fn is_busy(&self) -> bool {
        matches!(
            self.screen,
            Screen::Analyzing | Screen::FindingCandidates | Screen::Working
        )
    }

    /// ¿Puede renderizar? Hay candidatos elegidos y el setup está completo.
    pub fn can_generate(&self) -> bool {
        matches!(self.screen, Screen::Candidates | Screen::Done)
            && self.prepared.is_some()
            && self.selected_count() > 0
            && self.setup_complete()
    }

    /// ¿Puede transcribir y buscar candidatos?
    pub fn can_find_candidates(&self) -> bool {
        matches!(
            self.screen,
            Screen::SourceReady | Screen::Candidates | Screen::Done
        ) && self.source.is_some()
            && self.setup_complete()
    }

    /// Setup completo = key + ffmpeg. ChatGPT es opcional.
    pub fn setup_complete(&self) -> bool {
        self.has_assemblyai_key && matches!(self.ffmpeg, FfmpegState::Ready { .. })
    }

    pub fn selected_count(&self) -> usize {
        self.candidates
            .iter()
            .filter(|candidate| candidate.selected)
            .count()
    }

    pub fn selected_segments(&self) -> Vec<Segment> {
        self.candidates
            .iter()
            .filter(|candidate| candidate.selected)
            .map(|candidate| candidate.segment.clone())
            .collect()
    }

    /// Línea de estado derivada de los requisitos.
    pub fn readiness_line(&self) -> &'static str {
        match self.screen {
            Screen::Setup => "Completá la configuración para empezar.",
            Screen::Ready => "Listo. Elegí un video.",
            Screen::Analyzing => "Analizando el video…",
            Screen::SourceReady => "Video listo. Buscá los clips candidatos.",
            Screen::FindingCandidates => "Buscando candidatos…",
            Screen::Candidates => "Elegí los candidatos y generá los clips.",
            Screen::Working => "Renderizando los clips elegidos…",
            Screen::Done => "Listo. Los clips están en la carpeta.",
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

/// Estado inicial de iced + chequeo de arranque (ffmpeg, key y ChatGPT).
///
/// Sin esto la app arranca en `Setup` y **nunca** dispara `Boot`: la pantalla
/// queda en "ffmpeg sin verificar" para siempre.
pub fn boot() -> (State, Task<Message>) {
    log::init();
    log::info(format!(
        "[boot] FreeReels v{} ({}/{}) · data_dir={}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        paths::data_dir().display()
    ));
    let mut state = State::default();
    let task = update(&mut state, Message::Boot);
    (state, task)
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
                Task::perform(read_chatgpt(), Message::ChatGptRefreshed),
                Task::perform(read_settings(), Message::SettingsLoaded),
            ])
        }
        Message::SettingsLoaded(settings) => {
            state.reel_duration = settings.reel_duration;
            state.caption_preset = settings.caption_preset;
            state.title_font_size = settings
                .title_font_size
                .clamp(TITLE_FONT_SIZE_MIN, TITLE_FONT_SIZE_MAX);
            state.title_font_size_input = state.title_px().to_string();
            state.title_position = settings.title_position;
            Task::none()
        }
        Message::SettingsSaved(Err(err)) => {
            state.status = format!("No se pudo guardar la preferencia: {err}");
            Task::none()
        }
        Message::SettingsSaved(Ok(())) => Task::none(),
        Message::KeyRefreshed(key) => {
            state.key_checked = true;
            state.has_assemblyai_key = key.is_some();
            log::info(match &key {
                Some(k) => format!("[config] key de AssemblyAI presente (largo={})", k.len()),
                None => "[config] key de AssemblyAI no configurada".to_string(),
            });
            state.assemblyai_key = key.map(ApiKey::new);
            apply_readiness(state);
            Task::none()
        }
        Message::ChatGptRefreshed(session) => {
            state.chatgpt = session.as_ref().map(Account::from_session);
            if let Some(acc) = &state.chatgpt {
                log::info(format!("[config] sesión de ChatGPT activa ({})", acc.label));
            }
            set_use_chatgpt_instant(state, state.chatgpt.is_some());
            state.chatgpt_session = session;
            Task::none()
        }
        Message::KeyChanged(value) => {
            state.key_input = value;
            state.key_error = None;
            Task::none()
        }
        Message::SaveKey => {
            let value = state.key_input.clone();
            // Guardamos también en memoria: el próximo análisis no necesita
            // volver a pedirle la key al keychain.
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                state.assemblyai_key = Some(ApiKey::new(trimmed));
            }
            Task::perform(save_key_async(value), Message::KeySaved)
        }
        Message::KeySaved(result) => {
            state.key_checked = true;
            match result {
                Ok(()) => {
                    state.has_assemblyai_key = true;
                    state.editing_key = false;
                    state.key_error = None;
                    // No dejamos la key en la memoria de la UI más de lo necesario.
                    state.key_input.clear();
                    state.status = "Key guardada en el keychain.".to_string();
                    log::info("[config] key de AssemblyAI guardada correctamente");
                }
                Err(err) => {
                    state.key_error = Some(err.clone());
                    state.status = format!("No se pudo guardar la key: {err}");
                    log::error(format!("[config] error guardando key de AssemblyAI: {err}"));
                }
            }
            apply_readiness(state);
            Task::none()
        }
        Message::FfmpegChecked(ffmpeg) => {
            match &*ffmpeg {
                FfmpegState::Ready { path } => log::info(format!("[ffmpeg] listo: {path}")),
                FfmpegState::Broken { message } => {
                    log::error(format!("[ffmpeg] no disponible: {message}"))
                }
                _ => {}
            }
            state.ffmpeg = *ffmpeg;
            apply_readiness(state);
            Task::none()
        }
        Message::SourceChanged(value) => {
            reset_analysis(state);
            state.source_input = value;
            state.source = None;
            state.source_error = None;
            state.step_override = None;
            Task::none()
        }
        Message::PickSource => Task::perform(pick_source_file(), Message::SourcePicked),
        Message::SourcePicked(Some(path)) => {
            reset_analysis(state);
            state.source = None;
            state.source_error = None;
            state.source_input = path;
            state.step_override = None;
            if matches!(
                state.screen,
                Screen::SourceReady | Screen::Candidates | Screen::Done
            ) {
                state.screen = Screen::Ready;
            }
            state.status = "Video elegido. Tocá Analizar.".to_string();
            Task::none()
        }
        Message::SourcePicked(None) => Task::none(),
        Message::Analyze => {
            if !state.setup_complete() {
                state.status = "Todavía falta configuración.".to_string();
                return Task::none();
            }
            if state.is_busy() {
                return Task::none();
            }
            let path = state.source_input.trim().to_string();
            if path.is_empty() {
                state.status = "Elegí un archivo primero.".to_string();
                return Task::none();
            }
            reset_analysis(state);
            state.source_error = None;
            state.step_override = None;
            state.screen = Screen::Analyzing;
            state.status = "Analizando video…".to_string();
            log::info(format!("[video] analizando archivo: {path}"));
            Task::perform(analyze_source(PathBuf::from(path)), Message::SourceAnalyzed)
        }
        Message::SourceAnalyzed(result) => {
            state.step_override = None;
            match result {
                Ok(info) => {
                    log::info(format!(
                        "[video] listo: {} ({:.1}s)",
                        info.crop_summary(),
                        info.duration_secs
                    ));
                    state.source_error = None;
                    state.status = format!(
                        "Video listo. {} — buscá los candidatos.",
                        info.crop_summary()
                    );
                    state.source = Some(info);
                    state.screen = Screen::SourceReady;
                }
                Err(err) => {
                    log::error(format!("[video] no se pudo analizar: {err}"));
                    state.source_error = Some(err.clone());
                    state.status = format!("No se pudo leer el video: {err}");
                    state.source = None;
                    state.screen = Screen::Ready;
                }
            }
            Task::none()
        }
        Message::FindCandidates => {
            if !state.can_find_candidates() {
                state.status = "Todavía falta configuración o elegir un video.".to_string();
                return Task::none();
            }
            let Some(source) = state.source.clone() else {
                state.status = "Elegí un video primero.".to_string();
                return Task::none();
            };
            let FfmpegState::Ready { path } = &state.ffmpeg else {
                state.status = "ffmpeg no está listo.".to_string();
                return Task::none();
            };
            let ffmpeg = PathBuf::from(path);
            let use_chatgpt = state.use_chatgpt && state.chatgpt.is_some();

            state.step_override = None;
            state.candidates_error = None;
            state.screen = Screen::FindingCandidates;
            state.progress = Some(Progress::Transcribing);
            state.job_status = Some(JobStatus::Transcribing);
            state.status = Progress::Transcribing.label();
            reset_candidates(state);

            let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
            let task = Task::batch([
                Task::perform(
                    run_prepare(
                        source.path,
                        ffmpeg,
                        use_chatgpt,
                        state.reel_duration,
                        state
                            .assemblyai_key
                            .as_ref()
                            .map(|key| key.expose().to_string()),
                        state.chatgpt_session.clone(),
                        sender,
                    ),
                    Message::CandidatesReady,
                ),
                Task::stream(receiver).map(Message::PipelineProgress),
            ]);
            let (abortable, handle) = Task::abortable(task);
            state.prepare_task = Some(handle.abort_on_drop());
            abortable
        }
        Message::CancelFindCandidates => {
            state.prepare_task = None;
            if state.screen == Screen::FindingCandidates {
                state.progress = None;
                state.job_status = None;
                state.step_override = None;
                state.screen = Screen::SourceReady;
                state.status = "Transcripción cancelada.".to_string();
                log::warn("[pipeline] transcripción cancelada manualmente por el usuario");
            }
            Task::none()
        }
        Message::CandidatesReady(result) => {
            state.prepare_task = None;
            stop_preview(state);
            state.copied_candidate = None;
            match result {
                Ok(prepared) => {
                    let total = prepared.candidates.len();
                    let refreshed_session = prepared.session.clone();
                    let model_note = prepared
                        .model
                        .as_deref()
                        .map(|model| format!(" con {model}"))
                        .unwrap_or_default();
                    let segments = prepared.candidates.clone();
                    state.candidates = prepared
                        .candidates
                        .iter()
                        .map(|segment| Candidate {
                            segment: segment.clone(),
                            selected: true,
                            crop: None,
                            poster: None,
                            live_frame: None,
                        })
                        .collect();
                    state.prepared = Some(prepared);
                    // La sesión pudo refrescarse: guardamos la copia nueva
                    // para el próximo análisis sin tocar el keychain.
                    if let Some(session) = refreshed_session {
                        state.chatgpt_session = Some(session);
                    }
                    state.candidates_error = None;
                    state.step_override = None;
                    state.progress = None;
                    state.job_status = None;
                    state.screen = Screen::Candidates;
                    state.status = format!(
                        "{total} candidato(s){model_note}. Destildá los que no quieras y generá los clips."
                    );

                    if let (Some(source), FfmpegState::Ready { path }) =
                        (&state.source, &state.ffmpeg)
                    {
                        let ffmpeg = PathBuf::from(path);
                        let source = source.clone();
                        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
                        return Task::batch([
                            Task::perform(
                                extract_candidate_posters(ffmpeg, source, segments, sender),
                                |_| Message::PreviewEnded(usize::MAX),
                            ),
                            Task::stream(receiver),
                        ]);
                    }
                }
                Err(err) => {
                    log::error(format!("[pipeline] falló búsqueda de candidatos: {err}"));
                    // Volvemos a SourceReady: no hace falta reanalizar el video.
                    // Si el intento usó ChatGPT, descartamos la copia en memoria:
                    // el refresh token pudo haber rotado y quedar viejo.
                    if state.use_chatgpt {
                        state.chatgpt_session = None;
                    }
                    state.candidates_error = Some(err.clone());
                    state.step_override = Some(Step::Candidates);
                    state.progress = None;
                    state.job_status = Some(JobStatus::Failed(err.clone()));
                    state.screen = Screen::SourceReady;
                    state.status = format!("❌ {err}");
                }
            }
            Task::none()
        }
        Message::PipelineProgress(progress) => {
            // Un progreso tardío no debe pisar el estado final.
            if !matches!(state.screen, Screen::FindingCandidates | Screen::Working) {
                return Task::none();
            }
            state.progress = Some(progress);
            state.status = progress.label();
            state.job_status = Some(job_status_for(progress));
            Task::none()
        }
        Message::ToggleCandidate(index) => {
            if let Some(candidate) = state.candidates.get_mut(index) {
                candidate.selected = !candidate.selected;
                state.status = selection_status(state);
            }
            Task::none()
        }
        Message::SelectAllCandidates => {
            for candidate in &mut state.candidates {
                candidate.selected = true;
            }
            state.status = selection_status(state);
            Task::none()
        }
        Message::SelectNoneCandidates => {
            for candidate in &mut state.candidates {
                candidate.selected = false;
            }
            state.status = selection_status(state);
            Task::none()
        }
        Message::CandidatePoster(index, handle, crop) => {
            if let Some(candidate) = state.candidates.get_mut(index) {
                candidate.poster = Some(handle);
                candidate.crop = Some(crop);
            }
            Task::none()
        }
        Message::TogglePreview(index) => {
            if state.playing_candidate == Some(index) {
                stop_preview(state);
                return Task::none();
            }
            stop_preview(state);
            let Some(candidate) = state.candidates.get(index) else {
                return Task::none();
            };
            let (Some(source), FfmpegState::Ready { path }) = (&state.source, &state.ffmpeg) else {
                return Task::none();
            };
            let ffmpeg = PathBuf::from(path);
            let source_path = source.path.clone();
            let segment = candidate.segment.clone();
            let crop = candidate.crop.unwrap_or(source.crop);
            state.playing_candidate = Some(index);

            let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
            let task = Task::batch([
                Task::perform(
                    stream_candidate_preview(ffmpeg, source_path, segment, crop, index, sender),
                    move |()| Message::PreviewEnded(index),
                ),
                Task::stream(receiver),
            ]);
            let (abortable, handle) = Task::abortable(task);
            state.preview_task = Some(handle.abort_on_drop());
            abortable
        }
        Message::PreviewFrame(index, handle) => {
            if state.playing_candidate == Some(index)
                && let Some(candidate) = state.candidates.get_mut(index)
            {
                candidate.live_frame = Some(handle);
            }
            Task::none()
        }
        Message::PreviewEnded(index) => {
            if state.playing_candidate == Some(index) {
                stop_preview(state);
            }
            Task::none()
        }
        Message::CopyCandidateTranscript(index) => {
            let (Some(candidate), Some(prepared)) =
                (state.candidates.get(index), state.prepared.as_ref())
            else {
                return Task::none();
            };
            let transcript = segment_transcript(&prepared.transcript, &candidate.segment);
            let word_count = transcript.split_whitespace().count();
            state.copied_candidate = Some(index);
            state.status =
                format!("Transcripción copiada al portapapeles ({word_count} palabras).");
            iced::clipboard::write(transcript)
        }
        Message::StartEditCandidateTitle(index) => {
            commit_candidate_title_edit(state);
            let Some(candidate) = state.candidates.get(index) else {
                return Task::none();
            };
            state.editing_candidate_title = Some(index);
            state.candidate_title_input = candidate.segment.title.clone();
            iced::widget::operation::focus(iced::widget::Id::new(CANDIDATE_TITLE_INPUT_ID))
        }
        Message::CandidateTitleChanged(value) => {
            if state.editing_candidate_title.is_some() {
                state.candidate_title_input = value;
            }
            Task::none()
        }
        Message::SaveCandidateTitle => {
            commit_candidate_title_edit(state);
            Task::none()
        }
        Message::CancelEditCandidateTitle => {
            state.editing_candidate_title = None;
            state.candidate_title_input.clear();
            Task::none()
        }
        Message::Generate => {
            commit_candidate_title_edit(state);
            stop_preview(state);
            if !state.can_generate() {
                state.status = "Elegí al menos un candidato para generar.".to_string();
                return Task::none();
            }
            let Some(prepared) = state.prepared.clone() else {
                state.status = "Volvé a buscar candidatos.".to_string();
                return Task::none();
            };
            let Some(source) = state.source.clone() else {
                state.status = "Elegí un video primero.".to_string();
                return Task::none();
            };
            let FfmpegState::Ready { path } = &state.ffmpeg else {
                state.status = "ffmpeg no está listo.".to_string();
                return Task::none();
            };
            let ffmpeg = PathBuf::from(path);
            let chosen = state.selected_segments();
            if chosen.is_empty() {
                state.status = "Elegí al menos un candidato para generar.".to_string();
                return Task::none();
            }

            state.step_override = None;
            state.style_editor_open = false;
            state.render_error = None;
            state.render_queue = chosen.clone();
            state.screen = Screen::Working;
            state.progress = Some(Progress::Rendering {
                done: 0,
                total: chosen.len(),
            });
            state.job_status = Some(JobStatus::Rendering);
            state.status = format!("Renderizando {} clip(s)…", chosen.len());
            state.clips.clear();

            let style = state.reel_style();
            let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
            Task::batch([
                Task::perform(
                    run_render(source.path, ffmpeg, prepared, chosen, style, sender),
                    Message::RenderDone,
                ),
                Task::stream(receiver).map(Message::PipelineProgress),
            ])
        }
        Message::RenderDone(result) => {
            match result {
                Ok(metadata) => {
                    log::info(format!(
                        "[render] completado: {} clip(s) en {}",
                        metadata.clips.len(),
                        output_dir()
                    ));
                    state.clips = metadata.clips;
                    state.render_error = None;
                    state.step_override = None;
                    state.progress = Some(Progress::Finished {
                        clips: state.clips.len(),
                    });
                    state.job_status = Some(JobStatus::Completed);
                    state.status = format!("✅ {} clip(s) en {}", state.clips.len(), output_dir());
                    state.screen = Screen::Done;
                }
                Err(err) => {
                    log::error(format!("[render] falló render: {err}"));
                    // El transcript ya está pago: volvemos a la lista de
                    // candidatos para reintentar sin transcribir de nuevo.
                    state.render_error = Some(err.clone());
                    state.step_override = Some(Step::Render);
                    state.progress = None;
                    state.job_status = Some(JobStatus::Failed(err.clone()));
                    state.screen = Screen::Candidates;
                    state.status = format!("❌ {err}");
                }
            }
            Task::none()
        }
        Message::BackToCandidates => {
            state.step_override = Some(Step::Candidates);
            state.render_error = None;
            if state.prepared.is_some() {
                state.progress = None;
                state.screen = Screen::Candidates;
                state.status = selection_status(state);
            }
            Task::none()
        }
        Message::SignInChatGpt => {
            if state.signing_in {
                return Task::none();
            }
            state.signing_in = true;
            state.chatgpt_error = None;
            log::info("[chatgpt] iniciando login en el navegador");
            state.status =
                "Esperando la autorización en el navegador… completá el login y volvé.".to_string();
            Task::perform(sign_in_chatgpt(), Message::SignInFinished)
        }
        Message::SignInFinished(result) => {
            state.signing_in = false;
            match result {
                Ok(session) => {
                    let account = Account::from_session(&session);
                    log::info(format!("[chatgpt] conectado como {}", account.label));
                    state.status = format!("✅ ChatGPT conectado como {}.", account.label);
                    state.chatgpt = Some(account);
                    state.chatgpt_session = Some(session);
                    set_use_chatgpt_instant(state, true);
                }
                Err(err) => {
                    log::error(format!("[chatgpt] login falló: {err}"));
                    state.status = format!("❌ No se pudo conectar con ChatGPT: {err}");
                    state.chatgpt_error = Some(err);
                }
            }
            Task::none()
        }
        Message::DisconnectChatGpt => {
            state.chatgpt = None;
            state.chatgpt_session = None;
            set_use_chatgpt_instant(state, false);
            Task::perform(disconnect_chatgpt(), Message::ChatGptDisconnected)
        }
        Message::ChatGptDisconnected(result) => {
            state.status = match result {
                Ok(()) => "Sesión de ChatGPT desconectada.".to_string(),
                Err(err) => format!("No se pudo borrar la sesión de ChatGPT: {err}"),
            };
            Task::none()
        }
        Message::ToggleUseChatGpt(enabled) => {
            if state.chatgpt.is_some() {
                animate_use_chatgpt(state, enabled, iced::time::Instant::now());
            }
            Task::none()
        }
        Message::ToggleSelector => {
            if state.chatgpt.is_some() {
                let next = !state.use_chatgpt;
                animate_use_chatgpt(state, next, iced::time::Instant::now());
                state.status = format!("Selector: {}.", state.selector_label());
            } else {
                state.settings_open = true;
                state.status =
                    "Conectá ChatGPT en Configuración para usarlo como selector.".to_string();
            }
            Task::none()
        }
        Message::SelectReelDuration(duration) => {
            state.reel_duration = duration;
            state.status = format!("Duración de reels: {}.", duration.label());
            Task::perform(save_reel_duration(duration), Message::SettingsSaved)
        }
        Message::SelectCaptionPreset(preset) => {
            state.caption_preset = preset;
            let title_px = state.title_px();
            let pos = state.title_position;
            state.status = format!("Estilo de subtítulos: {}.", preset.name());
            Task::perform(
                save_style_settings(preset, title_px, pos),
                Message::SettingsSaved,
            )
        }
        Message::EditReelStyle => {
            stop_preview(state);
            let px = state.title_px();
            state.title_font_size = px;
            state.title_font_size_input = px.to_string();
            state.style_editor_open = true;

            if state.style_preview_frame.is_none()
                && let FfmpegState::Ready { path } = &state.ffmpeg
                && let Some(source) = &state.source
            {
                let candidate = state
                    .candidates
                    .iter()
                    .find(|c| c.selected)
                    .or_else(|| state.candidates.first());
                let at_ms = candidate.map_or(0, |c| {
                    c.segment.start_ms + c.segment.end_ms.saturating_sub(c.segment.start_ms) / 3
                });
                let crop = candidate.and_then(|c| c.crop).unwrap_or(source.crop);
                return Task::perform(
                    extract_style_preview(PathBuf::from(path), source.path.clone(), at_ms, crop),
                    Message::StylePreviewReady,
                );
            }
            Task::none()
        }
        Message::CloseStyleEditor => {
            state.style_editor_open = false;
            state.title_font_size_input = state.title_px().to_string();
            Task::none()
        }
        Message::StylePreviewReady(handle) => {
            if let Some(handle) = handle {
                state.style_preview_frame = Some(handle);
            }
            Task::none()
        }
        Message::TitleFontSizeChanged(px) => {
            let clamped = px.clamp(TITLE_FONT_SIZE_MIN, TITLE_FONT_SIZE_MAX);
            state.title_font_size = clamped;
            state.title_font_size_input = clamped.to_string();
            let preset = state.caption_preset;
            let pos = state.title_position;
            Task::perform(
                save_style_settings(preset, clamped, pos),
                Message::SettingsSaved,
            )
        }
        Message::TitleFontSizeInputChanged(raw) => {
            let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            state.title_font_size_input = digits.clone();
            if let Ok(parsed) = digits.parse::<u32>() {
                let clamped = parsed.clamp(TITLE_FONT_SIZE_MIN, TITLE_FONT_SIZE_MAX);
                state.title_font_size = clamped;
                let preset = state.caption_preset;
                let pos = state.title_position;
                return Task::perform(
                    save_style_settings(preset, clamped, pos),
                    Message::SettingsSaved,
                );
            }
            Task::none()
        }
        Message::CommitTitleFontSizeInput => {
            let px = state.title_px();
            state.title_font_size = px;
            state.title_font_size_input = px.to_string();
            Task::none()
        }
        Message::SelectTitlePosition(pos) => {
            state.title_position = pos;
            let preset = state.caption_preset;
            let px = state.title_px();
            state.status = format!("Posición del título: {}.", pos.label());
            Task::perform(save_style_settings(preset, px, pos), Message::SettingsSaved)
        }
        Message::AnimationTick(now) => {
            if let Some((from, to, start)) = state.use_chatgpt_anim {
                let elapsed = now.saturating_duration_since(start).as_secs_f32();
                let raw = (elapsed / SWITCH_ANIM_SECS).clamp(0.0, 1.0);
                let eased = ease_out_cubic(raw);
                state.use_chatgpt_progress = from + (to - from) * eased;
                if raw >= 1.0 {
                    state.use_chatgpt_progress = to;
                    state.use_chatgpt_anim = None;
                }
            }
            if state.is_animating() {
                let dt = state
                    .spinner_last_tick
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f32().min(0.1))
                    .unwrap_or(1.0 / 60.0);
                // 360° cada 0.9 s (igual al `spin .9s linear infinite` del canvas).
                state.spinner_deg = (state.spinner_deg + dt * 400.0).rem_euclid(360.0);
                state.spinner_last_tick = Some(now);
            } else {
                state.spinner_last_tick = None;
            }
            Task::none()
        }
        Message::StartEditKey => {
            state.editing_key = true;
            state.key_error = None;
            Task::none()
        }
        Message::CancelEditKey => {
            state.editing_key = false;
            state.key_error = None;
            state.key_input.clear();
            Task::none()
        }
        Message::OpenSettings => {
            state.settings_open = true;
            Task::none()
        }
        Message::CloseSettings => {
            if state.setup_complete() {
                state.settings_open = false;
                state.editing_key = false;
                state.key_error = None;
                state.key_input.clear();
            }
            Task::none()
        }
        Message::ToggleDebugConsole => {
            state.debug_console_open = !state.debug_console_open;
            state.debug_logs_copied = false;
            Task::none()
        }
        Message::CloseDebugConsole => {
            state.debug_console_open = false;
            state.debug_logs_copied = false;
            Task::none()
        }
        Message::CopyDebugLogs => {
            state.debug_logs_copied = true;
            iced::clipboard::write(log::export_text())
        }
        Message::ClearDebugLogs => {
            log::clear_memory();
            state.debug_logs_copied = false;
            Task::none()
        }
        Message::OpenLogsFolder => {
            let dir = paths::data_dir();
            let _ = paths::ensure_dir(&dir);
            state.status = format!("Abriendo {}…", dir.display());
            Task::perform(open_dir(dir), Message::FolderOpened)
        }
        Message::Navigate(step) => {
            if state.step_enabled(step) {
                stop_preview(state);
                state.step_override = (step != state.natural_step()).then_some(step);
            }
            Task::none()
        }
        Message::OpenClipsFolder => {
            let dir = paths::clips_dir();
            state.status = format!("Abriendo {}…", dir.display());
            Task::perform(open_dir(dir), Message::FolderOpened)
        }
        Message::FolderOpened(result) => {
            state.status = match result {
                Ok(()) => format!("Carpeta abierta: {}", output_dir()),
                Err(err) => format!("No se pudo abrir la carpeta: {err}"),
            };
            Task::none()
        }
        Message::Reset => {
            reset_analysis(state);
            state.source = None;
            state.source_error = None;
            state.candidates_error = None;
            state.render_error = None;
            state.step_override = None;
            state.source_input.clear();
            state.job_status = None;
            state.progress = None;
            state.clips.clear();
            state.status.clear();
            apply_readiness(state);
            Task::none()
        }
    }
}

/// Borra todo lo que depende de la fuente elegida.
fn reset_analysis(state: &mut State) {
    state.prepare_task = None;
    state.prepared = None;
    state.candidates_error = None;
    state.render_error = None;
    state.render_queue.clear();
    reset_candidates(state);
    state.clips.clear();
    if matches!(
        state.screen,
        Screen::SourceReady | Screen::Candidates | Screen::Working | Screen::Done
    ) {
        state.screen = Screen::Ready;
    }
}

fn reset_candidates(state: &mut State) {
    stop_preview(state);
    state.style_editor_open = false;
    state.style_preview_frame = None;
    state.copied_candidate = None;
    state.editing_candidate_title = None;
    state.candidate_title_input.clear();
    state.candidates.clear();
    state.progress = None;
}

fn commit_candidate_title_edit(state: &mut State) {
    let Some(index) = state.editing_candidate_title.take() else {
        return;
    };
    let trimmed = state.candidate_title_input.trim().to_string();
    state.candidate_title_input.clear();
    if let Some(candidate) = state.candidates.get_mut(index) {
        candidate.segment.title = trimmed.clone();
    }
    if let Some(prepared) = &mut state.prepared
        && let Some(seg) = prepared.candidates.get_mut(index)
    {
        seg.title = trimmed;
    }
}

fn stop_preview(state: &mut State) {
    if let Some(idx) = state.playing_candidate.take()
        && let Some(candidate) = state.candidates.get_mut(idx)
    {
        candidate.live_frame = None;
    }
    state.preview_task = None;
}

/// Une todas las palabras del transcript que caen dentro de `segment`.
///
/// Usa exactamente la misma condición ([`crate::subtitle::word_in_segment`])
/// que `subtitle::build_cues`, por lo que devuelve el texto exacto del futuro
/// clip a renderizar con subtítulos.
pub fn segment_transcript(words: &[Word], segment: &Segment) -> String {
    words
        .iter()
        .filter(|w| crate::subtitle::word_in_segment(w, segment.start_ms, segment.end_ms))
        .map(|w| w.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn selection_status(state: &State) -> String {
    format!(
        "{} de {} candidatos seleccionados.",
        state.selected_count(),
        state.candidates.len()
    )
}

/// Recalcula pantalla y mensaje según los requisitos. Un solo lugar decide
/// "¿puedo trabajar?", así no hay dos verdades que se desincronicen.
fn apply_readiness(state: &mut State) {
    if matches!(
        state.screen,
        Screen::SourceReady
            | Screen::FindingCandidates
            | Screen::Candidates
            | Screen::Working
            | Screen::Done
    ) {
        return;
    }
    state.screen = if state.setup_complete() {
        Screen::Ready
    } else {
        Screen::Setup
    };
}

/// Lee la key guardada. El keychain es bloqueante: va a un hilo aparte.
///
/// Devuelve el valor para que la UI lo conserve en memoria y no tenga que
/// volver a leerlo (cada lectura puede pedir la contraseña del llavero).
pub async fn read_key() -> Option<String> {
    tokio::task::spawn_blocking(|| config::get_assemblyai_key().ok().flatten())
        .await
        .ok()
        .flatten()
}

/// Lee la sesión de ChatGPT guardada (sin exponer tokens a la UI).
pub async fn read_chatgpt() -> Option<chatgpt::Session> {
    tokio::task::spawn_blocking(chatgpt::load_session)
        .await
        .ok()
        .flatten()
}

/// Lee las preferencias no sensibles del usuario desde disco.
pub async fn read_settings() -> config::Settings {
    tokio::task::spawn_blocking(config::load_settings)
        .await
        .unwrap_or_default()
}

/// Persiste el rango de duración elegido en `settings.json`.
pub async fn save_reel_duration(duration: ReelDuration) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut settings = config::load_settings();
        settings.reel_duration = duration;
        config::save_settings(&settings).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("la operación se cortó: {err}"))?
}

/// Persiste el estilo de subtítulos, el tamaño y la posición del título en `settings.json`.
pub async fn save_style_settings(
    preset: CaptionPreset,
    title_font_size: u32,
    title_position: TitlePosition,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut settings = config::load_settings();
        settings.caption_preset = preset;
        settings.title_font_size = title_font_size;
        settings.title_position = title_position;
        config::save_settings(&settings).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| format!("la operación se cortó: {err}"))?
}

/// Corre el flujo de "Sign in with ChatGPT".
pub async fn sign_in_chatgpt() -> Result<chatgpt::Session, String> {
    chatgpt::sign_in().await.map_err(|err| format!("{err:#}"))
}

/// Borra la sesión de ChatGPT del almacén configurado.
pub async fn disconnect_chatgpt() -> Result<(), String> {
    tokio::task::spawn_blocking(|| config::delete_chatgpt_session().map_err(|err| err.to_string()))
        .await
        .map_err(|err| format!("la operación se cortó: {err}"))?
}

/// Guarda la key en el almacén configurado, desde un hilo de bloqueo.
pub async fn save_key_async(value: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let store = config::secret_store();
        match save_key(&*store, &value) {
            Message::KeySaved(result) => result,
            _ => Err("resultado inesperado al guardar la key".to_string()),
        }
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

/// Abre el explorador de archivos nativo del SO.
pub async fn pick_source_file() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .add_filter("Video", &["mp4", "mov", "mkv", "webm", "m4v", "avi"])
        .pick_file()
        .await
        .map(|file| file.path().display().to_string())
}

/// Chequeo de ffmpeg en background.
pub async fn check_ffmpeg() -> FfmpegState {
    tokio::task::spawn_blocking(|| {
        let report = ffmpeg::doctor();
        match (report.resolved, report.capabilities, report.error) {
            (Some(resolved), Some(caps), _) if caps.is_ready() => {
                log::info(format!(
                    "[ffmpeg] listo: {} (encoder={})",
                    resolved.program().display(),
                    caps.preferred_encoder().as_str()
                ));
                FfmpegState::Ready {
                    path: resolved.program().display().to_string(),
                }
            }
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

/// Etapa de la pipeline → estado del job (el que muestra la UI).
fn job_status_for(progress: Progress) -> JobStatus {
    match progress {
        Progress::Transcribing | Progress::TranscribingStep(_) => JobStatus::Transcribing,
        Progress::Selecting => JobStatus::Selecting,
        Progress::Rendering { .. } => JobStatus::Rendering,
        Progress::Finished { .. } => JobStatus::Completed,
    }
}

/// Progreso de 0 a 1 para la barra.
pub fn progress_fraction(progress: Option<Progress>) -> f32 {
    match progress {
        None => 0.0,
        Some(Progress::Transcribing) => 0.05,
        Some(Progress::TranscribingStep(TranscribeStep::ExtractingAudio)) => 0.06,
        Some(Progress::TranscribingStep(TranscribeStep::Uploading { .. })) => 0.09,
        Some(Progress::TranscribingStep(TranscribeStep::Submitting)) => 0.11,
        Some(Progress::TranscribingStep(TranscribeStep::Polling { queued: true, .. })) => 0.12,
        Some(Progress::TranscribingStep(TranscribeStep::Polling { queued: false, .. })) => 0.14,
        Some(Progress::Selecting) => 0.15,
        Some(Progress::Rendering { done, total }) => {
            if total == 0 {
                0.2
            } else {
                let fraction = (done as f32 / total as f32).clamp(0.0, 1.0);
                0.2 + 0.8 * fraction
            }
        }
        Some(Progress::Finished { .. }) => 1.0,
    }
}

fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// Fase 1: transcribe y propone candidatos con la selección configurada.
#[allow(clippy::too_many_arguments)]
pub async fn run_prepare(
    source: PathBuf,
    ffmpeg: PathBuf,
    use_chatgpt: bool,
    reel_duration: ReelDuration,
    key: Option<String>,
    session: Option<chatgpt::Session>,
    progress: iced::futures::channel::mpsc::UnboundedSender<Progress>,
) -> Result<Prepared, String> {
    let key = key.ok_or_else(|| "falta la key de AssemblyAI".to_string())?;

    let transcriber = AssemblyAi::new(key, ffmpeg.clone());
    let mut pipeline = Pipeline::new(Box::new(transcriber), ffmpeg);
    pipeline.reel_duration = reel_duration;
    pipeline.cache_dir = Some(paths::transcript_cache_dir());

    if use_chatgpt {
        let session = session.ok_or_else(|| "conectá tu cuenta de ChatGPT primero".to_string())?;
        pipeline.selection = Selection::ChatGpt { session };
    }

    pipeline
        .prepare(&source, move |step| {
            // Si la UI se cerró, el canal está cortado: no es un error del job.
            let _ = progress.unbounded_send(step);
        })
        .await
        .map_err(|err| format!("{err:#}"))
}

/// Fase 2: renderiza los candidatos elegidos en una carpeta nueva.
pub async fn run_render(
    source: PathBuf,
    ffmpeg: PathBuf,
    prepared: Prepared,
    chosen: Vec<Segment>,
    style: CaptionStyle,
    progress: iced::futures::channel::mpsc::UnboundedSender<Progress>,
) -> Result<RunMetadata, String> {
    let out_dir = paths::run_dir(unix_now_secs());
    let selector = prepared.selector.clone();
    pipeline::render_selected(
        &ffmpeg,
        &style,
        &source,
        &out_dir,
        &prepared,
        &chosen,
        selector,
        move |step| {
            let _ = progress.unbounded_send(step);
        },
    )
    .await
    // `{:#}` incluye la cadena de contextos de anyhow, que es lo que necesita
    // ver el usuario.
    .map_err(|err| format!("{err:#}"))
}

/// Abre una carpeta en el explorador del SO.
pub async fn open_dir(dir: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let status = std::process::Command::new(open_command())
            .arg(&dir)
            .status()
            .map_err(|err| format!("no se pudo ejecutar {}: {err}", open_command()))?;
        // En Windows `explorer.exe <carpeta>` devuelve código de salida 1 aun
        // cuando abre la ventana bien (delega en la instancia activa del shell).
        if status.success() || cfg!(windows) {
            Ok(())
        } else {
            Err(format!("el abridor terminó con {status}"))
        }
    })
    .await
    .map_err(|err| format!("la operación se cortó: {err}"))?
}

#[cfg(target_os = "macos")]
fn open_command() -> &'static str {
    "open"
}

#[cfg(target_os = "windows")]
fn open_command() -> &'static str {
    "explorer"
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_command() -> &'static str {
    "xdg-open"
}

/// Extrae en segundo plano un frame miniatura vertical 9:16 (`PREVIEW_W × PREVIEW_H`
/// RGBA, sin subtítulos, centrado en la cara detectada o en el cuadro) para cada
/// candidato y lo envía a la UI a medida que sale.
async fn extract_candidate_posters(
    ffmpeg: PathBuf,
    source: SourceInfo,
    segments: Vec<Segment>,
    sender: iced::futures::channel::mpsc::UnboundedSender<Message>,
) {
    for (index, segment) in segments.into_iter().enumerate() {
        let ffmpeg = ffmpeg.clone();
        let source_path = source.path.clone();
        let src_w = source.width;
        let src_h = source.height;
        let dur_ms = segment.end_ms.saturating_sub(segment.start_ms);
        let probe_ms = segment.start_ms + (dur_ms / 4).min(1_500);
        let extracted = tokio::task::spawn_blocking(move || {
            extract_poster_rgba(&ffmpeg, &source_path, src_w, src_h, probe_ms)
        })
        .await
        .ok()
        .flatten();
        if let Some((rgba, crop)) = extracted {
            let handle = iced::widget::image::Handle::from_rgba(PREVIEW_W, PREVIEW_H, rgba);
            if sender
                .unbounded_send(Message::CandidatePoster(index, handle, crop))
                .is_err()
            {
                break;
            }
        }
    }
}

async fn extract_style_preview(
    ffmpeg: PathBuf,
    source: PathBuf,
    at_ms: u64,
    crop: render::CropRect,
) -> Option<iced::widget::image::Handle> {
    tokio::task::spawn_blocking(move || {
        let vf = format!(
            "{},scale={STYLE_PREVIEW_IMG_W}:{STYLE_PREVIEW_IMG_H}:force_original_aspect_ratio=increase,\
             crop={STYLE_PREVIEW_IMG_W}:{STYLE_PREVIEW_IMG_H}",
            crop.filter()
        );
        let expected = (STYLE_PREVIEW_IMG_W as usize) * (STYLE_PREVIEW_IMG_H as usize) * 4;
        let mut cmd = std::process::Command::new(&ffmpeg);
        cmd.args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &format!("{:.3}", at_ms as f64 / 1000.0),
            "-i",
        ])
        .arg(&source)
        .stdin( std::process::Stdio::null() )
        .args([
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output().ok()?;
        if out.status.success() && out.stdout.len() >= expected {
            Some(iced::widget::image::Handle::from_rgba(
                STYLE_PREVIEW_IMG_W,
                STYLE_PREVIEW_IMG_H,
                out.stdout[..expected].to_vec(),
            ))
        } else {
            None
        }
    })
    .await
    .ok()
    .flatten()
}

fn extract_poster_rgba(
    ffmpeg: &Path,
    source: &Path,
    src_w: u32,
    src_h: u32,
    at_ms: u64,
) -> Option<(Vec<u8>, render::CropRect)> {
    let scale =
        (PREVIEW_W as f64 / src_w.max(1) as f64).max(PREVIEW_H as f64 / src_h.max(1) as f64);
    let frame_w = render::even_size((src_w as f64 * scale).round() as u32).max(PREVIEW_W);
    let frame_h = render::even_size((src_h as f64 * scale).round() as u32).max(PREVIEW_H);
    let expected = (frame_w as usize) * (frame_h as usize) * 3;
    let vf = format!("scale={frame_w}:{frame_h}");
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-ss",
        &format!("{:.3}", at_ms as f64 / 1000.0),
        "-i",
    ])
    .arg(source)
    .stdin(std::process::Stdio::null())
    .args([
        "-frames:v",
        "1",
        "-vf",
        &vf,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    if out.status.success() && out.stdout.len() >= expected {
        Some(crop_poster_frame(
            &out.stdout[..expected],
            frame_w,
            frame_h,
            src_w,
            src_h,
        ))
    } else {
        None
    }
}

/// Recorta una miniatura vertical 9:16 (`PREVIEW_W × PREVIEW_H` RGBA) a partir
/// de un frame `rgb24` escalado (`frame_w × frame_h`), centrando el recorte en
/// la cara dominante detectada por YuNet (o en el centro del cuadro si no hay).
fn crop_poster_frame(
    rgb24: &[u8],
    frame_w: u32,
    frame_h: u32,
    src_w: u32,
    src_h: u32,
) -> (Vec<u8>, render::CropRect) {
    let face_x = crate::face::detect_faces(rgb24, frame_w, frame_h)
        .ok()
        .and_then(|faces| crate::face::dominant_face_x(&faces, None, frame_w));

    let (crop, x0) = if let Some(fx) = face_x {
        let src_cx = fx * (src_w as f64 / frame_w.max(1) as f64);
        let crop = render::crop_around_x(src_w, src_h, src_cx);
        let desired_x = fx.round() as i64 - (PREVIEW_W as i64 / 2);
        let max_x = frame_w.saturating_sub(PREVIEW_W) as i64;
        (crop, desired_x.clamp(0, max_x) as usize)
    } else {
        let crop = render::centered_crop(src_w, src_h);
        (crop, (frame_w.saturating_sub(PREVIEW_W) / 2) as usize)
    };
    let y0 = (frame_h.saturating_sub(PREVIEW_H) / 2) as usize;

    let mut rgba = Vec::with_capacity((PREVIEW_W as usize) * (PREVIEW_H as usize) * 4);
    let stride = (frame_w as usize) * 3;
    for row in 0..(PREVIEW_H as usize) {
        let row_start = (y0 + row) * stride + x0 * 3;
        for col in 0..(PREVIEW_W as usize) {
            let px = row_start + col * 3;
            rgba.extend_from_slice(&[rgb24[px], rgb24[px + 1], rgb24[px + 2], 255]);
        }
    }
    (rgba, crop)
}

/// Reproduce un segmento crudo en formato vertical 9:16 (sin subtítulos) dentro
/// del cuadro de preview: extrae el audio exacto `[start_ms, end_ms]` con
/// `ffmpeg` (seek exacto a nivel de muestra, sin correrse al keyframe anterior)
/// y streamea frames RGBA a 12 fps sincronizados con el reloj de reproducción.
///
/// Tanto el proceso de video como el de audio usan `kill_on_drop(true)`, así al
/// abortar la `Task` (pausa, cambio de candidato o inicio de render) ambos
/// procesos se cierran al instante.
async fn stream_candidate_preview(
    ffmpeg: PathBuf,
    source: PathBuf,
    segment: Segment,
    crop: render::CropRect,
    index: usize,
    sender: iced::futures::channel::mpsc::UnboundedSender<Message>,
) {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;

    let start_secs = segment.start_ms as f64 / 1000.0;
    let dur_secs = segment.end_ms.saturating_sub(segment.start_ms).max(500) as f64 / 1000.0;

    let vf = format!(
        "fps={PREVIEW_FPS},{},scale={PREVIEW_W}:{PREVIEW_H}:force_original_aspect_ratio=increase,\
         crop={PREVIEW_W}:{PREVIEW_H}",
        crop.filter()
    );
    // Sin `-re` en la entrada: con `-re` ffmpeg decodificaba a 1x los segundos
    // descartados entre el keyframe anterior y `start_secs`, congelando el inicio.
    // Además `-ss` va antes de `-i` y `-t` después de `-i` (igual que `render_args`)
    // para que el corte coincida exactamente con `[start_ms, end_ms]`.
    let mut cmd = tokio::process::Command::new(&ffmpeg);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-ss",
        &format!("{start_secs:.3}"),
        "-i",
    ])
    .arg(&source)
    .args([
        "-t",
        &format!("{dur_secs:.3}"),
        "-vf",
        &vf,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    let Ok(mut child) = cmd.spawn() else {
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        return;
    };

    let frame_bytes = (PREVIEW_W as usize) * (PREVIEW_H as usize) * 4;
    let mut buf = vec![0u8; frame_bytes];

    // Extraemos el WAV exacto en paralelo con el seek al primer frame de video,
    // para que audio y video arranquen juntos en `segment.start_ms`.
    let (wav_ready, first_frame) = tokio::join!(
        extract_preview_wav(&ffmpeg, &source, start_secs, dur_secs),
        stdout.read_exact(&mut buf)
    );
    if first_frame.is_err() {
        return;
    }

    let mut audio_guard = wav_ready.and_then(|(temp, wav)| play_preview_wav(&ffmpeg, temp, &wav));
    let start_instant = tokio::time::Instant::now();

    let first_handle = iced::widget::image::Handle::from_rgba(PREVIEW_W, PREVIEW_H, buf.clone());
    if sender
        .unbounded_send(Message::PreviewFrame(index, first_handle))
        .is_err()
    {
        return;
    }

    let mut frame_idx = 1u64;
    while stdout.read_exact(&mut buf).await.is_ok() {
        let target =
            start_instant + std::time::Duration::from_secs_f64(frame_idx as f64 / PREVIEW_FPS);
        tokio::time::sleep_until(target).await;
        let handle = iced::widget::image::Handle::from_rgba(PREVIEW_W, PREVIEW_H, buf.clone());
        if sender
            .unbounded_send(Message::PreviewFrame(index, handle))
            .is_err()
        {
            return;
        }
        frame_idx += 1;
    }
    let _ = child.wait().await;
    if let Some(guard) = &mut audio_guard {
        let _ = guard._child.wait().await;
    }
}

struct PreviewAudioGuard {
    _temp: tempfile::TempDir,
    _child: tokio::process::Child,
}

/// Extrae con `ffmpeg` un WAV temporal con el audio exacto de `[start_secs, start_secs + dur_secs]`.
///
/// Pasar el MP4 directo a `ffplay -ss` hacía seek al keyframe de video anterior
/// (hasta ~5 s antes de `start_ms`), reproduciendo frases fuera de la transcripción
/// del candidato. Al transcodificar a PCM WAV con `-ss` antes de `-i` y `-t`
/// después de `-i`, `ffmpeg` descarta las muestras previas al milisegundo exacto.
async fn extract_preview_wav(
    ffmpeg: &Path,
    source: &Path,
    start_secs: f64,
    dur_secs: f64,
) -> Option<(tempfile::TempDir, PathBuf)> {
    use std::process::Stdio;

    let temp = tempfile::tempdir().ok()?;
    let wav = temp.path().join("preview.wav");
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-ss",
        &format!("{start_secs:.3}"),
        "-i",
    ])
    .arg(source)
    .args([
        "-t",
        &format!("{dur_secs:.3}"),
        "-vn",
        "-ac",
        "1",
        "-ar",
        "22050",
    ])
    .arg(&wav)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd.status().await.ok()?;
    status.success().then_some((temp, wav))
}

fn play_preview_wav(
    ffmpeg: &Path,
    temp: tempfile::TempDir,
    wav: &Path,
) -> Option<PreviewAudioGuard> {
    use std::process::Stdio;

    // 1. En macOS `afplay` es nativo del sistema y reproduce el WAV al instante.
    #[cfg(target_os = "macos")]
    {
        if let Ok(child) = tokio::process::Command::new("afplay")
            .arg(wav)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        {
            return Some(PreviewAudioGuard {
                _temp: temp,
                _child: child,
            });
        }
    }

    // 2. En Windows/Linux (o fallback en macOS): `ffplay` sobre el WAV ya recortado.
    let ffplay_sibling = ffmpeg
        .parent()
        .map(|dir| dir.join(paths::exe_name("ffplay")))
        .filter(|p| p.is_file());
    let ffplay_bin = ffplay_sibling.unwrap_or_else(|| PathBuf::from(paths::exe_name("ffplay")));
    let mut ffplay_cmd = tokio::process::Command::new(&ffplay_bin);
    ffplay_cmd
        .args(["-nodisp", "-autoexit", "-loglevel", "quiet", "-i"])
        .arg(wav)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        ffplay_cmd.creation_flags(0x0800_0000);
    }
    let child = ffplay_cmd.spawn().ok()?;
    Some(PreviewAudioGuard {
        _temp: temp,
        _child: child,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Word;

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
            assemblyai_key: Some(ApiKey::new("sk-test")),
            ..State::default()
        }
    }

    /// Sesión ficticia para los tests: nunca toca el keychain.
    fn chatgpt_session() -> chatgpt::Session {
        chatgpt::Session {
            email: Some("ana@example.com".into()),
            subject: "sub-1".into(),
            client_id: "client-1".into(),
            ext_agent_host_id: "urn:uuid:host".into(),
            id_token: "id".into(),
            access_token: "access".into(),
            refresh_token: "refresh".into(),
            token_type: "Bearer".into(),
            expires_at_unix: 9_999_999_999,
            scopes: vec!["openid".into()],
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

    fn segment(start: u64, end: u64, title: &str) -> Segment {
        Segment {
            start_ms: start,
            end_ms: end,
            title: title.into(),
            reason: "test".into(),
        }
    }

    fn prepared() -> Prepared {
        Prepared {
            source_duration_secs: 600.0,
            transcript: vec![Word {
                text: "hola".into(),
                start_ms: 0,
                end_ms: 500,
            }],
            candidates: vec![segment(0, 30_000, "Uno"), segment(40_000, 70_000, "Dos")],
            selector: "heuristic".into(),
            model: None,
            session: None,
        }
    }

    fn state_with_candidates() -> State {
        let mut state = ready_state();
        state.source = Some(source_info());
        state.screen = Screen::Candidates;
        state.prepared = Some(prepared());
        state.candidates = prepared()
            .candidates
            .into_iter()
            .map(|segment| Candidate {
                segment,
                selected: true,
                crop: None,
                poster: None,
                live_frame: None,
            })
            .collect();
        state
    }

    fn run_metadata() -> RunMetadata {
        RunMetadata {
            schema_version: crate::pipeline::METADATA_SCHEMA,
            source: "/tmp/video.mp4".into(),
            created_at_unix: 1_760_000_000,
            selector: "heuristic".into(),
            model: None,
            source_duration_secs: 600.0,
            candidates: prepared().candidates,
            clips: vec![Clip {
                path: "/tmp/clips/run-1/01-uno.mp4".into(),
                start_ms: 0,
                end_ms: 30_000,
                title: "Uno".into(),
                duration_secs: 30.0,
            }],
            transcript: Vec::new(),
        }
    }

    #[test]
    fn boot_starts_the_initial_checks() {
        // Regresión: sin `boot`, la UI quedaba en "ffmpeg sin verificar".
        let (state, _task) = boot();
        assert_eq!(state.ffmpeg, FfmpegState::Checking);
        assert_eq!(state.screen, Screen::Setup);
    }

    #[test]
    fn fresh_state_is_setup_and_blocked() {
        let state = State::default();
        assert_eq!(state.screen, Screen::Setup);
        assert!(!state.setup_complete());
        assert!(!state.can_generate());
        assert!(!state.can_find_candidates());
        assert_eq!(state.blockers().len(), 2);
    }

    #[test]
    fn a_ready_state_cannot_find_candidates_without_a_source() {
        let state = ready_state();
        assert!(state.setup_complete());
        assert!(!state.can_find_candidates(), "falta elegir video");
    }

    #[test]
    fn source_analysis_moves_to_source_ready() {
        let mut state = ready_state();
        send(&mut state, Message::SourceChanged("/tmp/v.mp4".into()));
        send(&mut state, Message::Analyze);
        assert_eq!(state.screen, Screen::Analyzing);

        send(&mut state, Message::SourceAnalyzed(Ok(source_info())));
        assert_eq!(state.screen, Screen::SourceReady);
        assert!(state.can_find_candidates());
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
    fn changing_source_invalidates_analysis_and_candidates() {
        let mut state = state_with_candidates();
        send(&mut state, Message::SourceChanged("/b.mp4".into()));
        assert!(state.source.is_none());
        assert!(state.prepared.is_none());
        assert!(state.candidates.is_empty());
        assert_eq!(state.screen, Screen::Ready);
    }

    #[test]
    fn picking_a_file_fills_the_path_without_analyzing() {
        let mut state = ready_state();
        send(
            &mut state,
            Message::SourcePicked(Some("/tmp/podcast.mp4".into())),
        );
        assert_eq!(state.source_input, "/tmp/podcast.mp4");
        assert!(state.source.is_none());
        assert_eq!(state.screen, Screen::Ready);
        assert!(state.status.contains("Analizar"));
    }

    #[test]
    fn cancelling_the_picker_changes_nothing() {
        let mut state = ready_state();
        state.source_input = "/ya/estaba.mp4".into();
        send(&mut state, Message::SourcePicked(None));
        assert_eq!(state.source_input, "/ya/estaba.mp4");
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
        assert!(state.blockers().iter().any(|b| b.contains("libass")));
    }

    #[test]
    fn boot_is_effectful_and_ready_arrives_with_the_results() {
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

        send(&mut state, Message::KeyRefreshed(Some("sk-test".into())));
        send(
            &mut state,
            Message::FfmpegChecked(Box::new(FfmpegState::Ready {
                path: "/usr/bin/ffmpeg".into(),
            })),
        );
        assert_eq!(state.screen, Screen::Ready);
        assert!(state.readiness_line().contains("Elegí un video"));
    }

    #[test]
    fn readiness_needs_both_key_and_ffmpeg() {
        let mut state = State::default();
        send(&mut state, Message::KeyRefreshed(Some("sk-test".into())));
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
        assert!(state.key_input.is_empty());
        assert_eq!(
            store.get(SecretId::AssemblyAi).unwrap().as_deref(),
            Some("sk-123")
        );
    }

    #[test]
    fn find_candidates_is_rejected_without_prerequisites() {
        let mut state = State::default();
        send(&mut state, Message::FindCandidates);
        assert_eq!(state.screen, Screen::Setup);
        assert!(state.status.contains("falta configuración"));
    }

    #[test]
    fn candidates_ready_selects_every_candidate_and_shows_the_screen() {
        let mut state = ready_state();
        state.screen = Screen::FindingCandidates;
        send(&mut state, Message::CandidatesReady(Ok(prepared())));

        assert_eq!(state.screen, Screen::Candidates);
        assert_eq!(state.candidates.len(), 2);
        assert_eq!(state.selected_count(), 2, "arrancan todos elegidos");
        assert!(state.can_generate());
        assert!(state.status.contains("2 candidato"));
    }

    #[test]
    fn candidates_status_mentions_the_chatgpt_model() {
        let mut state = ready_state();
        state.screen = Screen::FindingCandidates;
        let mut prepared = prepared();
        prepared.model = Some("gpt-6.2-sol".into());
        send(&mut state, Message::CandidatesReady(Ok(prepared)));
        assert!(state.status.contains("gpt-6.2-sol"), "{}", state.status);
        assert_eq!(
            state.prepared.as_ref().unwrap().model.as_deref(),
            Some("gpt-6.2-sol")
        );
    }

    #[test]
    fn candidates_error_returns_to_source_ready() {
        let mut state = ready_state();
        state.source = Some(source_info());
        state.screen = Screen::FindingCandidates;
        send(
            &mut state,
            Message::CandidatesReady(Err("ChatGPT sin cuota".into())),
        );
        assert_eq!(state.screen, Screen::SourceReady);
        assert!(state.status.contains("ChatGPT"));
        assert!(state.prepared.is_none());
    }

    #[test]
    fn toggling_candidates_updates_the_selection() {
        let mut state = state_with_candidates();
        send(&mut state, Message::ToggleCandidate(0));
        assert_eq!(state.selected_count(), 1);
        assert!(state.status.contains("1 de 2"));
        send(&mut state, Message::ToggleCandidate(1));
        assert_eq!(state.selected_count(), 0);
        assert!(!state.can_generate(), "sin selección no se puede generar");
    }

    #[test]
    fn copy_candidate_transcript_filters_words_in_segment_range() {
        let words = vec![
            Word {
                text: "afuera".into(),
                start_ms: 0,
                end_ms: 900,
            },
            Word {
                text: "Hola".into(),
                start_ms: 1_000,
                end_ms: 1_400,
            },
            Word {
                text: "mundo.".into(),
                start_ms: 1_500,
                end_ms: 2_000,
            },
            Word {
                text: "después".into(),
                start_ms: 3_000,
                end_ms: 3_500,
            },
        ];
        let seg = segment(1_000, 2_500, "Saludo");
        assert_eq!(segment_transcript(&words, &seg), "Hola mundo.");

        let mut state = state_with_candidates();
        send(&mut state, Message::CopyCandidateTranscript(0));
        assert_eq!(state.copied_candidate, Some(0));
        assert!(state.status.contains("Transcripción copiada"));
    }

    #[test]
    fn select_all_and_none_are_idempotent() {
        let mut state = state_with_candidates();
        send(&mut state, Message::SelectNoneCandidates);
        assert_eq!(state.selected_count(), 0);
        send(&mut state, Message::SelectNoneCandidates);
        assert_eq!(state.selected_count(), 0);
        send(&mut state, Message::SelectAllCandidates);
        assert_eq!(state.selected_count(), 2);
    }

    #[test]
    fn generate_only_renders_the_selected_candidates() {
        let mut state = state_with_candidates();
        send(&mut state, Message::ToggleCandidate(1));
        send(&mut state, Message::Generate);

        assert_eq!(state.screen, Screen::Working);
        assert_eq!(
            state.progress,
            Some(Progress::Rendering { done: 0, total: 1 }),
            "solo el candidato que quedó tildado"
        );
    }

    #[test]
    fn generate_without_selection_is_rejected() {
        let mut state = state_with_candidates();
        send(&mut state, Message::SelectNoneCandidates);
        send(&mut state, Message::Generate);
        assert_eq!(state.screen, Screen::Candidates);
        assert!(state.status.contains("al menos un candidato"));
    }

    #[test]
    fn render_success_moves_to_done_with_the_clips() {
        let mut state = state_with_candidates();
        send(&mut state, Message::RenderDone(Ok(run_metadata())));

        assert_eq!(state.screen, Screen::Done);
        assert_eq!(state.clips.len(), 1);
        assert_eq!(state.clips[0].title, "Uno");
        assert_eq!(state.job_status, Some(JobStatus::Completed));
        assert!(state.status.contains("1 clip"));
    }

    #[test]
    fn render_failure_returns_to_the_candidate_list() {
        let mut state = state_with_candidates();
        state.screen = Screen::Working;
        send(&mut state, Message::RenderDone(Err("ffmpeg falló".into())));
        assert_eq!(state.screen, Screen::Candidates);
        assert!(state.status.contains("ffmpeg"));
        assert!(
            state.prepared.is_some(),
            "se puede reintentar sin transcribir"
        );
        assert!(matches!(state.job_status, Some(JobStatus::Failed(_))));
    }

    #[test]
    fn back_to_candidates_keeps_the_transcript() {
        let mut state = state_with_candidates();
        state.screen = Screen::Done;
        send(&mut state, Message::BackToCandidates);
        assert_eq!(state.screen, Screen::Candidates);
        assert!(state.prepared.is_some());
    }

    #[test]
    fn late_progress_does_not_overwrite_a_finished_run() {
        let mut state = state_with_candidates();
        send(&mut state, Message::RenderDone(Ok(run_metadata())));
        send(
            &mut state,
            Message::PipelineProgress(Progress::Rendering { done: 1, total: 1 }),
        );
        assert_eq!(state.screen, Screen::Done);
        assert!(state.status.contains("1 clip"));
    }

    #[test]
    fn progress_fraction_is_monotonic_across_steps() {
        assert_eq!(progress_fraction(None), 0.0);
        assert!(progress_fraction(Some(Progress::Transcribing)) > 0.0);
        assert!(
            progress_fraction(Some(Progress::Selecting))
                > progress_fraction(Some(Progress::Transcribing))
        );
        let half = progress_fraction(Some(Progress::Rendering { done: 1, total: 2 }));
        assert!((half - 0.6).abs() < 1e-6, "{half}");
        assert_eq!(
            progress_fraction(Some(Progress::Rendering { done: 5, total: 5 })),
            1.0
        );
        assert_eq!(
            progress_fraction(Some(Progress::Finished { clips: 3 })),
            1.0
        );
    }

    #[test]
    fn progress_messages_drive_status_and_job_status() {
        let mut state = state_with_candidates();
        state.screen = Screen::Working;
        send(
            &mut state,
            Message::PipelineProgress(Progress::Rendering { done: 2, total: 3 }),
        );
        assert_eq!(state.job_status, Some(JobStatus::Rendering));
        assert_eq!(state.status, "Renderizando clip 2 de 3…");
    }

    #[test]
    fn api_key_debug_never_prints_the_secret() {
        let key = ApiKey::new("sk-super-secreta");
        let printed = format!("{key:?}");
        assert!(!printed.contains("sk-super"), "filtró la key: {printed}");
        assert_eq!(key.expose(), "sk-super-secreta");
    }

    #[test]
    fn chatgpt_refresh_sets_the_account_and_enables_its_use() {
        let mut state = ready_state();
        send(
            &mut state,
            Message::ChatGptRefreshed(Some(chatgpt_session())),
        );
        assert!(state.chatgpt.is_some());
        assert!(state.use_chatgpt);
        assert!(state.chatgpt_session.is_some());

        send(&mut state, Message::ToggleUseChatGpt(false));
        assert!(!state.use_chatgpt);

        send(&mut state, Message::ChatGptRefreshed(None));
        assert!(state.chatgpt.is_none());
        assert!(!state.use_chatgpt);
        assert!(state.chatgpt_session.is_none());
    }

    #[test]
    fn chatgpt_sign_in_success_and_failure_are_reported() {
        let mut state = ready_state();
        send(&mut state, Message::SignInChatGpt);
        assert!(state.signing_in);

        send(&mut state, Message::SignInFinished(Ok(chatgpt_session())));
        assert!(!state.signing_in);
        assert!(state.chatgpt.is_some());
        assert!(state.chatgpt_session.is_some());
        assert!(state.status.contains("ana@example.com"));

        send(&mut state, Message::SignInFinished(Err("cancelado".into())));
        assert!(state.status.contains("cancelado"));
    }

    #[test]
    fn chatgpt_is_optional_for_the_setup() {
        let state = ready_state();
        assert!(state.setup_complete());
        assert!(state.chatgpt.is_none());
        assert!(!state.can_generate());
    }

    #[test]
    fn folder_open_result_is_reported_in_the_status_line() {
        let mut state = ready_state();
        send(&mut state, Message::FolderOpened(Ok(())));
        assert!(state.status.contains("Carpeta abierta"));

        send(
            &mut state,
            Message::FolderOpened(Err("no hay explorador".into())),
        );
        assert!(state.status.contains("no hay explorador"));
    }

    #[test]
    fn crop_summary_reads_like_a_sentence() {
        let summary = source_info().crop_summary();
        assert!(summary.contains("1920×1080"));
        assert!(summary.contains("1080×1920"));
    }

    #[test]
    fn step_navigation_can_visit_any_step_and_resets_on_pipeline_transitions() {
        let mut state = ready_state();
        assert_eq!(state.active_step(), Step::Video);
        assert!(!state.show_settings_modal());
        assert!(state.step_enabled(Step::Video));
        assert!(!state.step_enabled(Step::Candidates));
        assert!(!state.step_enabled(Step::Render));
        assert!(!state.step_enabled(Step::Clips));

        // Intentar ir a un paso futuro bloqueado no cambia el paso activo.
        send(&mut state, Message::Navigate(Step::Clips));
        assert_eq!(state.active_step(), Step::Video);

        // El icono de Configuración abre y cierra el pop-up cuando el setup está listo.
        send(&mut state, Message::OpenSettings);
        assert!(state.show_settings_modal());
        send(&mut state, Message::CloseSettings);
        assert!(!state.show_settings_modal());

        // Si el usuario nunca configuró nada, el pop-up salta automáticamente y no se puede cerrar.
        let mut unconfigured = State::default();
        send(&mut unconfigured, Message::KeyRefreshed(None));
        assert!(unconfigured.show_settings_modal());
        assert!(!unconfigured.step_enabled(Step::Video));
        send(&mut unconfigured, Message::CloseSettings);
        assert!(unconfigured.show_settings_modal());

        send(
            &mut state,
            Message::SourcePicked(Some("/tmp/entrevista.mp4".into())),
        );
        assert_eq!(state.active_step(), Step::Video);
        assert_eq!(state.source_file_name().as_deref(), Some("entrevista.mp4"));
        assert!(
            !state.step_enabled(Step::Candidates),
            "todavía no se analizó"
        );

        // Una vez analizado el video, todavía no hay candidatos hasta buscarlos.
        send(&mut state, Message::SourceAnalyzed(Ok(source_info())));
        assert!(!state.step_enabled(Step::Candidates));

        // Con candidatos listos, Candidatos se habilita, pero Render y Clips siguen bloqueados.
        send(&mut state, Message::CandidatesReady(Ok(prepared())));
        assert!(state.step_enabled(Step::Candidates));
        assert!(state.step_done(Step::Video));
        assert!(!state.step_enabled(Step::Render));
        assert!(!state.step_enabled(Step::Clips));

        // Al terminar el render, todos los pasos quedan habilitados.
        send(&mut state, Message::RenderDone(Ok(run_metadata())));
        for step in Step::ALL {
            assert!(state.step_enabled(step), "{step:?}");
        }
    }

    #[test]
    fn edit_key_and_selector_toggle_follow_the_setup_flow() {
        let mut state = ready_state();
        send(&mut state, Message::StartEditKey);
        assert!(state.editing_key);
        send(&mut state, Message::KeySaved(Err("inválida".into())));
        assert_eq!(state.key_error.as_deref(), Some("inválida"));
        send(&mut state, Message::CancelEditKey);
        assert!(!state.editing_key);
        assert!(state.key_error.is_none());

        // Sin ChatGPT conectado, tocar el chip abre el pop-up de Configuración.
        send(&mut state, Message::ToggleSelector);
        assert!(state.show_settings_modal());
        send(&mut state, Message::CloseSettings);
        assert!(!state.show_settings_modal());

        // Con ChatGPT conectado, el chip alterna entre ChatGPT y Heurística.
        send(
            &mut state,
            Message::ChatGptRefreshed(Some(chatgpt_session())),
        );
        assert_eq!(state.selector_label(), "ChatGPT");
        assert_eq!(state.use_chatgpt_progress, 1.0);
        assert!(!state.is_animating());

        send(&mut state, Message::ToggleSelector);
        assert_eq!(state.selector_label(), "Heurística");
        assert!(state.is_animating());

        let finish = iced::time::Instant::now() + std::time::Duration::from_millis(250);
        send(&mut state, Message::AnimationTick(finish));
        assert_eq!(state.use_chatgpt_progress, 0.0);
        assert!(!state.is_animating());
    }

    #[test]
    fn render_queue_and_error_step_are_preserved_for_the_render_view() {
        let mut state = state_with_candidates();
        send(&mut state, Message::ToggleCandidate(0));
        send(&mut state, Message::Generate);
        assert_eq!(state.render_queue.len(), 1);
        assert_eq!(state.render_queue[0].title, "Dos");
        assert_eq!(state.active_step(), Step::Render);

        send(&mut state, Message::RenderDone(Err("sin espacio".into())));
        assert_eq!(state.screen, Screen::Candidates);
        assert_eq!(state.active_step(), Step::Render);
        assert_eq!(state.render_error.as_deref(), Some("sin espacio"));
    }

    #[test]
    fn preview_is_vertical_9_16_and_crops_poster_to_exact_rgba_size() {
        assert_eq!(PREVIEW_W * 16, PREVIEW_H * 9);
        let frame_w = 398u32;
        let frame_h = PREVIEW_H;
        let rgb24 = vec![42u8; (frame_w as usize) * (frame_h as usize) * 3];
        let (rgba, crop) = crop_poster_frame(&rgb24, frame_w, frame_h, 1920, 1080);
        assert_eq!(rgba.len(), (PREVIEW_W as usize) * (PREVIEW_H as usize) * 4);
        assert_eq!(crop, render::centered_crop(1920, 1080));
    }

    #[test]
    fn candidate_title_can_be_edited_cancelled_or_autocommitted_on_generate() {
        let mut state = state_with_candidates();

        // 1. Editar y guardar actualiza tanto el candidato como `prepared`.
        send(&mut state, Message::StartEditCandidateTitle(0));
        assert_eq!(state.editing_candidate_title, Some(0));
        assert_eq!(state.candidate_title_input, "Uno");
        send(
            &mut state,
            Message::CandidateTitleChanged("  Nuevo gancho viral  ".into()),
        );
        send(&mut state, Message::SaveCandidateTitle);
        assert_eq!(state.editing_candidate_title, None);
        assert_eq!(state.candidates[0].segment.title, "Nuevo gancho viral");
        assert_eq!(
            state.prepared.as_ref().unwrap().candidates[0].title,
            "Nuevo gancho viral"
        );

        // 2. Cancelar conserva el título anterior.
        send(&mut state, Message::StartEditCandidateTitle(0));
        send(
            &mut state,
            Message::CandidateTitleChanged("Descartado".into()),
        );
        send(&mut state, Message::CancelEditCandidateTitle);
        assert_eq!(state.editing_candidate_title, None);
        assert_eq!(state.candidates[0].segment.title, "Nuevo gancho viral");

        // 3. Tocar `Generate` con el input abierto persiste el borrador antes de renderizar.
        send(&mut state, Message::StartEditCandidateTitle(1));
        send(
            &mut state,
            Message::CandidateTitleChanged("Título directo al render".into()),
        );
        send(&mut state, Message::Generate);
        assert_eq!(state.editing_candidate_title, None);
        assert_eq!(state.render_queue[1].title, "Título directo al render");
    }

    #[test]
    fn reel_duration_defaults_to_30_45s_and_updates_from_settings() {
        let mut state = ready_state();
        assert_eq!(state.reel_duration, ReelDuration::Medium);
        assert_eq!(state.reel_duration.label(), "30s a 45s");

        send(&mut state, Message::SelectReelDuration(ReelDuration::Short));
        assert_eq!(state.reel_duration, ReelDuration::Short);
        assert!(state.status.contains("7s a 45s"));

        send(
            &mut state,
            Message::SettingsLoaded(config::Settings {
                reel_duration: ReelDuration::Long,
                ..config::Settings::default()
            }),
        );
        assert_eq!(state.reel_duration, ReelDuration::Long);
        assert_eq!(state.reel_duration.label(), "30s a 1 minuto 30s");
    }

    #[test]
    fn style_editor_updates_caption_preset_and_title_font_size_px() {
        let mut state = state_with_candidates();
        assert!(!state.style_editor_open);
        assert_eq!(state.caption_preset, CaptionPreset::Default);
        assert_eq!(state.title_px(), TITLE_FONT_SIZE_DEFAULT);

        send(&mut state, Message::EditReelStyle);
        assert!(state.style_editor_open);
        assert_eq!(
            state.title_font_size_input,
            TITLE_FONT_SIZE_DEFAULT.to_string()
        );

        send(
            &mut state,
            Message::SelectCaptionPreset(CaptionPreset::Hormozi),
        );
        assert_eq!(state.caption_preset, CaptionPreset::Hormozi);

        send(&mut state, Message::TitleFontSizeChanged(68));
        assert_eq!(state.title_px(), 68);
        assert_eq!(state.title_font_size_input, "68");
        assert_eq!(state.reel_style().title_font_size, Some(68));
        assert_eq!(state.reel_style().title_position, TitlePosition::Top);

        send(
            &mut state,
            Message::SelectTitlePosition(TitlePosition::AboveSubtitles),
        );
        assert_eq!(state.title_position, TitlePosition::AboveSubtitles);
        assert_eq!(
            state.reel_style().title_position,
            TitlePosition::AboveSubtitles
        );

        // El input acepta solo dígitos, acota al rango válido y al confirmar normaliza el texto.
        send(
            &mut state,
            Message::TitleFontSizeInputChanged("150px".into()),
        );
        assert_eq!(state.title_px(), TITLE_FONT_SIZE_MAX);
        send(&mut state, Message::CommitTitleFontSizeInput);
        assert_eq!(state.title_font_size_input, TITLE_FONT_SIZE_MAX.to_string());

        send(&mut state, Message::CloseStyleEditor);
        assert!(!state.style_editor_open);
    }

    #[test]
    fn debug_console_toggles_and_cancel_find_candidates_returns_to_source_ready() {
        let mut state = state_with_candidates();
        state.screen = Screen::SourceReady;

        send(&mut state, Message::ToggleDebugConsole);
        assert!(state.debug_console_open);
        send(&mut state, Message::CopyDebugLogs);
        assert!(state.debug_logs_copied);
        send(&mut state, Message::CloseDebugConsole);
        assert!(!state.debug_console_open);
        assert!(!state.debug_logs_copied);

        // Iniciar transcripción y cancelarla devuelve el estado a SourceReady sin colgar la UI.
        send(&mut state, Message::FindCandidates);
        assert_eq!(state.screen, Screen::FindingCandidates);
        send(
            &mut state,
            Message::PipelineProgress(Progress::TranscribingStep(TranscribeStep::Uploading {
                bytes: 4 * 1024 * 1024,
            })),
        );
        assert!(state.status.contains("Subiendo audio"));
        assert!(
            progress_fraction(state.progress) > progress_fraction(Some(Progress::Transcribing))
                && progress_fraction(state.progress) < progress_fraction(Some(Progress::Selecting))
        );

        send(&mut state, Message::CancelFindCandidates);
        assert_eq!(state.screen, Screen::SourceReady);
        assert!(state.progress.is_none());
    }
}
