//! Tema visual dark-first de FreeReels.
//!
//! Superficies sólidas, un solo accent (`#0A84FF`), verde reservado a «listo»
//! y rojo reservado a error.

use freereels::app::State;
use iced::font::{Family, Font, Weight};
use iced::theme::Palette;
use iced::widget::{
    button, container, overlay, pick_list, progress_bar, scrollable, slider, text_input,
};
use iced::{Background, Border, Color, Shadow, Theme, border};

// ---------------------------------------------------------------------------
// Fuentes embebidas (OFL 1.1)
// ---------------------------------------------------------------------------

pub const INTER_BYTES: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
pub const JETBRAINS_MONO_BYTES: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");

pub const FONT_SANS: Font = Font::with_name("Inter");
pub const FONT_SANS_MEDIUM: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Medium,
    ..Font::DEFAULT
};
pub const FONT_SANS_SEMIBOLD: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Semibold,
    ..Font::DEFAULT
};
pub const FONT_MONO: Font = Font::with_name("JetBrains Mono");
pub const FONT_MONO_MEDIUM: Font = Font {
    family: Family::Name("JetBrains Mono"),
    weight: Weight::Medium,
    ..Font::DEFAULT
};

// Tipografías reales de los presets de subtítulos (nombre tipográfico ID 16 de cada TTF).
pub const FONT_CAPTION_BOLD: Font = Font {
    family: Family::Name("THE BOLD FONT"),
    weight: Weight::Bold,
    ..Font::DEFAULT
};
pub const FONT_CAPTION_TIKTOK: Font = Font {
    family: Family::Name("TikTok Sans"),
    weight: Weight::Bold,
    ..Font::DEFAULT
};

// ---------------------------------------------------------------------------
// Tokens de color (free-reels-handoff.md §1)
// ---------------------------------------------------------------------------

pub const BG: Color = Color::from_rgb8(0x1E, 0x1E, 0x1E);
pub const SURFACE: Color = Color::from_rgb8(0x28, 0x28, 0x28);
pub const SURFACE_2: Color = Color::from_rgb8(0x2C, 0x2C, 0x2E);
pub const SURFACE_3: Color = Color::from_rgb8(0x33, 0x33, 0x37);
pub const SEP: Color = Color::from_rgb8(0x3A, 0x3A, 0x3C);
pub const SEP_STRONG: Color = Color::from_rgb8(0x4B, 0x4B, 0x4E);

pub const FG: Color = Color::from_rgb8(0xF5, 0xF5, 0xF7);
pub const FG_2: Color = Color::from_rgb8(0xA1, 0xA1, 0xA6);
pub const MUTED: Color = Color::from_rgb8(0x86, 0x86, 0x8B);
pub const MUTED_2: Color = Color::from_rgb8(0x6E, 0x6E, 0x73);

pub const ACCENT: Color = Color::from_rgb8(0x0A, 0x84, 0xFF);
pub const ACCENT_HOVER: Color = Color::from_rgb8(0x1A, 0x8C, 0xFF);
pub const ACCENT_ACTIVE: Color = Color::from_rgb8(0x09, 0x70, 0xD6);
pub const ACCENT_ON: Color = Color::WHITE;
pub const ACCENT_SOFT: Color = Color {
    r: 10.0 / 255.0,
    g: 132.0 / 255.0,
    b: 1.0,
    a: 0.16,
};
pub const ACCENT_SOFT_2: Color = Color {
    r: 10.0 / 255.0,
    g: 132.0 / 255.0,
    b: 1.0,
    a: 0.26,
};

pub const SUCCESS: Color = Color::from_rgb8(0x30, 0xD1, 0x58);
pub const WARNING: Color = Color::from_rgb8(0xFF, 0xD6, 0x0A);
pub const DANGER: Color = Color::from_rgb8(0xFF, 0x45, 0x3A);
pub const DANGER_SOFT: Color = Color {
    r: 1.0,
    g: 69.0 / 255.0,
    b: 58.0 / 255.0,
    a: 0.13,
};
pub const DANGER_BORDER: Color = Color {
    r: 1.0,
    g: 69.0 / 255.0,
    b: 58.0 / 255.0,
    a: 0.35,
};

// Radios del sistema: 6 controles · 8 filas/banners · 10 cards.
pub const RADIUS_CONTROL: f32 = 6.0;
pub const RADIUS_STEP: f32 = 7.0;
pub const RADIUS_ROW: f32 = 8.0;
pub const RADIUS_CARD: f32 = 10.0;

pub fn app_theme(_state: &State) -> Theme {
    Theme::custom(
        "FreeReels",
        Palette {
            background: BG,
            text: FG,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARNING,
            danger: DANGER,
        },
    )
}

// ---------------------------------------------------------------------------
// Contenedores y superficies
// ---------------------------------------------------------------------------

pub fn window_bg(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG)),
        text_color: Some(FG),
        ..container::Style::default()
    }
}

pub fn sidebar_bg(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        ..container::Style::default()
    }
}

pub fn divider(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SEP)),
        ..container::Style::default()
    }
}

