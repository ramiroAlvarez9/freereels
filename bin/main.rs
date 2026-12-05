#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! FreeReels — UI iced (Ruta A «Calma tonal», Apple HIG dark-first).
//!
//! El binario es deliberadamente delgado: **toda la lógica de estado vive en
//! `freereels::app`** y acá solo se conecta con iced (tasks, tema y vistas).

mod icons;
mod theme;

use freereels::app::{self, FfmpegState, Message, Screen, State, Step};
use freereels::config::ReelDuration;
use freereels::log::{self, LogLevel};
use freereels::paths;
use freereels::pipeline::Progress;
use freereels::render;
use freereels::subtitle::{
    self, CaptionAnimation, CaptionPreset, CaptionStyle, FONT_THEBOLDFONT_FAMILY,
    FONT_THEBOLDFONT_TTF, FONT_TIKTOKSANS_TTF, TITLE_FONT_SIZE_MAX, TITLE_FONT_SIZE_MIN,
    TitlePosition,
};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::text::Wrapping;
use iced::widget::{
    Column, Row, button, column, container, image, mouse_area, opaque, pick_list, pin,
    progress_bar, row, scrollable, slider, space, stack, text, text_input,
};
use iced::{Color, ContentFit, Element, Length, Padding, Subscription};

fn main() -> iced::Result {
    iced::application(app::boot, app::update, view)
        .title("FreeReels")
        .font(theme::INTER_BYTES)
        .font(theme::JETBRAINS_MONO_BYTES)
        .font(FONT_THEBOLDFONT_TTF)
        .font(FONT_TIKTOKSANS_TTF)
        .default_font(theme::FONT_SANS)
        // Función libre, no closure: con un `|_|` el compilador no puede
        // generalizar el lifetime de `&State`.
        .theme(theme::app_theme)
        .subscription(subscription)
        .window(iced::window::Settings {
            icon: load_window_icon(),
            ..Default::default()
        })
        .window_size((1280.0, 860.0))
        .centered()
        .run()
}

/// Decodifica el primer recurso DIB 32-bpp del `.ico` embebido como ícono de ventana.
fn load_window_icon() -> Option<iced::window::Icon> {
    const ICO: &[u8] = include_bytes!("../assets/icons/freereelsicon.ico");
    if ICO.len() < 22 {
        return None;
    }
    let w = if ICO[6] == 0 {
        256u32
    } else {
        u32::from(ICO[6])
    };
    let h = if ICO[7] == 0 {
        256u32
    } else {
        u32::from(ICO[7])
    };
    let offset = u32::from_le_bytes([ICO[18], ICO[19], ICO[20], ICO[21]]) as usize;
    let header_size =
        u32::from_le_bytes(*ICO.get(offset..offset + 4)?.first_chunk::<4>()?) as usize;
    let bpp = u16::from_le_bytes(*ICO.get(offset + 14..offset + 16)?.first_chunk::<2>()?);
    if header_size != 40 || bpp != 32 {
        return None;
    }
    let pixels_start = offset + header_size;
    let row_bytes = (w as usize) * 4;
    let pixel_bytes = row_bytes * (h as usize);
    let bgra = ICO.get(pixels_start..pixels_start + pixel_bytes)?;

    let mut rgba = Vec::with_capacity(pixel_bytes);
    for y in (0..h as usize).rev() {
        let row = &bgra[y * row_bytes..(y + 1) * row_bytes];
        for px in row.chunks_exact(4) {
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    iced::window::icon::from_rgba(rgba, w, h).ok()
}

fn subscription(state: &State) -> Subscription<Message> {
    if state.is_animating() {
        iced::window::frames().map(Message::AnimationTick)
    } else {
        Subscription::none()
    }
}

fn view(state: &State) -> Element<'_, Message> {
    let active = state.active_step();
    let main_pane = match active {
        Step::Video => video_view(state),
        Step::Candidates => candidates_view(state),
        Step::Render => render_view(state),
        Step::Clips => clips_view(state),
    };

    let shell = column![
        toolbar(state, active),
        hline(),
        row![
            sidebar(state, active),
            container(main_pane)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let base: Element<'_, Message> = container(shell)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::window_bg)
        .into();

    let with_modals: Element<'_, Message> = if state.show_settings_modal() {
        stack![base, settings_modal(state)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else if state.style_editor_open {
        stack![base, style_editor_modal(state)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        base
    };

    if state.debug_console_open {
        stack![with_modals, debug_console_modal(state)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        with_modals
    }
}

// ---------------------------------------------------------------------------
// Chrome compartido: toolbar superior + sidebar de 5 pasos
// ---------------------------------------------------------------------------

fn toolbar(state: &State, active: Step) -> Element<'_, Message> {
    let mut bar = row![
        text("FreeReels")
            .size(13)
            .font(theme::FONT_SANS_SEMIBOLD)
            .color(theme::FG),
        text("/").size(13).color(theme::MUTED),
        text(active.label())
            .size(13)
            .font(theme::FONT_SANS_MEDIUM)
            .color(theme::FG),
        space::horizontal(),
    ]
    .spacing(10)
    .align_y(Vertical::Center);

    if matches!(active, Step::Candidates) || (active == Step::Video && state.source.is_some()) {
        bar = bar.push(selector_chip(state));
    }

    if let Some(status_badge) = toolbar_status(state, active) {
        bar = bar.push(status_badge);
    }

    bar = bar.push(debug_console_icon_button(state));
    bar = bar.push(settings_icon_button(state));

    container(bar)
        .width(Length::Fill)
        .height(46)
        .padding([0, 16])
        .align_y(Vertical::Center)
        .into()
}

fn debug_console_icon_button(state: &State) -> Element<'_, Message> {
    let icon_color = if log::has_errors() {
        theme::DANGER
    } else if state.debug_console_open {
        theme::ACCENT
    } else {
        theme::FG_2
    };
    button(
        container(icons::terminal(15.0, icon_color))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .on_press(Message::ToggleDebugConsole)
    .width(30)
    .height(30)
    .padding(0)
    .style(theme::icon_btn)
    .into()
}

fn settings_icon_button(state: &State) -> Element<'_, Message> {
    let icon_color =
        if !state.setup_complete() && matches!(state.ffmpeg, FfmpegState::Broken { .. }) {
            theme::DANGER
        } else if state.show_settings_modal() {
            theme::FG
        } else {
            theme::FG_2
        };
    let msg = if state.show_settings_modal() && state.setup_complete() {
        Message::CloseSettings
    } else {
        Message::OpenSettings
    };
    button(
        container(icons::settings(16.0, icon_color))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .on_press(msg)
    .width(30)
    .height(30)
    .padding(0)
    .style(theme::icon_btn)
    .into()
}

fn selector_chip(state: &State) -> Element<'_, Message> {
    let content = row![
        text(format!("Selector · {}", state.selector_label()))
            .size(12)
            .color(theme::FG_2),
        icons::chevron_down(11.0, theme::MUTED),
    ]
    .spacing(7)
    .align_y(Vertical::Center);

    button(content)
        .on_press(Message::ToggleSelector)
        .padding([5, 10])
        .style(theme::chip_btn)
        .into()
}

fn toolbar_status(state: &State, active: Step) -> Option<Element<'_, Message>> {
    if state.screen == Screen::Analyzing {
        return Some(status_spinner("Analizando…", state.spinner_deg));
    }
    if state.screen == Screen::FindingCandidates {
        let label = match state.progress {
            Some(Progress::Selecting) => "Seleccionando…",
            _ => "Transcribiendo…",
        };
        return Some(status_spinner(label, state.spinner_deg));
    }
    if state.screen == Screen::Working {
        return Some(status_pill(theme::SUCCESS, "ffmpeg listo"));
    }
    if active == Step::Render && matches!(state.ffmpeg, FfmpegState::Ready { .. }) {
        return Some(status_pill(theme::SUCCESS, "ffmpeg listo"));
    }
    if state.setup_complete() {
        return Some(status_pill(theme::SUCCESS, "Listo"));
    }
    None
}

fn status_pill(dot_color: Color, label: &str) -> Element<'_, Message> {
    row![
        status_dot(dot_color),
        text(label).size(12).color(theme::FG_2),
    ]
    .spacing(6)
    .align_y(Vertical::Center)
    .into()
}

fn status_spinner(label: &str, deg: f32) -> Element<'_, Message> {
    row![
        icons::loader(13.0, theme::ACCENT, deg),
        text(label).size(12).color(theme::FG_2),
    ]
    .spacing(6)
    .align_y(Vertical::Center)
    .into()
}

fn sidebar(state: &State, active: Step) -> Element<'_, Message> {
    let mut items = Column::new().spacing(2).push(
        container(
            text("FLUJO")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED_2),
        )
        .padding([0, 9])
        .height(24),
    );

    let file_sub = state.source_file_name();

    for step in Step::ALL {
        let is_active = step == active;
        let is_done = state.step_done(step);
        let is_enabled = state.step_enabled(step);

        let num = text(format!("{}", step.number()))
            .size(11)
            .font(theme::FONT_MONO)
            .color(if is_active {
                theme::ACCENT
            } else {
                theme::MUTED_2
            });

        let title_col: Element<'_, Message> = if step == Step::Video {
            if let Some(name) = file_sub.clone() {
                column![
                    text(step.label())
                        .size(13)
                        .font(if is_active {
                            theme::FONT_SANS_MEDIUM
                        } else {
                            theme::FONT_SANS
                        })
                        .color(if is_active {
                            theme::FG
                        } else if is_enabled {
                            theme::FG_2
                        } else {
                            theme::MUTED_2
                        }),
                    text(name)
                        .size(11)
                        .color(theme::MUTED_2)
                        .wrapping(Wrapping::None),
                ]
                .spacing(1)
                .width(Length::Fill)
                .clip(true)
                .into()
            } else {
                step_title(step.label(), is_active, is_enabled)
            }
        } else {
            step_title(step.label(), is_active, is_enabled)
        };

        let mut step_row = row![num, title_col]
            .spacing(9)
            .align_y(Vertical::Center)
            .width(Length::Fill);

        if is_done {
            step_row = step_row.push(icons::check(12.0, theme::SUCCESS));
        } else if step == Step::Candidates && !state.candidates.is_empty() {
            step_row = step_row.push(count_badge(state.candidates.len()));
        } else if step == Step::Clips && !state.clips.is_empty() {
            step_row = step_row.push(count_badge(state.clips.len()));
        }

        items = items.push(
            button(step_row)
                .on_press_maybe(is_enabled.then_some(Message::Navigate(step)))
                .width(Length::Fill)
                .padding([7, 9])
                .style(theme::step_btn(is_active)),
        );
    }

    items = items.push(space::vertical());

    let term_color = if log::has_errors() {
        theme::DANGER
    } else if state.debug_console_open {
        theme::ACCENT
    } else {
        theme::MUTED
    };
    let mut console_row = row![
        icons::terminal(14.0, term_color),
        step_title("Consola de debug", state.debug_console_open, true),
    ]
    .spacing(9)
    .align_y(Vertical::Center)
    .width(Length::Fill);
    if log::has_errors() {
        console_row = console_row.push(status_dot(theme::DANGER));
    }
    items = items.push(
        button(console_row)
            .on_press(Message::ToggleDebugConsole)
            .width(Length::Fill)
            .padding([7, 9])
            .style(theme::step_btn(state.debug_console_open)),
    );

    let gear_color = if state.show_settings_modal() {
        theme::ACCENT
    } else {
        theme::MUTED
    };
    let settings_row = row![
        icons::settings(14.0, gear_color),
        step_title("Configuración", state.show_settings_modal(), true),
    ]
    .spacing(9)
    .align_y(Vertical::Center)
    .width(Length::Fill);

    items = items.push(
        button(settings_row)
            .on_press(Message::OpenSettings)
            .width(Length::Fill)
            .padding([7, 9])
            .style(theme::step_btn(state.show_settings_modal())),
    );

    container(items)
        .width(216)
        .height(Length::Fill)
        .padding([14, 10])
        .style(theme::sidebar_bg)
        .into()
}

