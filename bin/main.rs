//! FreeReels — UI iced.
//!
//! El binario es deliberadamente delgado: **toda la lógica de estado vive en
//! `freereels::app`** y acá solo se conecta con iced (tasks y widgets).
//! Así las transiciones se pueden testear sin abrir una ventana.

use freereels::app::{self, Message, Screen, State};
use iced::widget::{
    Column, button, checkbox, column, container, progress_bar, row, scrollable, text, text_input,
};
use iced::{Element, Theme};

fn main() -> iced::Result {
    iced::application(app::boot, app::update, view)
        .title("FreeReels")
        // Función libre, no closure: con un `|_|` el compilador no puede
        // generalizar el lifetime de `&State` y falla con "not general enough".
        .theme(theme)
        .window_size((780.0, 760.0))
        .centered()
        .run()
}

fn theme(_state: &State) -> Theme {
    Theme::TokyoNight
}

fn view(state: &State) -> Element<'_, Message> {
    let mut content = column![
        text("FreeReels").size(30),
        text("Convertí videos largos en clips verticales 9:16").size(13),
        container(config_section(state)).padding(12),
        container(source_section(state)).padding(12),
    ]
    .spacing(14)
    .padding(20);

    if !state.candidates.is_empty() {
        content = content.push(container(candidates_section(state)).padding(12));
    }
    content = content.push(container(clips_section(state)).padding(12));
    content = content.push(text(state.readiness_line()).size(13));
    content = content.push(text(&state.status).size(13));

    scrollable(content).into()
}

/// Key + ffmpeg + cuenta de ChatGPT. Mientras algo falle, esta sección es la
/// única con acciones habilitadas.
fn config_section(state: &State) -> Column<'_, Message> {
    let key_status = if state.has_assemblyai_key {
        "✅ Key de AssemblyAI guardada en el keychain"
    } else {
        "⚠️ Falta la key de AssemblyAI"
    };

    let ffmpeg_status = match &state.ffmpeg {
        app::FfmpegState::Ready { path } => format!("✅ ffmpeg: {path}"),
        app::FfmpegState::Checking => "⏳ Verificando ffmpeg…".to_string(),
        app::FfmpegState::Broken { message } => format!("❌ {message}"),
        app::FfmpegState::Unknown => "⏳ ffmpeg sin verificar".to_string(),
    };

    let mut section = column![text("Configuración").size(18), text(key_status).size(12)].spacing(6);

    if !state.has_assemblyai_key {
        section = section.push(
            row![
                text_input("API key de AssemblyAI", &state.key_input)
                    .on_input(Message::KeyChanged)
                    .on_submit(Message::SaveKey)
                    .secure(true),
                button("Guardar").on_press(Message::SaveKey).padding(8),
            ]
            .spacing(8),
        );
    }

    section = section.push(text(ffmpeg_status).size(12));
    section = section.push(chatgpt_row(state));
    section
}

/// Conexión opcional con la suscripción de ChatGPT.
fn chatgpt_row(state: &State) -> Element<'_, Message> {
    if state.signing_in {
        return text("⏳ Esperando la autorización en el navegador…")
            .size(12)
            .into();
    }

    let mut content = Column::new().spacing(6);

    match &state.chatgpt {
        Some(account) => {
            content = content.push(
                row![
                    text(format!("✅ ChatGPT: {}", account.label)).size(12),
                    button("Reconectar")
                        .on_press(Message::SignInChatGpt)
                        .padding(6),
                ]
                .spacing(8),
            );
            content = content.push(
                checkbox(state.use_chatgpt)
                    .label("Usar ChatGPT para elegir los candidatos")
                    .on_toggle(Message::ToggleUseChatGpt)
                    .size(16)
                    .text_size(12),
            );
        }
        None => {
            content = content.push(
                row![
                    text("Selección automática (sin LLM)").size(12),
                    button("Conectar con ChatGPT")
                        .on_press(Message::SignInChatGpt)
                        .padding(6),
                ]
                .spacing(8),
            );
        }
    }
    content.into()
}

