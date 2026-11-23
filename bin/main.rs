//! FreeReels — UI iced.
//!
//! El binario es deliberadamente delgado: **toda la lógica de estado vive en
//! `freereels::app`** y acá solo se conecta con iced (tasks y widgets).
//! Así las transiciones se pueden testear sin abrir una ventana.

use freereels::app::{self, Message, Screen, State};
use iced::widget::{button, column, container, row, text, text_input, Column};
use iced::{Element, Task, Theme};

fn main() -> iced::Result {
    iced::application(State::default, app::update, view)
        .title("FreeReels")
        .theme(|_| Theme::TokyoNight)
        .window_size((720.0, 640.0))
        .centered()
        .run()
}

fn view(state: &State) -> Element<'_, Message> {
    let content = column![
        text("FreeReels").size(30),
        text("Convertí videos largos en clips verticales 9:16").size(13),
        container(config_section(state)).padding(12),
        container(source_section(state)).padding(12),
        text(state.readiness_line()).size(13),
        text(&state.status).size(13),
    ]
    .spacing(14)
    .padding(20);

    content.into()
}

/// Key + estado de ffmpeg. Mientras algo falle, esta sección es la única con
/// acciones habilitadas.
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

    let mut section = column![text("Configuración").size(18), text(key_status).size(12)]
        .spacing(6);

    if !state.has_assemblyai_key {
        section = section.push(
            row![
                text_input("API key de AssemblyAI", &state.key_input)
                    .on_input(Message::KeyChanged)
                    .on_submit(Message::SaveKey)
                    .secure(true),
                button("Guardar")
                    .on_press(Message::SaveKey)
                    .padding(8),
            ]
            .spacing(8),
        );
    }

    section.push(text(ffmpeg_status).size(12))
}

/// Elegir video + analizarlo + (más adelante) generar.
fn source_section(state: &State) -> Column<'_, Message> {
    let mut section = column![text("Video").size(18)].spacing(6);

    let busy = matches!(state.screen, Screen::Analyzing | Screen::Working);

    section = section.push(
        row![
            text_input("Ruta del video (mp4, mov, mkv…)", &state.source_input)
                .on_input(Message::SourceChanged)
                .on_submit(Message::Analyze),
            button("Analizar")
                .on_press_maybe((!busy).then_some(Message::Analyze))
                .padding(8),
        ]
        .spacing(8),
    );

    if let Some(source) = &state.source {
        section = section.push(text(source.crop_summary()).size(12));
        section = section.push(
            text(format!("Duración: {:.1} s", source.duration_secs)).size(12),
        );
    }

    section.push(
        row![
            button("Generar clips")
                .on_press_maybe(state.can_generate().then_some(Message::Generate))
                .padding(10),
            button("Limpiar")
                .on_press(Message::Reset)
                .padding(10),
        ]
        .spacing(8),
    )
}