fn step_title(label: &'static str, is_active: bool, is_enabled: bool) -> Element<'static, Message> {
    text(label)
        .size(13)
        .font(if is_active {
            theme::FONT_SANS_MEDIUM
        } else {
            theme::FONT_SANS
        })
        .color(if is_active {
            theme::FG
        } else if is_enabled {
            theme::FG_2
        } else {
            theme::MUTED_2
        })
        .width(Length::Fill)
        .into()
}

fn count_badge(count: usize) -> Element<'static, Message> {
    container(
        text(format!("{count}"))
            .size(11)
            .font(theme::FONT_MONO)
            .color(theme::FG_2),
    )
    .padding([2, 6])
    .style(theme::step_badge)
    .into()
}

// ---------------------------------------------------------------------------
// Configuración · Modal (Pop-up)
// ---------------------------------------------------------------------------

fn settings_modal(state: &State) -> Element<'_, Message> {
    let can_close = state.setup_complete();

    let mut header_row = row![
        column![
            text("Configuración")
                .size(18)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::FG),
            text("Prepará FreeReels para tus clips. Todo queda guardado en tu equipo.")
                .size(13)
                .color(theme::MUTED),
        ]
        .spacing(3)
        .width(Length::Fill),
    ]
    .spacing(12)
    .align_y(Vertical::Top);

    if can_close {
        header_row = header_row.push(
            button(
                container(icons::x_close(15.0, theme::FG_2))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .on_press(Message::CloseSettings)
            .width(28)
            .height(28)
            .padding(0)
            .style(theme::icon_btn),
        );
    }

    let head = container(header_row).padding([18, 22]);

    let body_items = column![
        setup_assemblyai_item(state),
        hline(),
        setup_ffmpeg_item(state),
        hline(),
        setup_reel_duration_item(state),
        hline(),
        setup_chatgpt_item(state),
    ];

    let body = container(body_items).width(Length::Fill).padding([4, 22]);

    let foot_hint = if !state.has_assemblyai_key {
        "Falta la clave de AssemblyAI para poder transcribir."
    } else if matches!(state.ffmpeg, FfmpegState::Checking | FfmpegState::Unknown) {
        "Esperando a que termine la verificación."
    } else if matches!(state.ffmpeg, FfmpegState::Broken { .. }) {
        "Arreglá ffmpeg para poder renderizar."
    } else {
        "Todo listo para trabajar."
    };

    let cta_label = if state.source.is_some() {
        "Listo"
    } else {
        "Continuar"
    };
    let cta = primary_button(cta_label, can_close.then_some(Message::CloseSettings));

    let foot = container(
        row![
            text(foot_hint).size(12).color(theme::MUTED),
            space::horizontal(),
            cta,
        ]
        .spacing(12)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding([12, 22]);

    let dialog = mouse_area(
        container(column![head, hline(), body, hline(), foot])
            .max_width(580)
            .style(theme::modal_sheet),
    );

    let backdrop = container(dialog)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(24)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::modal_backdrop);

    if can_close {
        mouse_area(backdrop).on_press(Message::CloseSettings).into()
    } else {
        backdrop.into()
    }
}

// ---------------------------------------------------------------------------
// Estilo del reel · Modal con preview 9:16 en vivo
// ---------------------------------------------------------------------------