/// Elegir video + analizarlo + buscar candidatos.
fn source_section(state: &State) -> Column<'_, Message> {
    let mut section = column![text("Video").size(18)].spacing(6);

    let busy = matches!(
        state.screen,
        Screen::Analyzing | Screen::FindingCandidates | Screen::Working
    );

    section = section.push(
        row![
            text_input("Ruta del video (mp4, mov, mkv…)", &state.source_input)
                .on_input(Message::SourceChanged)
                .on_submit(Message::Analyze),
            button("Elegir…")
                .on_press_maybe((!busy).then_some(Message::PickSource))
                .padding(8),
            button("Analizar")
                .on_press_maybe((!busy).then_some(Message::Analyze))
                .padding(8),
        ]
        .spacing(8),
    );

    if let Some(source) = &state.source {
        section = section.push(text(source.crop_summary()).size(12));
        section = section.push(text(format!("Duración: {:.1} s", source.duration_secs)).size(12));
    }

    if matches!(state.screen, Screen::FindingCandidates | Screen::Working) {
        section =
            section.push(progress_bar(0.0..=1.0, app::progress_fraction(state.progress)).girth(10));
    }

    section = section.push(
        row![
            button("Buscar candidatos")
                .on_press_maybe(
                    state
                        .can_find_candidates()
                        .then_some(Message::FindCandidates)
                )
                .padding(10),
            button("Limpiar").on_press(Message::Reset).padding(10),
        ]
        .spacing(8),
    );
    section
}

/// Lista de candidatos con checkboxes. El usuario decide qué se renderiza.
fn candidates_section(state: &State) -> Column<'_, Message> {
    let mut section = column![
        text(format!(
            "Candidatos ({}/{})",
            state.selected_count(),
            state.candidates.len()
        ))
        .size(18)
    ]
    .spacing(6);

    section = section.push(text("Destildá los que no quieras generar.").size(12));

    let mut list = Column::new().spacing(4);
    for (index, candidate) in state.candidates.iter().enumerate() {
        let label = format!(
            "{} — {}–{} ({:.0} s)",
            candidate.segment.title,
            timestamp(candidate.segment.start_ms),
            timestamp(candidate.segment.end_ms),
            (candidate
                .segment
                .end_ms
                .saturating_sub(candidate.segment.start_ms)) as f64
                / 1000.0,
        );
        list = list.push(
            checkbox(candidate.selected)
                .label(label)
                .on_toggle(move |_| Message::ToggleCandidate(index))
                .size(16)
                .text_size(12),
        );
    }
    section = section.push(list);

    section = section.push(
        row![
            button("Todos")
                .on_press(Message::SelectAllCandidates)
                .padding(6),
            button("Ninguno")
                .on_press(Message::SelectNoneCandidates)
                .padding(6),
            button(text(format!("Generar {} clip(s)", state.selected_count())))
                .on_press_maybe(state.can_generate().then_some(Message::Generate))
                .padding(10),
        ]
        .spacing(8),
    );
    section
}

/// Resultado de la última corrida.
fn clips_section(state: &State) -> Column<'_, Message> {
    let mut section = column![text("Clips").size(18)].spacing(6);

    if state.clips.is_empty() {
        section = section.push(text("Todavía no hay clips generados.").size(12));
    } else {
        section = section.push(text(format!("{} clip(s) listos", state.clips.len())).size(12));
        for clip in &state.clips {
            section = section
                .push(text(format!("• {} — {:.1} s", clip.title, clip.duration_secs)).size(12));
            section = section.push(text(&clip.path).size(11));
        }
    }

    let mut actions = row![
        button("Abrir carpeta de clips")
            .on_press(Message::OpenClipsFolder)
            .padding(8)
    ]
    .spacing(8);

    if state.prepared.is_some() {
        actions = actions.push(
            button("Elegir otros clips")
                .on_press(Message::BackToCandidates)
                .padding(8),
        );
    }
    section = section.push(actions);
    section
}

/// `mm:ss` para la lista de candidatos.
fn timestamp(ms: u64) -> String {
    let total = ms / 1000;
    format!("{:02}:{:02}", total / 60, total % 60)
}