pub fn card(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_2)),
        border: border::rounded(RADIUS_CARD),
        ..container::Style::default()
    }
}

pub fn setup_icon_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_2)),
        border: border::rounded(RADIUS_ROW),
        ..container::Style::default()
    }
}

pub fn empty_icon_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_2)),
        border: border::rounded(14.0),
        ..container::Style::default()
    }
}

pub fn step_badge(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_3)),
        border: border::rounded(5.0),
        ..container::Style::default()
    }
}

pub fn idle_badge(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_3)),
        border: border::rounded(5.0),
        text_color: Some(FG_2),
        ..container::Style::default()
    }
}

pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: border::rounded(99.0),
        ..container::Style::default()
    }
}

pub fn queue_row(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: active.then_some(Background::Color(ACCENT_SOFT)),
        border: border::rounded(RADIUS_CONTROL),
        ..container::Style::default()
    }
}

pub fn checkbox_indicator(checked: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        if checked {
            container::Style {
                background: Some(Background::Color(ACCENT)),
                border: Border {
                    color: ACCENT,
                    width: 1.5,
                    radius: 5.0.into(),
                },
                ..container::Style::default()
            }
        } else {
            container::Style {
                background: None,
                border: Border {
                    color: MUTED_2,
                    width: 1.5,
                    radius: 5.0.into(),
                },
                ..container::Style::default()
            }
        }
    }
}

pub fn error_banner(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(DANGER_SOFT)),
        border: Border {
            color: DANGER_BORDER,
            width: 1.0,
            radius: RADIUS_ROW.into(),
        },
        ..container::Style::default()
    }
}

pub fn modal_backdrop(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.62))),
        ..container::Style::default()
    }
}

pub fn modal_sheet(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: Border {
            color: SEP,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
            offset: iced::Vector::new(0.0, 18.0),
            blur_radius: 48.0,
        },
        ..container::Style::default()
    }
}

pub fn icon_btn(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(SURFACE_2)),
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: FG_2,
        border: border::rounded(RADIUS_CONTROL),
        shadow: Shadow::default(),
        snap: true,
    }
}

// ---------------------------------------------------------------------------
// Botones
// ---------------------------------------------------------------------------

pub fn primary_btn(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(ACCENT)),
        text_color: ACCENT_ON,
        border: border::rounded(RADIUS_CONTROL),
        shadow: Shadow::default(),
        snap: true,
    };
    match status {
        button::Status::Active => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(ACCENT_HOVER)),
            ..base
        },
        button::Status::Pressed => button::Style {
            background: Some(Background::Color(ACCENT_ACTIVE)),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(SURFACE_3)),
            text_color: MUTED_2,
            ..base
        },
    }
}

pub fn secondary_btn(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: Some(Background::Color(SURFACE_2)),
        text_color: FG,
        border: Border {
            color: SEP_STRONG,
            width: 1.0,
            radius: RADIUS_CONTROL.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    };
    match status {
        button::Status::Active => base,
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(SURFACE_3)),
            ..base
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(SURFACE_2)),
            text_color: MUTED_2,
            border: Border {
                color: SEP,
                width: 1.0,
                radius: RADIUS_CONTROL.into(),
            },
            ..base
        },
    }
}

pub fn ghost_btn(_theme: &Theme, status: button::Status) -> button::Style {
    let base = button::Style {
        background: None,
        text_color: ACCENT,
        border: border::rounded(RADIUS_CONTROL),
        shadow: Shadow::default(),
        snap: true,
    };
    match status {
        button::Status::Active => base,
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(ACCENT_SOFT)),
            ..base
        },
        button::Status::Disabled => button::Style {
            text_color: MUTED_2,
            ..base
        },
    }
}

pub fn chip_btn(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => SURFACE_3,
        _ => SURFACE_2,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: FG_2,
        border: border::rounded(RADIUS_CONTROL),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn option_btn(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        if selected {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => ACCENT_SOFT_2,
                _ => ACCENT_SOFT,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: FG,
                border: Border {
                    color: ACCENT,
                    width: 1.0,
                    radius: RADIUS_CONTROL.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            secondary_btn(_theme, status)
        }
    }
}

pub fn step_btn(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        if matches!(status, button::Status::Disabled) && !active {
            return button::Style {
                background: None,
                text_color: MUTED_2,
                border: border::rounded(RADIUS_STEP),
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let bg = if active {
            Some(Background::Color(SURFACE_3))
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Some(Background::Color(SURFACE_2))
                }
                _ => None,
            }
        };
        button::Style {
            background: bg,
            text_color: if active { FG } else { FG_2 },
            border: border::rounded(RADIUS_STEP),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn candidate_row_card(selected: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if selected {
            ACCENT_SOFT
        } else {
            SURFACE
        })),
        border: Border {
            color: if selected {
                Color::from_rgba(10.0 / 255.0, 132.0 / 255.0, 1.0, 0.35)
            } else {
                SEP
            },
            width: 1.0,
            radius: RADIUS_CARD.into(),
        },
        ..container::Style::default()
    }
}