fn style_editor_modal(state: &State) -> Element<'_, Message> {
    let style = state.reel_style();
    let title_px = state.title_px();

    let header_row = row![
        column![
            text("Estilo del reel")
                .size(18)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::FG),
            text("Ajustá cómo se ven los subtítulos y el título superior antes de generar.")
                .size(13)
                .color(theme::MUTED),
        ]
        .spacing(3)
        .width(Length::Fill),
        button(
            container(icons::x_close(15.0, theme::FG_2))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .on_press(Message::CloseStyleEditor)
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::icon_btn),
    ]
    .spacing(12)
    .align_y(Vertical::Top);

    let head = container(header_row).padding([18, 22]);

    // Columna izquierda: Preview 9:16 vertical (escala exacta 1:4 de 1080×1920).
    let preview_col = column![
        style_preview_canvas(state, &style, title_px),
        text("Vista previa 9:16 · lienzo 1080×1920")
            .size(11)
            .font(theme::FONT_MONO)
            .color(theme::MUTED),
    ]
    .spacing(8)
    .align_x(Horizontal::Center);

    // Columna derecha: Edición de subtítulos + Edición de título (estilo + px).
    let font_label = if style.font == Some(FONT_THEBOLDFONT_FAMILY) {
        "THE BOLD FONT"
    } else {
        "TikTok Sans"
    };
    let force_uppercase = style.uppercase || style.font == Some(FONT_THEBOLDFONT_FAMILY);
    let case_label = if force_uppercase {
        "MAYÚSCULAS"
    } else {
        "Original"
    };

    let primary_col = ass_color(style.primary_color);
    let highlight_col = ass_color(style.highlight_color);
    let emphasis_col = ass_color(style.emphasis_color.unwrap_or(style.highlight_color));

    let preset_select = pick_list(
        &CaptionPreset::ALL[..],
        Some(state.caption_preset),
        Message::SelectCaptionPreset,
    )
    .width(Length::Fill)
    .padding([8, 12])
    .text_size(13)
    .font(theme::FONT_SANS_MEDIUM)
    .style(theme::pick_list_style)
    .menu_style(theme::pick_list_menu_style);

    let mut subtitle_meta = row![
        style_meta_badge(font_label),
        style_swatch_chip("Base", primary_col),
        style_swatch_chip("Resalte", highlight_col),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    if let Some(box_ass) = style.word_box_color
        && style.word_box
    {
        subtitle_meta = subtitle_meta.push(style_swatch_chip("Caja", ass_color(box_ass)));
    } else if style.background {
        subtitle_meta = subtitle_meta.push(style_meta_badge("Fondo oscuro"));
    }

    let subtitles_card = container(
        column![
            row![
                text("Subtítulos")
                    .size(14)
                    .font(theme::FONT_SANS_SEMIBOLD)
                    .color(theme::FG)
                    .width(Length::Fill),
                style_meta_badge(&format!("{} px", style.font_size)),
            ]
            .align_y(Vertical::Center),
            text("Tipo de subtítulo")
                .size(12)
                .font(theme::FONT_SANS_MEDIUM)
                .color(theme::FG_2),
            preset_select,
            text(state.caption_preset.description())
                .size(12)
                .color(theme::MUTED),
            container(subtitle_meta).padding([4, 0]),
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding([16, 18])
    .style(theme::card);

    let title_style_summary = container(
        column![
            text("Estilo heredado por el título")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED),
            row![
                style_meta_badge(font_label),
                style_meta_badge(case_label),
                style_swatch_chip("Texto", primary_col),
                style_swatch_chip("Énfasis", emphasis_col),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(7),
    )
    .width(Length::Fill)
    .padding([10, 12])
    .style(theme::reason_box);

    let px_input = text_input("52", &state.title_font_size_input)
        .on_input(Message::TitleFontSizeInputChanged)
        .on_submit(Message::CommitTitleFontSizeInput)
        .size(13)
        .font(theme::FONT_MONO_MEDIUM)
        .padding([6, 10])
        .width(62)
        .align_x(Horizontal::Center)
        .style(theme::text_field(false));

    let size_slider = slider(
        TITLE_FONT_SIZE_MIN..=TITLE_FONT_SIZE_MAX,
        title_px,
        Message::TitleFontSizeChanged,
    )
    .width(Length::Fill)
    .style(theme::slider_style);

    let mut position_choices = Row::new().spacing(8).align_y(Vertical::Center);
    for option in TitlePosition::ALL {
        let is_selected = state.title_position == option;
        let btn = button(
            text(option.label())
                .size(12)
                .font(if is_selected {
                    theme::FONT_SANS_SEMIBOLD
                } else {
                    theme::FONT_SANS_MEDIUM
                })
                .height(Length::Fill)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Center),
        )
        .on_press(Message::SelectTitlePosition(option))
        .height(30)
        .padding([0, 12])
        .style(theme::option_btn(is_selected));
        position_choices = position_choices.push(btn);
    }

    let title_card = container(
        column![
            row![
                text("Título del reel")
                    .size(14)
                    .font(theme::FONT_SANS_SEMIBOLD)
                    .color(theme::FG)
                    .width(Length::Fill),
                style_meta_badge(&format!("{title_px} px")),
            ]
            .align_y(Vertical::Center),
            text("Se muestra en el arranque del clip y destaca números y palabras clave.")
                .size(12)
                .color(theme::MUTED),
            title_style_summary,
            column![
                text("Posición del título")
                    .size(12)
                    .font(theme::FONT_SANS_MEDIUM)
                    .color(theme::FG_2),
                position_choices,
            ]
            .spacing(6),
            column![
                row![
                    text("Tamaño del título")
                        .size(12)
                        .font(theme::FONT_SANS_MEDIUM)
                        .color(theme::FG_2)
                        .width(Length::Fill),
                    text(format!("{TITLE_FONT_SIZE_MIN}–{TITLE_FONT_SIZE_MAX} px"))
                        .size(11)
                        .font(theme::FONT_MONO)
                        .color(theme::MUTED_2),
                ]
                .align_y(Vertical::Center),
                row![
                    size_slider,
                    row![
                        px_input,
                        text("px")
                            .size(12)
                            .font(theme::FONT_MONO)
                            .color(theme::MUTED),
                    ]
                    .spacing(6)
                    .align_y(Vertical::Center),
                ]
                .spacing(14)
                .align_y(Vertical::Center),
            ]
            .spacing(6),
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding([16, 18])
    .style(theme::card);

    let controls_col = column![subtitles_card, title_card]
        .spacing(14)
        .width(Length::Fill);

    let body = container(
        row![preview_col, controls_col]
            .spacing(22)
            .align_y(Vertical::Top),
    )
    .width(Length::Fill)
    .padding([18, 22]);

    let summary_hint = format!(
        "Subtítulos: {} · Título: {} px · {}",
        state.caption_preset.name(),
        title_px,
        state.title_position.label(),
    );
    let foot = container(
        row![
            text(summary_hint).size(12).color(theme::MUTED),
            space::horizontal(),
            primary_button("Listo", Some(Message::CloseStyleEditor)),
        ]
        .spacing(12)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding([12, 22]);

    let dialog = opaque(
        container(column![head, hline(), body, hline(), foot])
            .max_width(810)
            .style(theme::modal_sheet),
    );

    let backdrop = mouse_area(
        container(space::Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::modal_backdrop),
    )
    .on_press(Message::CloseStyleEditor);

    stack![
        backdrop,
        container(dialog)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(24)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn style_preview_canvas<'a>(
    state: &'a State,
    style: &CaptionStyle,
    title_px: u32,
) -> Element<'a, Message> {
    const W: u32 = app::STYLE_PREVIEW_W;
    const H: u32 = app::STYLE_PREVIEW_H;
    const SCALE: f32 = (W as f32) / (render::OUT_W as f32);

    let frame_bg: Element<'_, Message> = if let Some(handle) = state.style_preview_image() {
        image(handle.clone())
            .width(W)
            .height(H)
            .content_fit(ContentFit::Cover)
            .into()
    } else {
        container(
            column![
                icons::video(26.0, theme::MUTED_2),
                text("Vista previa 9:16").size(12).color(theme::MUTED_2),
            ]
            .spacing(6)
            .align_x(Horizontal::Center),
        )
        .width(W)
        .height(H)
        .center_x(W)
        .center_y(H)
        .into()
    };

    let scrim = container(space::Space::new())
        .width(W)
        .height(H)
        .style(theme::preview_scrim);

    let caption_font = if style.font == Some(FONT_THEBOLDFONT_FAMILY) {
        theme::FONT_CAPTION_BOLD
    } else {
        theme::FONT_CAPTION_TIKTOK
    };
    let force_uppercase = style.uppercase || style.font == Some(FONT_THEBOLDFONT_FAMILY);
    let primary_col = ass_color(style.primary_color);
    let highlight_col = ass_color(style.highlight_color);
    let emphasis_col = ass_color(style.emphasis_color.unwrap_or(style.highlight_color));
    let has_outline = style.stroke_color.is_some() && style.stroke_width > 0;

    // 1. Capa superior: Título del reel (tamaño en vivo según `title_px`).
    let preview_title_px = (title_px as f32 * SCALE).clamp(7.0, 26.0);
    let title_lines = subtitle::split_title_lines(
        state.style_preview_sample_title(),
        force_uppercase,
        title_px,
        render::OUT_W,
    );
    let mut title_rows_fg = Column::new().spacing(2).align_x(Horizontal::Center);
    let mut title_rows_shadow = Column::new().spacing(2).align_x(Horizontal::Center);

    for line in &title_lines {
        let mut row_fg = Row::new().spacing(4).align_y(Vertical::Center);
        let mut row_sh = Row::new().spacing(4).align_y(Vertical::Center);
        for word in line.split_whitespace() {
            let col = if subtitle::is_emphasized_word(word) {
                emphasis_col
            } else {
                primary_col
            };
            row_fg = row_fg.push(
                text(word.to_string())
                    .font(caption_font)
                    .size(preview_title_px)
                    .color(col)
                    .wrapping(Wrapping::None),
            );
            row_sh = row_sh.push(
                text(word.to_string())
                    .font(caption_font)
                    .size(preview_title_px)
                    .color(Color::from_rgba(0.0, 0.0, 0.0, 0.92))
                    .wrapping(Wrapping::None),
            );
        }
        title_rows_fg = title_rows_fg.push(row_fg);
        title_rows_shadow = title_rows_shadow.push(row_sh);
    }

    let title_block: Element<'static, Message> = if !has_outline && style.background {
        container(title_rows_fg)
            .padding([5, 9])
            .style(theme::caption_pill(ass_color(style.background_color), 6.0))
            .into()
    } else {
        stack![
            container(title_rows_shadow).padding(Padding {
                top: 1.5,
                right: 0.0,
                bottom: 0.0,
                left: 1.5,
            }),
            container(title_rows_fg).padding(Padding {
                top: 0.0,
                right: 1.5,
                bottom: 1.5,
                left: 0.0,
            }),
        ]
        .into()
    };

    let title_overlay = match style.title_position {
        TitlePosition::Top => container(title_block)
            .width(W)
            .height(H)
            .padding(Padding {
                top: 33.5,
                right: 10.0,
                bottom: 0.0,
                left: 10.0,
            })
            .align_x(Horizontal::Center)
            .align_y(Vertical::Top),
        TitlePosition::AboveSubtitles => {
            let above_pad =
                (subtitle::hook_above_subtitles_bottom_margin(style, render::OUT_H) as f32 * SCALE)
                    .clamp(90.0, (H as f32) * 0.76);
            container(title_block)
                .width(W)
                .height(H)
                .padding(Padding {
                    top: 0.0,
                    right: 10.0,
                    bottom: above_pad,
                    left: 10.0,
                })
                .align_x(Horizontal::Center)
                .align_y(Vertical::Bottom)
        }
    };

    // 2. Capa inferior: Subtítulos "Lorem ipsum..." con la estética activa.
    const SAMPLE_WORDS: [&str; 6] = ["Lorem", "ipsum", "dolor", "sit", "amet", "elit"];
    let count = style.max_words_per_line.clamp(3, SAMPLE_WORDS.len());
    let picked = &SAMPLE_WORDS[..count];
    let split_idx = if count <= 3 { count } else { count.div_ceil(2) };
    let sub_chunks: [&[&str]; 2] = [&picked[..split_idx], &picked[split_idx..]];

    let preview_sub_px = (style.font_size as f32 * SCALE).clamp(11.0, 22.0);
    let is_karaoke = style.animation == CaptionAnimation::Karaoke;
    let active_box = style
        .word_box
        .then(|| style.word_box_color.unwrap_or(style.highlight_color))
        .map(ass_color);

    let mut sub_rows_fg = Column::new().spacing(2).align_x(Horizontal::Center);
    let mut sub_rows_shadow = Column::new().spacing(2).align_x(Horizontal::Center);
    let mut word_index = 0usize;

    for chunk in sub_chunks {
        if chunk.is_empty() {
            continue;
        }
        let mut row_fg = Row::new().spacing(5).align_y(Vertical::Center);
        let mut row_sh = Row::new().spacing(5).align_y(Vertical::Center);
        for raw_word in chunk {
            let disp = if force_uppercase {
                raw_word.to_uppercase()
            } else {
                (*raw_word).to_string()
            };
            let is_active = is_karaoke && word_index == 1;
            let fg_col = if is_active {
                highlight_col
            } else {
                primary_col
            };

            if is_active && let Some(pill_bg) = active_box {
                row_fg = row_fg.push(
                    container(
                        text(disp.clone())
                            .font(caption_font)
                            .size(preview_sub_px)
                            .color(fg_col)
                            .wrapping(Wrapping::None),
                    )
                    .padding([1, 5])
                    .style(theme::caption_pill(pill_bg, 4.0)),
                );
                row_sh = row_sh.push(
                    container(
                        text(disp)
                            .font(caption_font)
                            .size(preview_sub_px)
                            .color(Color::TRANSPARENT)
                            .wrapping(Wrapping::None),
                    )
                    .padding([1, 5]),
                );
            } else {
                row_fg = row_fg.push(
                    text(disp.clone())
                        .font(caption_font)
                        .size(preview_sub_px)
                        .color(fg_col)
                        .wrapping(Wrapping::None),
                );
                row_sh = row_sh.push(
                    text(disp)
                        .font(caption_font)
                        .size(preview_sub_px)
                        .color(Color::from_rgba(0.0, 0.0, 0.0, 0.92))
                        .wrapping(Wrapping::None),
                );
            }
            word_index += 1;
        }
        sub_rows_fg = sub_rows_fg.push(row_fg);
        sub_rows_shadow = sub_rows_shadow.push(row_sh);
    }

    let subtitle_block: Element<'static, Message> = if style.background {
        container(sub_rows_fg)
            .padding([5, 10])
            .style(theme::caption_pill(ass_color(style.background_color), 6.0))
            .into()
    } else {
        stack![
            container(sub_rows_shadow).padding(Padding {
                top: 1.5,
                right: 0.0,
                bottom: 0.0,
                left: 1.5,
            }),
            container(sub_rows_fg).padding(Padding {
                top: 0.0,
                right: 1.5,
                bottom: 1.5,
                left: 0.0,
            }),
        ]
        .into()
    };

    let bottom_pad =
        (subtitle::subtitle_bottom_margin(style, render::OUT_H) as f32 * SCALE).clamp(38.0, 175.0);
    let subtitle_overlay = container(subtitle_block)
        .width(W)
        .height(H)
        .padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: bottom_pad,
            left: 10.0,
        })
        .align_x(Horizontal::Center)
        .align_y(Vertical::Bottom);

    container(
        stack![frame_bg, scrim, title_overlay, subtitle_overlay]
            .width(W)
            .height(H),
    )
    .width(W)
    .height(H)
    .clip(true)
    .style(theme::style_preview_stage)
    .into()
}

