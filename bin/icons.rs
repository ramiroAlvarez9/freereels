//! Iconos vectoriales Lucide (licencia ISC) embebidos en memoria.
//!
//! El handoff prohíbe embeber SF Symbols; se usan trazos equivalentes de Lucide
//! coloreados en tiempo de render con `svg::Style`.

use iced::widget::{Svg, svg};
use iced::{Color, Theme};
use std::sync::LazyLock;

static CLOCK: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polyline points="12 7 12 12 15.5 14"/></svg>"#
            .as_slice(),
    )
});

static CHECK: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>"#
            .as_slice(),
    )
});

static APP_WINDOW: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="3"/><line x1="3" y1="9" x2="21" y2="9"/></svg>"#
            .as_slice(),
    )
});

static ALERT_TRIANGLE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z"/><path d="M12 9v4"/><path d="M12 17h.01"/></svg>"#
            .as_slice(),
    )
});

static ALERT_CIRCLE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/></svg>"#
            .as_slice(),
    )
});

static VIDEO: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="16" rx="3"/><polygon points="10 8.5 16 12 10 15.5 10 8.5"/></svg>"#
            .as_slice(),
    )
});

static CHEVRON_DOWN: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>"#
            .as_slice(),
    )
});

static ARROW_RIGHT: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><line x1="5" y1="12" x2="19" y2="12"/><polyline points="13 6 19 12 13 18"/></svg>"#
            .as_slice(),
    )
});

static LOADER_STEPS: LazyLock<[svg::Handle; 36]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let deg = i * 10;
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path transform="rotate({deg} 12 12)" d="M21 12a9 9 0 1 1-6.219-8.56"/></svg>"#
        );
        svg::Handle::from_memory(xml.into_bytes())
    })
});

static SETTINGS: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/></svg>"#
            .as_slice(),
    )
});

static X_CLOSE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>"#
            .as_slice(),
    )
});

static PLAY: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="6 4 20 12 6 20 6 4"/></svg>"#
            .as_slice(),
    )
});

static STOP: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="6" width="12" height="12" rx="1.5"/></svg>"#
            .as_slice(),
    )
});

static COPY: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"#
            .as_slice(),
    )
});

static PENCIL: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/></svg>"#
            .as_slice(),
    )
});

static TERMINAL: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>"#
            .as_slice(),
    )
});

fn render_icon(handle: &svg::Handle, size: f32, color: Color) -> Svg<'static, Theme> {
    svg(handle.clone())
        .width(size)
        .height(size)
        .style(move |_theme, _status| svg::Style { color: Some(color) })
}

pub fn clock(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&CLOCK, size, color)
}

pub fn check(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&CHECK, size, color)
}

pub fn app_window(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&APP_WINDOW, size, color)
}

pub fn alert_triangle(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&ALERT_TRIANGLE, size, color)
}

pub fn alert_circle(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&ALERT_CIRCLE, size, color)
}

pub fn video(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&VIDEO, size, color)
}

pub fn chevron_down(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&CHEVRON_DOWN, size, color)
}

pub fn arrow_right(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&ARROW_RIGHT, size, color)
}

pub fn loader(size: f32, color: Color, deg: f32) -> Svg<'static, Theme> {
    let idx = ((deg.rem_euclid(360.0) / 10.0).round() as usize) % 36;
    render_icon(&LOADER_STEPS[idx], size, color)
}

pub fn settings(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&SETTINGS, size, color)
}

pub fn x_close(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&X_CLOSE, size, color)
}

pub fn play(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&PLAY, size, color)
}

pub fn stop(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&STOP, size, color)
}

pub fn copy(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&COPY, size, color)
}

pub fn pencil(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&PENCIL, size, color)
}

pub fn terminal(size: f32, color: Color) -> Svg<'static, Theme> {
    render_icon(&TERMINAL, size, color)
}