pub fn reason_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_2)),
        border: Border {
            color: SEP_STRONG,
            width: 1.0,
            radius: RADIUS_ROW.into(),
        },
        ..container::Style::default()
    }
}

pub fn preview_frame_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x12, 0x12, 0x14))),
        border: Border {
            color: SEP_STRONG,
            width: 1.0,
            radius: RADIUS_CONTROL.into(),
        },
        ..container::Style::default()
    }
}

pub fn debug_log_well(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x14, 0x14, 0x16))),
        border: Border {
            color: SEP,
            width: 1.0,
            radius: RADIUS_ROW.into(),
        },
        ..container::Style::default()
    }
}

pub fn style_preview_stage(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x10, 0x10, 0x13))),
        border: Border {
            color: SEP_STRONG,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: iced::Vector::new(0.0, 10.0),
            blur_radius: 26.0,
        },
        ..container::Style::default()
    }
}

pub fn preview_scrim(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.22))),
        ..container::Style::default()
    }
}

pub fn caption_pill(bg: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(bg)),
        border: border::rounded(radius),
        ..container::Style::default()
    }
}

pub fn color_swatch(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, 0.24),
            width: 1.0,
            radius: 99.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn preview_overlay_btn(playing: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let bg = match (playing, status) {
            (true, _) => Color::from_rgba(10.0 / 255.0, 132.0 / 255.0, 1.0, 0.88),
            (false, button::Status::Hovered | button::Status::Pressed) => {
                Color::from_rgba(0.0, 0.0, 0.0, 0.82)
            }
            (false, _) => Color::from_rgba(0.0, 0.0, 0.0, 0.65),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: FG,
            border: Border {
                color: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
                width: 1.0,
                radius: RADIUS_CONTROL.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Inputs, Toggler, Checkbox, Progress, Scrollable
// ---------------------------------------------------------------------------

pub fn text_field(has_error: bool) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        let border_color = if has_error {
            DANGER
        } else {
            match status {
                text_input::Status::Focused { .. } => ACCENT,
                text_input::Status::Hovered => MUTED,
                text_input::Status::Active | text_input::Status::Disabled => SEP_STRONG,
            }
        };
        text_input::Style {
            background: Background::Color(SURFACE_2),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: RADIUS_CONTROL.into(),
            },
            icon: FG_2,
            placeholder: MUTED_2,
            value: if has_error { DANGER } else { FG },
            selection: ACCENT_SOFT_2,
        }
    }
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

pub fn switch_track(progress: f32) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let bg = lerp_color(SURFACE_3, ACCENT, progress);
        let border_color = lerp_color(SEP, ACCENT, progress);
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 11.0.into(),
            },
            ..container::Style::default()
        }
    }
}

pub fn switch_thumb(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::WHITE)),
        border: border::rounded(8.0),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
            offset: iced::Vector::new(0.0, 1.0),
            blur_radius: 2.0,
        },
        ..container::Style::default()
    }
}

pub fn switch_hit_btn(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: None,
        text_color: FG_2,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: false,
    }
}

pub fn progress_style(_theme: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(SURFACE_3),
        bar: Background::Color(ACCENT),
        border: border::rounded(3.0),
    }
}

pub fn pick_list_style(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let (bg, border_color) = match status {
        pick_list::Status::Opened { .. } => (SURFACE_3, ACCENT),
        pick_list::Status::Hovered => (SURFACE_3, MUTED),
        pick_list::Status::Active => (SURFACE_2, SEP_STRONG),
    };
    pick_list::Style {
        text_color: FG,
        placeholder_color: MUTED_2,
        handle_color: FG_2,
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: RADIUS_CONTROL.into(),
        },
    }
}

pub fn pick_list_menu_style(_theme: &Theme) -> overlay::menu::Style {
    overlay::menu::Style {
        background: Background::Color(SURFACE_2),
        border: Border {
            color: SEP_STRONG,
            width: 1.0,
            radius: RADIUS_ROW.into(),
        },
        text_color: FG,
        selected_text_color: FG,
        selected_background: Background::Color(ACCENT_SOFT_2),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.5),
            offset: iced::Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
    }
}

pub fn slider_style(_theme: &Theme, status: slider::Status) -> slider::Style {
    let radius = match status {
        slider::Status::Hovered | slider::Status::Dragged => 8.5,
        slider::Status::Active => 7.5,
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(ACCENT), Background::Color(SURFACE_3)),
            width: 5.0,
            border: border::rounded(3.0),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius },
            background: Background::Color(Color::WHITE),
            border_width: 2.0,
            border_color: ACCENT,
        },
    }
}

pub fn scroll_style(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let scroller_color = match status {
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered: true,
            ..
        }
        | scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged: true,
            ..
        } => MUTED,
        _ => SEP_STRONG,
    };
    let rail = scrollable::Rail {
        background: None,
        border: border::rounded(4.0),
        scroller: scrollable::Scroller {
            background: Background::Color(scroller_color),
            border: border::rounded(4.0),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(SURFACE_2),
            border: border::rounded(99.0).width(1.0).color(SEP),
            shadow: Shadow::default(),
            icon: FG_2,
        },
    }
}