fn style_meta_badge(label: &str) -> Element<'static, Message> {
    container(
        text(label.to_string())
            .size(11)
            .font(theme::FONT_MONO)
            .color(theme::FG_2),
    )
    .padding([3, 8])
    .style(theme::idle_badge)
    .into()
}

fn style_swatch_chip(label: &'static str, color: Color) -> Element<'static, Message> {
    container(
        row![
            container(space::Space::new())
                .width(11)
                .height(11)
                .style(theme::color_swatch(color)),
            text(label).size(11).color(theme::FG_2),
        ]
        .spacing(6)
        .align_y(Vertical::Center),
    )
    .padding([3, 8])
    .style(theme::idle_badge)
    .into()
}

fn ass_color(ass: &str) -> Color {
    subtitle::ass_color_to_rgba(ass)
        .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
        .unwrap_or(Color::WHITE)
}

fn setup_assemblyai_item(state: &State) -> Element<'_, Message> {
    let show_editor = !state.has_assemblyai_key || state.editing_key;
    let icon_color = if state.key_error.is_some() {
        theme::DANGER
    } else if state.has_assemblyai_key && !state.editing_key {
        theme::SUCCESS
    } else {
        theme::FG_2
    };

    let ico = setup_icon(icons::clock(18.0, icon_color));

    if !show_editor {
        return container(
            row![
                ico,
                column![
                    text("AssemblyAI")
                        .size(14)
                        .font(theme::FONT_SANS_SEMIBOLD)
                        .color(theme::FG),
                    text("Clave guardada en tu equipo.")
                        .size(13)
                        .color(theme::MUTED),
                    row![
                        status_dot(theme::SUCCESS),
                        text("Guardada").size(13).color(theme::SUCCESS),
                    ]
                    .spacing(7)
                    .align_y(Vertical::Center),
                ]
                .spacing(4)
                .width(Length::Fill),
                ghost_button("Editar", Some(Message::StartEditKey)),
            ]
            .spacing(14)
            .align_y(Vertical::Center),
        )
        .padding([16, 0])
        .into();
    }

    let has_err = state.key_error.is_some();
    let mut actions = row![
        text_input("Pegá tu clave acá", &state.key_input)
            .on_input(Message::KeyChanged)
            .on_submit(Message::SaveKey)
            .secure(true)
            .size(14)
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::text_field(has_err)),
        secondary_button("Guardar", Some(Message::SaveKey)),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    if state.has_assemblyai_key {
        actions = actions.push(ghost_button("Cancelar", Some(Message::CancelEditKey)));
    }

    let mut body = column![
        text("AssemblyAI")
            .size(14)
            .font(theme::FONT_SANS_SEMIBOLD)
            .color(theme::FG),
        text("Necesitás una clave para transcribir. Creala gratis en assemblyai.com.")
            .size(13)
            .color(theme::MUTED),
        container(actions).padding([6, 0]),
    ]
    .spacing(3)
    .width(Length::Fill);

    if let Some(err) = &state.key_error {
        body = body.push(
            text(format!("No se pudo guardar la clave: {err}"))
                .size(12)
                .color(theme::DANGER),
        );
    }

    container(row![ico, body].spacing(14).align_y(Vertical::Top))
        .padding([16, 0])
        .into()
}

fn setup_ffmpeg_item(state: &State) -> Element<'_, Message> {
    let (ico, status_block): (Element<'_, Message>, Element<'_, Message>) = match &state.ffmpeg {
        FfmpegState::Ready { path } => (
            setup_icon(icons::check(18.0, theme::SUCCESS)),
            row![
                status_dot(theme::SUCCESS),
                text("ffmpeg listo").size(13).color(theme::SUCCESS),
                text(path)
                    .size(12)
                    .font(theme::FONT_MONO)
                    .color(theme::MUTED)
                    .wrapping(Wrapping::None),
            ]
            .spacing(7)
            .align_y(Vertical::Center)
            .into(),
        ),
        FfmpegState::Checking | FfmpegState::Unknown => (
            setup_icon(icons::loader(16.0, theme::ACCENT, state.spinner_deg)),
            row![
                icons::loader(13.0, theme::ACCENT, state.spinner_deg),
                text("Verificando ffmpeg…").size(13).color(theme::FG_2),
            ]
            .spacing(7)
            .align_y(Vertical::Center)
            .into(),
        ),
        FfmpegState::Broken { message } => {
            let banner = error_banner(
                message,
                "Sin libass y libx264 no se pueden quemar los subtítulos ni codificar los clips. Instalá una build completa de ffmpeg y volvé a verificar.",
                Some(secondary_button(
                    "Verificar de nuevo",
                    Some(Message::RefreshKey),
                )),
            );
            (
                setup_icon(icons::alert_triangle(18.0, theme::DANGER)),
                column![
                    row![
                        status_dot(theme::DANGER),
                        text("ffmpeg roto").size(13).color(theme::DANGER),
                    ]
                    .spacing(7)
                    .align_y(Vertical::Center),
                    banner,
                ]
                .spacing(10)
                .into(),
            )
        }
    };

    container(
        row![
            ico,
            column![
                text("ffmpeg")
                    .size(14)
                    .font(theme::FONT_SANS_SEMIBOLD)
                    .color(theme::FG),
                text("Necesario para recortar y renderizar los clips.")
                    .size(13)
                    .color(theme::MUTED),
                status_block,
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(14)
        .align_y(Vertical::Top),
    )
    .padding([16, 0])
    .into()
}

fn setup_reel_duration_item(state: &State) -> Element<'_, Message> {
    let ico = setup_icon(icons::clock(18.0, theme::FG_2));

    let mut choices = Row::new().spacing(8).align_y(Vertical::Center);
    for option in ReelDuration::ALL {
        let is_selected = state.reel_duration == option;
        let btn = button(
            text(option.label())
                .size(13)
                .font(if is_selected {
                    theme::FONT_SANS_SEMIBOLD
                } else {
                    theme::FONT_SANS_MEDIUM
                })
                .height(Length::Fill)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Center),
        )
        .on_press(Message::SelectReelDuration(option))
        .height(30)
        .padding([0, 12])
        .style(theme::option_btn(is_selected));
        choices = choices.push(btn);
    }

    container(
        row![
            ico,
            column![
                text("Duración de reels")
                    .size(14)
                    .font(theme::FONT_SANS_SEMIBOLD)
                    .color(theme::FG),
                text("Elegí cuánto tiempo deben durar los clips propuestos.")
                    .size(13)
                    .color(theme::MUTED),
                container(choices).padding([6, 0]),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(14)
        .align_y(Vertical::Top),
    )
    .padding([16, 0])
    .into()
}

fn setup_chatgpt_item(state: &State) -> Element<'_, Message> {
    let icon_color = if state.chatgpt.is_some() {
        theme::SUCCESS
    } else {
        theme::FG_2
    };
    let ico = setup_icon(icons::app_window(18.0, icon_color));

    let title_row = row![
        text("ChatGPT")
            .size(14)
            .font(theme::FONT_SANS_SEMIBOLD)
            .color(theme::FG),
        container(text("Opcional").size(12).color(theme::FG_2))
            .padding([2, 8])
            .style(theme::idle_badge),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    if state.signing_in {
        return container(
            row![
                ico,
                column![
                    title_row,
                    row![
                        icons::loader(13.0, theme::ACCENT, state.spinner_deg),
                        text("Conectando en el navegador…")
                            .size(13)
                            .color(theme::FG_2),
                    ]
                    .spacing(7)
                    .align_y(Vertical::Center),
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(14)
            .align_y(Vertical::Top),
        )
        .padding([16, 0])
        .into();
    }

    if let Some(account) = &state.chatgpt {
        return container(
            row![
                ico,
                column![
                    title_row,
                    row![
                        status_dot(theme::SUCCESS),
                        text(format!("Conectado · {}", account.label))
                            .size(13)
                            .color(theme::SUCCESS),
                    ]
                    .spacing(7)
                    .align_y(Vertical::Center),
                    container(animated_switch(
                        state.use_chatgpt,
                        state.use_chatgpt_progress,
                        "Usar ChatGPT para proponer los candidatos",
                        Message::ToggleUseChatGpt,
                    ))
                    .padding([4, 0]),
                ]
                .spacing(5)
                .width(Length::Fill),
                ghost_button("Desconectar", Some(Message::DisconnectChatGpt)),
            ]
            .spacing(14)
            .align_y(Vertical::Top),
        )
        .padding([16, 0])
        .into();
    }

    container(
        row![
            ico,
            column![
                title_row,
                text("Mejora la selección de candidatos con tu suscripción.")
                    .size(13)
                    .color(theme::MUTED),
                state
                    .chatgpt_error
                    .as_ref()
                    .map(|err| text(format!("No se pudo conectar: {err}"))
                        .size(12)
                        .color(theme::DANGER)),
                state
                    .chatgpt_error
                    .as_ref()
                    .map(|err| text(format!("No se pudo conectar: {err}"))
                        .size(12)
                        .color(theme::DANGER)),
                container(secondary_button("Conectar", Some(Message::SignInChatGpt)))
                    .padding([6, 0]),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(14)
        .align_y(Vertical::Top),
    )
    .padding([16, 0])
    .into()
}

// ---------------------------------------------------------------------------
// 02 · Video (Fuente)
// ---------------------------------------------------------------------------

fn video_view(state: &State) -> Element<'_, Message> {
    if let Some(err) = &state.source_error {
        let banner = error_banner(
            "No se pudo leer el video",
            err,
            Some(secondary_button(
                "Elegir otro video",
                Some(Message::PickSource),
            )),
        );
        let body = container(column![banner].max_width(640))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([20, 24]);
        let foot = content_footer_hint(
            "El video no se pudo analizar.",
            primary_button_lg("Analizar", None),
        );
        return column![body, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    if state.screen == Screen::Analyzing {
        let name = state
            .source_file_name()
            .unwrap_or_else(|| state.source_input.clone());
        let cards = column![
            file_card(&name, &state.source_input, None),
            container(
                row![
                    icons::loader(16.0, theme::ACCENT, state.spinner_deg),
                    column![
                        text("Analizando video…")
                            .size(13)
                            .font(theme::FONT_SANS_MEDIUM)
                            .color(theme::FG),
                        text("Duración, resolución, audio y resumen del recorte")
                            .size(12)
                            .color(theme::MUTED),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    progress_bar(0.0..=1.0, 0.55)
                        .length(180)
                        .girth(6)
                        .style(theme::progress_style),
                ]
                .spacing(14)
                .align_y(Vertical::Center),
            )
            .padding([16, 18])
            .style(theme::card),
        ]
        .spacing(12)
        .max_width(640);

        let body = container(cards)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([20, 24]);
        let foot = content_footer_hint(
            "Esto tarda unos segundos.",
            primary_button_lg("Analizar", None),
        );
        return column![body, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    if let Some(info) = &state.source {
        let name = state
            .source_file_name()
            .unwrap_or_else(|| info.path.display().to_string());
        let meta = format!(
            "{} · {}×{}",
            format_duration(info.duration_secs),
            info.width,
            info.height
        );

        let crop_card = container(
            column![
                text("Resumen del recorte").size(12).color(theme::MUTED),
                row![
                    text(format!("{}×{}", info.width, info.height))
                        .size(14)
                        .font(theme::FONT_MONO)
                        .color(theme::FG_2),
                    icons::arrow_right(14.0, theme::MUTED),
                    text(format!("recorte {}×{}", info.crop.w, info.crop.h))
                        .size(14)
                        .font(theme::FONT_MONO)
                        .color(theme::FG_2),
                    icons::arrow_right(14.0, theme::MUTED),
                    text(format!("salida {}×{}", render::OUT_W, render::OUT_H))
                        .size(14)
                        .font(theme::FONT_MONO_MEDIUM)
                        .color(theme::FG),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
                text("El recorte 9:16 sigue automáticamente la cara del hablante (o se centra si no hay caras).")
                    .size(13)
                    .color(theme::MUTED),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .padding([16, 18])
        .style(theme::card);

        let cards = column![
            file_card(&name, &meta, Some(&info.path.display().to_string())),
            crop_card,
        ]
        .spacing(12)
        .max_width(640);

        let scroll = scrollable(container(cards).width(Length::Fill).padding([20, 24]))
            .height(Length::Fill)
            .style(theme::scroll_style);

        let foot = content_footer_split(
            ghost_button(
                "Cambiar video",
                (!state.is_busy()).then_some(Message::PickSource),
            ),
            primary_button_lg(
                "Buscar candidatos",
                state
                    .can_find_candidates()
                    .then_some(Message::FindCandidates),
            ),
        );
        return column![scroll, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    if !state.source_input.trim().is_empty() {
        let name = state
            .source_file_name()
            .unwrap_or_else(|| state.source_input.clone());
        let cards = column![file_card(
            &name,
            "Pendiente de análisis",
            Some(&state.source_input)
        )]
        .spacing(12)
        .max_width(640);
        let body = container(cards)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([20, 24]);
        let foot = content_footer_split(
            ghost_button("Cambiar video", Some(Message::PickSource)),
            primary_button_lg(
                "Analizar",
                state.setup_complete().then_some(Message::Analyze),
            ),
        );
        return column![body, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    // Estado vacío: 02 · Fuente · sin archivo.
    let cta_action = if state.setup_complete() {
        Message::PickSource
    } else {
        Message::OpenSettings
    };
    let cta_label = if state.setup_complete() {
        "Elegir un video"
    } else {
        "Completar configuración"
    };

    empty_state(
        icons::video(26.0, theme::MUTED),
        "Elegí un video para empezar",
        "Seleccioná un archivo local desde el explorador. Todo el procesamiento pasa en tu equipo, nada se sube a la nube.",
        Some(primary_button_lg(cta_label, Some(cta_action))),
    )
}

fn file_card(name: &str, meta: &str, path: Option<&str>) -> Element<'static, Message> {
    let mut col = column![
        text("Archivo").size(12).color(theme::MUTED),
        text(name.to_string())
            .size(15)
            .font(theme::FONT_SANS_MEDIUM)
            .color(theme::FG),
        text(meta.to_string()).size(13).color(theme::MUTED),
    ]
    .spacing(4);

    if let Some(path_str) = path {
        col = col.push(
            text(path_str.to_string())
                .size(11)
                .font(theme::FONT_MONO)
                .color(theme::MUTED_2)
                .wrapping(Wrapping::None),
        );
    }

    container(col)
        .width(Length::Fill)
        .padding([16, 18])
        .style(theme::card)
        .into()
}

// ---------------------------------------------------------------------------
// 03 · Candidatos
// ---------------------------------------------------------------------------

fn candidates_view(state: &State) -> Element<'_, Message> {
    if state.screen == Screen::FindingCandidates {
        let stage_title = state
            .progress
            .map(|p| p.label())
            .unwrap_or_else(|| "Transcribiendo video…".to_string());
        let controls = row![
            secondary_button("Consola de debug", Some(Message::ToggleDebugConsole)),
            ghost_button("Cancelar", Some(Message::CancelFindCandidates)),
        ]
        .spacing(10)
        .align_y(Vertical::Center);

        return container(
            column![
                icons::loader(24.0, theme::ACCENT, state.spinner_deg),
                text(stage_title)
                    .size(17)
                    .font(theme::FONT_SANS_SEMIBOLD)
                    .color(theme::FG),
                container(
                    text("Esto depende de la duración del video. Abrí la consola de debug para seguir cada paso en vivo.")
                        .size(13)
                        .color(theme::MUTED)
                        .align_x(Horizontal::Center),
                )
                .max_width(420),
                container(
                    progress_bar(0.0..=1.0, app::progress_fraction(state.progress))
                        .length(320)
                        .girth(6)
                        .style(theme::progress_style),
                )
                .padding([8, 0]),
                controls,
            ]
            .spacing(10)
            .align_x(Horizontal::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    if let Some(err) = &state.candidates_error {
        let actions = row![
            secondary_button(
                "Reintentar",
                state
                    .can_find_candidates()
                    .then_some(Message::FindCandidates),
            ),
            secondary_button("Ver consola", Some(Message::ToggleDebugConsole)),
            ghost_button("Cambiar selector", Some(Message::ToggleSelector)),
        ]
        .spacing(8);

        let banner = error_banner(
            "La transcripción o selección falló",
            err,
            Some(actions.into()),
        );
        let body = container(column![banner].max_width(760))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([20, 24]);
        let foot = content_footer_hint(
            "No se pudieron generar candidatos.",
            primary_button_lg("Generar clips", None),
        );
        return column![body, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    if state.candidates.is_empty() {
        let (title, sub, btn_label) = if state.prepared.is_some() {
            (
                "No encontramos candidatos",
                "La transcripción terminó pero no devolvió segmentos válidos. Probá con otro video o cambiá el selector.",
                "Cambiar video",
            )
        } else {
            (
                "Todavía no hay candidatos",
                "Elegí y analizá un video primero para transcribirlo y proponer los momentos.",
                "Ir a Video",
            )
        };
        let empty = empty_state(
            icons::video(26.0, theme::MUTED),
            title,
            sub,
            Some(primary_button_lg(
                btn_label,
                Some(Message::Navigate(Step::Video)),
            )),
        );
        let foot = content_footer_hint(
            "Sin candidatos disponibles.",
            primary_button_lg("Generar clips", None),
        );
        return column![empty, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    let total = state.candidates.len();
    let selected = state.selected_count();
    let all_selected = selected == total;
    let toggle_label = if all_selected {
        "Deseleccionar todos"
    } else {
        "Seleccionar todos"
    };
    let toggle_msg = if all_selected {
        Message::SelectNoneCandidates
    } else {
        Message::SelectAllCandidates
    };

    let col_header = container(
        row![
            space::Space::new().width(36),
            text("TÍTULO Y PREVIEW")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED_2)
                .width(248),
            text("RANGO")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED_2)
                .width(168),
            text("DUR.")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED_2)
                .width(64),
            text("MOTIVO")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED_2)
                .width(Length::Fill),
            text("TRANSCRIPCIÓN")
                .size(11)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::MUTED_2)
                .width(184),
        ]
        .spacing(14)
        .align_y(Vertical::Center),
    )
    .padding([12, 26]);

    let mut rows = Column::new().spacing(10);
    for (index, candidate) in state.candidates.iter().enumerate() {
        rows = rows.push(candidate_row(state, index, candidate));
    }

    let list = scrollable(container(rows).width(Length::Fill).padding([4, 14]))
        .height(Length::Fill)
        .style(theme::scroll_style);

    let count_label = row![
        text(format!("{selected}"))
            .size(13)
            .font(theme::FONT_MONO_MEDIUM)
            .color(theme::FG),
        text(format!(" de {total} seleccionados"))
            .size(13)
            .color(theme::FG_2),
        ghost_button(toggle_label, Some(toggle_msg)),
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let cta_text = if selected > 0 {
        format!(
            "Generar {selected} clip{}",
            if selected == 1 { "" } else { "s" }
        )
    } else {
        "Generar clips".to_string()
    };

    let actions = row![
        secondary_button_lg(
            "Editar estilo de reel",
            (!state.is_busy()).then_some(Message::EditReelStyle),
        ),
        primary_button_lg_owned(cta_text, state.can_generate().then_some(Message::Generate)),
    ]
    .spacing(10)
    .align_y(Vertical::Center);

    let foot = content_footer_split(count_label.into(), actions.into());

    column![col_header, list, foot]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn candidate_row<'a>(
    state: &'a State,
    index: usize,
    candidate: &'a app::Candidate,
) -> Element<'a, Message> {
    let is_sel = candidate.selected;
    let is_playing = state.playing_candidate == Some(index);
    let is_copied = state.copied_candidate == Some(index);

    let dur_secs = candidate
        .segment
        .end_ms
        .saturating_sub(candidate.segment.start_ms) as f64
        / 1000.0;
    let range = format!(
        "{} – {}",
        timestamp(candidate.segment.start_ms),
        timestamp(candidate.segment.end_ms)
    );

    let check_box: Element<'_, Message> = if is_sel {
        container(icons::check(11.0, theme::ACCENT_ON))
            .width(18)
            .height(18)
            .center_x(18)
            .center_y(18)
            .style(theme::checkbox_indicator(true))
            .into()
    } else {
        container(space::Space::new())
            .width(18)
            .height(18)
            .style(theme::checkbox_indicator(false))
            .into()
    };

    let check_hit = button(
        container(check_box)
            .width(36)
            .padding([4, 0])
            .align_x(Horizontal::Center),
    )
    .on_press(Message::ToggleCandidate(index))
    .padding(0)
    .style(theme::switch_hit_btn);

    // 1. Título arriba (con lápiz de edición inline) + Preview del video abajo.
    let title_header: Element<'_, Message> = if state.editing_candidate_title == Some(index) {
        let input = text_input("Título arriba del reel…", &state.candidate_title_input)
            .id(app::CANDIDATE_TITLE_INPUT_ID)
            .on_input(Message::CandidateTitleChanged)
            .on_submit(Message::SaveCandidateTitle)
            .size(13)
            .padding([6, 8])
            .width(Length::Fill)
            .style(theme::text_field(false));
        let actions = row![
            secondary_button("Guardar", Some(Message::SaveCandidateTitle)),
            ghost_button("Cancelar", Some(Message::CancelEditCandidateTitle)),
        ]
        .spacing(6)
        .align_y(Vertical::Center);
        column![input, actions]
            .spacing(6)
            .width(Length::Fill)
            .into()
    } else {
        let is_empty = candidate.segment.title.trim().is_empty();
        let display_title = if is_empty {
            "Sin título"
        } else {
            candidate.segment.title.as_str()
        };
        let title_color = if is_empty {
            theme::MUTED_2
        } else if is_sel {
            theme::FG
        } else {
            theme::FG_2
        };
        let title_clickable = container(
            mouse_area(
                text(display_title)
                    .size(15)
                    .font(if is_sel && !is_empty {
                        theme::FONT_SANS_SEMIBOLD
                    } else {
                        theme::FONT_SANS_MEDIUM
                    })
                    .color(title_color)
                    .wrapping(Wrapping::Word),
            )
            .on_press(Message::ToggleCandidate(index)),
        )
        .width(Length::Fill);

        let edit_btn = button(
            container(icons::pencil(13.0, theme::MUTED))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .on_press(Message::StartEditCandidateTitle(index))
        .width(26)
        .height(26)
        .padding(0)
        .style(theme::icon_btn);

        row![title_clickable, edit_btn]
            .spacing(6)
            .align_y(Vertical::Top)
            .width(Length::Fill)
            .into()
    };

    let frame_visual: Element<'_, Message> = if let Some(handle) = candidate.preview_frame() {
        image(handle.clone())
            .width(app::PREVIEW_W)
            .height(app::PREVIEW_H)
            .into()
    } else {
        container(icons::video(22.0, theme::MUTED_2))
            .width(app::PREVIEW_W)
            .height(app::PREVIEW_H)
            .center_x(app::PREVIEW_W)
            .center_y(app::PREVIEW_H)
            .into()
    };

    let play_badge = button(
        row![
            if is_playing {
                icons::stop(10.0, theme::ACCENT_ON)
            } else {
                icons::play(10.0, theme::ACCENT_ON)
            },
            text(if is_playing { "Detener" } else { "Preview" })
                .size(11)
                .font(theme::FONT_SANS_MEDIUM)
                .color(theme::FG),
        ]
        .spacing(5)
        .align_y(Vertical::Center),
    )
    .on_press(Message::TogglePreview(index))
    .padding([4, 9])
    .style(theme::preview_overlay_btn(is_playing));

    let preview_box = mouse_area(
        container(
            stack![
                frame_visual,
                container(play_badge)
                    .width(app::PREVIEW_W)
                    .height(app::PREVIEW_H)
                    .padding(8)
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Bottom),
            ]
            .width(app::PREVIEW_W)
            .height(app::PREVIEW_H),
        )
        .width(app::PREVIEW_W)
        .height(app::PREVIEW_H)
        .clip(true)
        .style(theme::preview_frame_box),
    )
    .on_press(Message::TogglePreview(index));

    let title_and_preview = column![title_header, preview_box].spacing(8).width(248);

    // 2. Rango y duración.
    let range_col = container(
        text(range)
            .size(13)
            .font(theme::FONT_MONO)
            .color(theme::FG_2)
            .wrapping(Wrapping::None),
    )
    .width(168)
    .padding([4, 0]);

    let dur_col = container(
        text(format!("{dur_secs:.0} s"))
            .size(13)
            .font(theme::FONT_MONO)
            .color(theme::MUTED)
            .wrapping(Wrapping::None),
    )
    .width(64)
    .padding([4, 0]);

    // 3. Motivo en un textbox amplio que muestra todo el texto sin recortar.
    let reason_box = container(
        text(&candidate.segment.reason)
            .size(13)
            .color(theme::FG_2)
            .wrapping(Wrapping::Word),
    )
    .width(Length::Fill)
    .padding([10, 12])
    .style(theme::reason_box);

    // 4. Columna "Copiar transcripción".
    let copy_btn_content = if is_copied {
        row![
            icons::check(13.0, theme::SUCCESS),
            text("¡Copiada!")
                .size(12)
                .font(theme::FONT_SANS_MEDIUM)
                .color(theme::SUCCESS),
        ]
        .spacing(6)
        .align_y(Vertical::Center)
    } else {
        row![
            icons::copy(13.0, theme::FG_2),
            text("Copiar transcripción")
                .size(12)
                .font(theme::FONT_SANS_MEDIUM)
                .color(theme::FG),
        ]
        .spacing(6)
        .align_y(Vertical::Center)
    };

    let copy_col = container(
        button(container(copy_btn_content).center_y(Length::Fill))
            .on_press(Message::CopyCandidateTranscript(index))
            .height(32)
            .padding([0, 12])
            .style(theme::secondary_btn),
    )
    .width(184)
    .align_y(Vertical::Top);

    let content = row![
        check_hit,
        title_and_preview,
        range_col,
        dur_col,
        reason_box,
        copy_col,
    ]
    .spacing(14)
    .align_y(Vertical::Top)
    .width(Length::Fill);

    container(content)
        .width(Length::Fill)
        .padding([14, 12])
        .style(theme::candidate_row_card(is_sel))
        .into()
}

// ---------------------------------------------------------------------------
// 04 · Render (Trabajando)
// ---------------------------------------------------------------------------

fn render_view(state: &State) -> Element<'_, Message> {
    if let Some(err) = &state.render_error {
        let mut actions = Row::new()
            .spacing(8)
            .push(primary_button(
                "Reintentar",
                state.can_generate().then_some(Message::Generate),
            ))
            .push(ghost_button(
                "Volver a candidatos",
                Some(Message::BackToCandidates),
            ));
        if !state.clips.is_empty() {
            actions = actions.push(ghost_button(
                "Ver clips terminados",
                Some(Message::Navigate(Step::Clips)),
            ));
        }

        let banner = error_banner("No se pudo completar el render", err, Some(actions.into()));
        let body = container(column![banner].max_width(640))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([20, 24]);
        let foot = content_footer_only_hint(
            "El MVP no tiene cancelación: podés reintentar o volver a los candidatos.",
        );
        return column![body, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    if state.screen == Screen::Working {
        let (done, total) = match state.progress {
            Some(Progress::Rendering { done, total }) => (done, total),
            _ => (0, state.render_queue.len().max(1)),
        };
        let current_num = (done + 1).min(total.max(1));
        let ratio = if total == 0 {
            0.0
        } else {
            (done as f32 / total as f32).clamp(0.05, 1.0)
        };

        let mut pane_col = column![
            container(
                column![
                    text("Progreso").size(12).color(theme::MUTED),
                    text(format!("Renderizando {current_num} de {total}"))
                        .size(17)
                        .font(theme::FONT_SANS_MEDIUM)
                        .color(theme::FG),
                    container(
                        progress_bar(0.0..=1.0, ratio)
                            .girth(6)
                            .style(theme::progress_style),
                    )
                    .padding([6, 0]),
                ]
                .spacing(6),
            )
            .width(Length::Fill)
            .padding([16, 18])
            .style(theme::card),
        ]
        .spacing(12)
        .max_width(640);

        if let Some(current) = state.render_queue.get(done) {
            let dur = current.end_ms.saturating_sub(current.start_ms) as f64 / 1000.0;
            pane_col = pane_col.push(
                container(
                    row![
                        icons::loader(16.0, theme::ACCENT, state.spinner_deg),
                        column![
                            text("Clip actual").size(12).color(theme::MUTED),
                            text(&current.title)
                                .size(15)
                                .font(theme::FONT_SANS_MEDIUM)
                                .color(theme::FG)
                                .wrapping(Wrapping::None),
                            text(format!(
                                "{} – {} · {dur:.0} s",
                                timestamp(current.start_ms),
                                timestamp(current.end_ms)
                            ))
                            .size(13)
                            .font(theme::FONT_MONO)
                            .color(theme::MUTED),
                        ]
                        .spacing(3)
                        .width(Length::Fill)
                        .clip(true),
                    ]
                    .spacing(14)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fill)
                .padding([16, 18])
                .style(theme::card),
            );
        }

        if !state.render_queue.is_empty() {
            let mut queue_list = Column::new().spacing(4);
            for (idx, seg) in state.render_queue.iter().enumerate() {
                let is_current = idx == done;
                let is_finished = idx < done;

                let indicator: Element<'_, Message> = if is_finished {
                    status_dot(theme::SUCCESS)
                } else if is_current {
                    icons::loader(12.0, theme::ACCENT, state.spinner_deg).into()
                } else {
                    status_dot(theme::MUTED_2)
                };

                let title_color = if is_current {
                    theme::FG
                } else if is_finished {
                    theme::FG_2
                } else {
                    theme::MUTED
                };

                let time_color = if is_finished || is_current {
                    theme::MUTED
                } else {
                    theme::MUTED_2
                };

                queue_list = queue_list.push(
                    container(
                        row![
                            indicator,
                            container(
                                text(format!("{} · {}", idx + 1, seg.title))
                                    .size(13)
                                    .color(title_color)
                                    .wrapping(Wrapping::None),
                            )
                            .width(Length::Fill)
                            .clip(true),
                            text(format!(
                                "{} – {}",
                                timestamp(seg.start_ms),
                                timestamp(seg.end_ms)
                            ))
                            .size(12)
                            .font(theme::FONT_MONO)
                            .color(time_color),
                        ]
                        .spacing(10)
                        .align_y(Vertical::Center),
                    )
                    .padding([7, 10])
                    .style(theme::queue_row(is_current)),
                );
            }

            pane_col = pane_col.push(
                column![
                    text("Cola de clips").size(12).color(theme::MUTED),
                    queue_list,
                ]
                .spacing(8),
            );
        }

        let scroll = scrollable(container(pane_col).width(Length::Fill).padding([20, 24]))
            .height(Length::Fill)
            .style(theme::scroll_style);

        return column![
            scroll,
            content_footer_only_hint("El render continúa en segundo plano."),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    if !state.clips.is_empty() {
        let card = container(
            column![
                text("Estado").size(12).color(theme::MUTED),
                row![
                    status_dot(theme::SUCCESS),
                    text(format!(
                        "{} clip(s) renderizados sin errores",
                        state.clips.len()
                    ))
                    .size(15)
                    .font(theme::FONT_SANS_MEDIUM)
                    .color(theme::FG),
                ]
                .spacing(8)
                .align_y(Vertical::Center),
                text(
                    "Podés abrirlos en el paso Clips o volver a Candidatos para generar otro lote."
                )
                .size(13)
                .color(theme::MUTED),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .max_width(640)
        .padding([16, 18])
        .style(theme::card);

        let body = container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([20, 24]);
        let foot = content_footer_split(
            secondary_button("Volver a candidatos", Some(Message::BackToCandidates)),
            primary_button_lg("Ver clips", Some(Message::Navigate(Step::Clips))),
        );
        return column![body, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    let next_step = if !state.candidates.is_empty() {
        Step::Candidates
    } else {
        Step::Video
    };
    let next_label = if !state.candidates.is_empty() {
        "Elegir candidatos"
    } else {
        "Elegir un video"
    };
    let empty = empty_state(
        icons::video(26.0, theme::MUTED),
        "Sin cola de render",
        "Seleccioná los candidatos que quieras exportar y tocá Generar clips.",
        Some(primary_button_lg(
            next_label,
            Some(Message::Navigate(next_step)),
        )),
    );
    column![
        empty,
        content_footer_only_hint("El render arranca cuando confirmás tu selección."),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

// ---------------------------------------------------------------------------
// 05 · Clips listos
// ---------------------------------------------------------------------------

fn clips_view(state: &State) -> Element<'_, Message> {
    if state.clips.is_empty() {
        let cta = if state.prepared.is_some() {
            primary_button_lg("Volver a candidatos", Some(Message::BackToCandidates))
        } else {
            primary_button_lg("Elegir un video", Some(Message::Navigate(Step::Video)))
        };
        let empty = empty_state(
            icons::video(26.0, theme::MUTED),
            "No hay clips todavía",
            "Elegí candidatos y renderizá para generarlos.",
            Some(cta),
        );
        let foot = content_footer_hint(
            "Sin clips en esta sesión.",
            secondary_button("Abrir carpeta", Some(Message::OpenClipsFolder)),
        );
        return column![empty, foot]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    let out = app::output_dir();

    let head = container(
        row![
            row![
                text("Guardados en ").size(13).color(theme::MUTED),
                text(out)
                    .size(12)
                    .font(theme::FONT_MONO)
                    .color(theme::FG_2)
                    .wrapping(Wrapping::None),
            ]
            .align_y(Vertical::Center)
            .width(Length::Fill)
            .clip(true),
            ghost_button("Nuevo video", (!state.is_busy()).then_some(Message::Reset)),
        ]
        .spacing(16)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding([14, 24]);

    let mut grid = Column::new().spacing(12);
    let mut index = 0;
    while index < state.clips.len() {
        let left = clip_card(index + 1, &state.clips[index]);
        let right: Element<'_, Message> = if let Some(second) = state.clips.get(index + 1) {
            clip_card(index + 2, second)
        } else {
            space::Space::new().width(Length::Fill).into()
        };
        grid = grid.push(row![left, right].spacing(12).width(Length::Fill));
        index += 2;
    }

    let scroll = scrollable(container(grid).width(Length::Fill).padding([4, 24]))
        .height(Length::Fill)
        .style(theme::scroll_style);

    let left_action = if state.prepared.is_some() {
        secondary_button("Volver a candidatos", Some(Message::BackToCandidates))
    } else {
        secondary_button("Elegir otro video", Some(Message::Reset))
    };

    let foot = content_footer_split(
        left_action,
        primary_button_lg("Abrir carpeta", Some(Message::OpenClipsFolder)),
    );

    column![head, scroll, foot]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn clip_card(number: usize, clip: &freereels::model::Clip) -> Element<'_, Message> {
    let range = format!("{} – {}", timestamp(clip.start_ms), timestamp(clip.end_ms));
    container(
        column![
            text(format!("{number:02} · {}", clip.title))
                .size(14)
                .font(theme::FONT_SANS_SEMIBOLD)
                .color(theme::FG)
                .wrapping(Wrapping::None),
            row![
                text(format!("{:.0} s", clip.duration_secs))
                    .size(12)
                    .color(theme::MUTED),
                text(range)
                    .size(12)
                    .font(theme::FONT_MONO)
                    .color(theme::MUTED),
            ]
            .spacing(12),
            text(&clip.path)
                .size(11)
                .font(theme::FONT_MONO)
                .color(theme::MUTED_2)
                .wrapping(Wrapping::None),
        ]
        .spacing(6)
        .width(Length::Fill)
        .clip(true),
    )
    .width(Length::Fill)
    .padding([14, 16])
    .style(theme::card)
    .into()
}

// ---------------------------------------------------------------------------
// Bloques reutilizables del sistema de diseño
// ---------------------------------------------------------------------------

fn content_footer_hint<'a>(hint: &'a str, cta: Element<'a, Message>) -> Element<'a, Message> {
    content_footer_split(text(hint).size(12).color(theme::MUTED).into(), cta)
}

fn content_footer_only_hint(hint: &str) -> Element<'_, Message> {
    container(text(hint).size(12).color(theme::MUTED))
        .width(Length::Fill)
        .padding([14, 24])
        .into()
}

fn content_footer_split<'a>(
    left: Element<'a, Message>,
    right: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        row![left, space::horizontal(), right]
            .spacing(16)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding([12, 24])
    .into()
}

fn empty_state<'a>(
    icon: impl Into<Element<'a, Message>>,
    title: &'a str,
    subtitle: &'a str,
    cta: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut col = column![
        container(icon)
            .width(56)
            .height(56)
            .center_x(56)
            .center_y(56)
            .style(theme::empty_icon_box),
        text(title)
            .size(17)
            .font(theme::FONT_SANS_SEMIBOLD)
            .color(theme::FG),
        container(
            text(subtitle)
                .size(13)
                .color(theme::MUTED)
                .align_x(Horizontal::Center),
        )
        .max_width(380),
    ]
    .spacing(8)
    .align_x(Horizontal::Center);

    if let Some(button_el) = cta {
        col = col.push(container(button_el).padding([10, 0]));
    }

    container(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(40)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
}

fn error_banner<'a>(
    title: &'a str,
    copy: &'a str,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut body = column![
        text(title)
            .size(13)
            .font(theme::FONT_SANS_SEMIBOLD)
            .color(theme::FG),
        text(copy).size(13).color(theme::FG_2),
    ]
    .spacing(3)
    .width(Length::Fill);

    if let Some(action_el) = action {
        body = body.push(container(action_el).padding([6, 0]));
    }

    container(
        row![
            container(icons::alert_circle(16.0, theme::DANGER)).padding([2, 0]),
            body,
        ]
        .spacing(11)
        .align_y(Vertical::Top),
    )
    .width(Length::Fill)
    .padding([13, 15])
    .style(theme::error_banner)
    .into()
}

fn setup_icon<'a>(icon: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(icon)
        .width(34)
        .height(34)
        .center_x(34)
        .center_y(34)
        .style(theme::setup_icon_box)
        .into()
}

fn status_dot(color: Color) -> Element<'static, Message> {
    container(space::Space::new())
        .width(8)
        .height(8)
        .style(theme::dot(color))
        .into()
}

fn hline() -> Element<'static, Message> {
    container(space::Space::new())
        .width(Length::Fill)
        .height(1)
        .style(theme::divider)
        .into()
}

fn primary_button(label: &str, on_press: Option<Message>) -> Element<'_, Message> {
    button(
        text(label)
            .size(13)
            .font(theme::FONT_SANS_SEMIBOLD)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .on_press_maybe(on_press)
    .height(30)
    .padding([0, 14])
    .style(theme::primary_btn)
    .into()
}

fn primary_button_lg(label: &str, on_press: Option<Message>) -> Element<'_, Message> {
    button(
        text(label)
            .size(14)
            .font(theme::FONT_SANS_SEMIBOLD)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .on_press_maybe(on_press)
    .height(36)
    .padding([0, 20])
    .style(theme::primary_btn)
    .into()
}

fn primary_button_lg_owned(label: String, on_press: Option<Message>) -> Element<'static, Message> {
    button(
        text(label)
            .size(14)
            .font(theme::FONT_SANS_SEMIBOLD)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .on_press_maybe(on_press)
    .height(36)
    .padding([0, 20])
    .style(theme::primary_btn)
    .into()
}

fn secondary_button(label: &str, on_press: Option<Message>) -> Element<'_, Message> {
    button(
        text(label)
            .size(13)
            .font(theme::FONT_SANS_MEDIUM)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .on_press_maybe(on_press)
    .height(30)
    .padding([0, 14])
    .style(theme::secondary_btn)
    .into()
}

fn secondary_button_lg(label: &str, on_press: Option<Message>) -> Element<'_, Message> {
    button(
        text(label)
            .size(14)
            .font(theme::FONT_SANS_MEDIUM)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .on_press_maybe(on_press)
    .height(36)
    .padding([0, 18])
    .style(theme::secondary_btn)
    .into()
}

fn ghost_button(label: &str, on_press: Option<Message>) -> Element<'_, Message> {
    button(
        text(label)
            .size(13)
            .font(theme::FONT_SANS_MEDIUM)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
    )
    .on_press_maybe(on_press)
    .height(30)
    .padding([0, 10])
    .style(theme::ghost_btn)
    .into()
}

/// Switch de 38×22 px (canvas `.switch`) con transición suave de color y thumb.
fn animated_switch<'a>(
    toggled: bool,
    progress: f32,
    label: &'a str,
    on_toggle: impl Fn(bool) -> Message,
) -> Element<'a, Message> {
    let t = progress.clamp(0.0, 1.0);
    let thumb_x = 3.0 + t * 16.0;
    let thumb = container(space::Space::new())
        .width(16)
        .height(16)
        .style(theme::switch_thumb);
    let track = container(pin(thumb).x(thumb_x).y(3.0))
        .width(38)
        .height(22)
        .style(theme::switch_track(t));

    button(
        row![track, text(label).size(13).color(theme::FG_2)]
            .spacing(10)
            .align_y(Vertical::Center),
    )
    .on_press(on_toggle(!toggled))
    .padding(0)
    .style(theme::switch_hit_btn)
    .into()
}

/// `mm:ss` (o `hh:mm:ss` si supera una hora) para rangos y colas.
fn timestamp(ms: u64) -> String {
    format_duration((ms / 1000) as f64)
}

fn format_duration(secs: f64) -> String {
    let total = secs.round().max(0.0) as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let rem = total % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

// ---------------------------------------------------------------------------
// Consola de Debug · Modal multiplataforma (macOS & Windows)
// ---------------------------------------------------------------------------

fn debug_console_modal(state: &State) -> Element<'_, Message> {
    let entries = log::entries();
    let subtitle_meta = format!(
        "v{} · {}/{} · {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        paths::log_file().display()
    );

    let head = container(
        row![
            column![
                row![
                    icons::terminal(16.0, theme::ACCENT),
                    text("Consola de debug")
                        .size(18)
                        .font(theme::FONT_SANS_SEMIBOLD)
                        .color(theme::FG),
                ]
                .spacing(9)
                .align_y(Vertical::Center),
                text(subtitle_meta)
                    .size(11)
                    .font(theme::FONT_MONO)
                    .color(theme::MUTED),
            ]
            .spacing(4)
            .width(Length::Fill),
            button(
                container(icons::x_close(15.0, theme::FG_2))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill),
            )
            .on_press(Message::CloseDebugConsole)
            .width(28)
            .height(28)
            .padding(0)
            .style(theme::icon_btn),
        ]
        .spacing(12)
        .align_y(Vertical::Top),
    )
    .padding([16, 22]);

    let log_content: Element<'_, Message> = if entries.is_empty() {
        container(
            text("Sin eventos registrados en esta sesión.")
                .size(12)
                .font(theme::FONT_MONO)
                .color(theme::MUTED_2),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else {
        let mut lines = Column::new().spacing(5).width(Length::Fill);
        for entry in &entries {
            let (lvl_color, msg_color) = match entry.level {
                LogLevel::Info => (theme::ACCENT, theme::FG_2),
                LogLevel::Warn => (theme::WARNING, theme::FG),
                LogLevel::Error => (theme::DANGER, theme::DANGER),
            };
            let stamp = format!(
                "{} +{:>5.1}s",
                entry.timestamp,
                entry.elapsed_ms as f64 / 1000.0
            );
            lines = lines.push(
                row![
                    text(stamp)
                        .size(11)
                        .font(theme::FONT_MONO)
                        .color(theme::MUTED_2)
                        .wrapping(Wrapping::None),
                    text(format!("{:<5}", entry.level.tag()))
                        .size(11)
                        .font(theme::FONT_MONO_MEDIUM)
                        .color(lvl_color)
                        .wrapping(Wrapping::None),
                    text(entry.message.clone())
                        .size(12)
                        .font(theme::FONT_MONO)
                        .color(msg_color)
                        .width(Length::Fill)
                        .wrapping(Wrapping::WordOrGlyph),
                ]
                .spacing(10)
                .align_y(Vertical::Top),
            );
        }
        scrollable(container(lines).width(Length::Fill).padding([12, 14]))
            .width(Length::Fill)
            .height(Length::Fill)
            .anchor_bottom()
            .style(theme::scroll_style)
            .into()
    };

    let body = container(
        container(log_content)
            .width(Length::Fill)
            .height(400)
            .style(theme::debug_log_well),
    )
    .width(Length::Fill)
    .padding([14, 22]);

    let foot_left: Element<'_, Message> = if state.debug_logs_copied {
        row![
            status_dot(theme::SUCCESS),
            text("Logs copiados al portapapeles.")
                .size(12)
                .color(theme::SUCCESS),
        ]
        .spacing(7)
        .align_y(Vertical::Center)
        .into()
    } else {
        text(format!("{} evento(s) en sesión", entries.len()))
            .size(12)
            .font(theme::FONT_MONO)
            .color(theme::MUTED)
            .into()
    };

    let copy_label = if state.debug_logs_copied {
        "Copiado"
    } else {
        "Copiar logs"
    };

    let foot = container(
        row![
            foot_left,
            space::horizontal(),
            ghost_button(
                "Limpiar",
                (!entries.is_empty()).then_some(Message::ClearDebugLogs),
            ),
            secondary_button("Abrir carpeta", Some(Message::OpenLogsFolder)),
            secondary_button(copy_label, Some(Message::CopyDebugLogs)),
            primary_button("Cerrar", Some(Message::CloseDebugConsole)),
        ]
        .spacing(8)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding([12, 22]);

    let dialog = opaque(
        container(column![head, hline(), body, hline(), foot])
            .max_width(860)
            .style(theme::modal_sheet),
    );

    let backdrop = mouse_area(
        container(space::Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::modal_backdrop),
    )
    .on_press(Message::CloseDebugConsole);

    stack![
        backdrop,
        container(dialog)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(24)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
