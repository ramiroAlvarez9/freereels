//! Generación de subtítulos `.ass` sincronizados por palabra (estilo SupoClip).
//!
//! ASS (Advanced SubStation Alpha) es el formato que entiende libass en
//! ffmpeg. La razón de usarlo y no SRT: permite estilos, contorno, cajas por
//! palabra, animaciones y posicionamiento, y los clips verticales necesitan
//! todo eso.
//!
//! Igual que `render`, este módulo es **puro**: no toca disco. Devuelve el
//! texto ASS y expone los bytes de las fuentes embebidas para que quien llama
//! decida dónde guardarlos.

use crate::model::Word;
use serde::{Deserialize, Serialize};

/// Bytes de `THEBOLDFONT.ttf` (15 KB), usada por `Default`, `Hormozi`, `MrBeast` y `Neon`.
pub const FONT_THEBOLDFONT_TTF: &[u8] = include_bytes!("../assets/fonts/THEBOLDFONT.ttf");

/// Bytes de `TikTokSans-Regular.ttf` (741 KB), usada por `Minimal`, `TikTok` y `Podcast`.
pub const FONT_TIKTOKSANS_TTF: &[u8] = include_bytes!("../assets/fonts/TikTokSans-Regular.ttf");

/// Nombre interno de familia en la tabla `name` (ID 1) de `THEBOLDFONT.ttf`.
pub const FONT_THEBOLDFONT_FAMILY: &str = "THE BOLD FONT (FREE VERSION)";

/// Nombre interno de familia en la tabla `name` (ID 1) de `TikTokSans-Regular.ttf`.
pub const FONT_TIKTOKSANS_FAMILY: &str = "TikTok Sans Light";

/// Fuentes embebidas `(nombre_archivo, bytes)` que `render_clip` vuelca en el
/// directorio temporal (`fontsdir`) junto al `.ass`.
pub const EMBEDDED_FONTS: &[(&str, &[u8])] = &[
    ("THEBOLDFONT.ttf", FONT_THEBOLDFONT_TTF),
    ("TikTokSans-Regular.ttf", FONT_TIKTOKSANS_TTF),
];

/// Tipo de animación de los subtítulos (portado de `caption_templates.py` de SupoClip).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CaptionAnimation {
    None,
    #[default]
    Karaoke,
    Pop,
    Fade,
    Bounce,
}

/// Presets de subtítulos traídos de SupoClip (`caption_templates.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CaptionPreset {
    #[default]
    Default,
    Hormozi,
    MrBeast,
    Minimal,
    TikTok,
    Neon,
    Podcast,
}

impl CaptionPreset {
    pub const ALL: [CaptionPreset; 7] = [
        CaptionPreset::Default,
        CaptionPreset::Hormozi,
        CaptionPreset::MrBeast,
        CaptionPreset::Minimal,
        CaptionPreset::TikTok,
        CaptionPreset::Neon,
        CaptionPreset::Podcast,
    ];

    pub fn id(self) -> &'static str {
        match self {
            CaptionPreset::Default => "default",
            CaptionPreset::Hormozi => "hormozi",
            CaptionPreset::MrBeast => "mrbeast",
            CaptionPreset::Minimal => "minimal",
            CaptionPreset::TikTok => "tiktok",
            CaptionPreset::Neon => "neon",
            CaptionPreset::Podcast => "podcast",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CaptionPreset::Default => "Default",
            CaptionPreset::Hormozi => "Hormozi",
            CaptionPreset::MrBeast => "MrBeast",
            CaptionPreset::Minimal => "Minimal",
            CaptionPreset::TikTok => "TikTok",
            CaptionPreset::Neon => "Neon",
            CaptionPreset::Podcast => "Podcast",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            CaptionPreset::Default => {
                "Subtítulos palabra por palabra con resalte amarillo y pop de entrada"
            }
            CaptionPreset::Hormozi => {
                "Resalte verde en mayúsculas con pastilla detrás de la palabra activa"
            }
            CaptionPreset::MrBeast => "Texto amarillo grande en mayúsculas con resalte rojo",
            CaptionPreset::Minimal => "Subtítulos limpios y sutiles con fondo semitransparente",
            CaptionPreset::TikTok => "Estilo TikTok con resalte rosa",
            CaptionPreset::Neon => "Texto cian con brillo neón y resalte magenta",
            CaptionPreset::Podcast => "Subtítulos estilo podcast con fondo oscuro y acento dorado",
        }
    }

    /// Devuelve el [`CaptionStyle`] completo del preset (escalado para 1080×1920).
    pub fn style(self) -> CaptionStyle {
        match self {
            CaptionPreset::Default => CaptionStyle {
                font: Some(FONT_THEBOLDFONT_FAMILY),
                font_size: 62, // round(32 * 1080 / 560)
                primary_color: "&H00FFFFFF&",
                highlight_color: "&H0000E0FF&", // #FFE000
                emphasis_color: Some("&H0000E0FF&"),
                stroke_color: Some("&H00000000&"),
                stroke_width: 3,
                background: false,
                background_color: "&H80000000&",
                word_box: false,
                word_box_color: None,
                animation: CaptionAnimation::Karaoke,
                word_pop: true,
                uppercase: false,
                shadow: true,
                glow: false,
                max_words_per_line: 4,
                position_y: 0.80,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
            CaptionPreset::Hormozi => CaptionStyle {
                font: Some(FONT_THEBOLDFONT_FAMILY),
                font_size: 73, // round(38 * 1080 / 560)
                primary_color: "&H00FFFFFF&",
                highlight_color: "&H0066FF00&",      // #00FF66
                emphasis_color: Some("&H0000E0FF&"), // #FFE000
                stroke_color: Some("&H00000000&"),
                stroke_width: 4,
                background: false,
                background_color: "&H80000000&",
                word_box: true,
                word_box_color: Some("&H0049BF00&"), // #00BF49
                animation: CaptionAnimation::Karaoke,
                word_pop: true,
                uppercase: true,
                shadow: true,
                glow: false,
                max_words_per_line: 3,
                position_y: 0.74,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
            CaptionPreset::MrBeast => CaptionStyle {
                font: Some(FONT_THEBOLDFONT_FAMILY),
                font_size: 81,                  // round(42 * 1080 / 560)
                primary_color: "&H0000FFFF&",   // #FFFF00
                highlight_color: "&H002D2DFF&", // #FF2D2D
                emphasis_color: Some("&H00FFFFFF&"),
                stroke_color: Some("&H00000000&"),
                stroke_width: 5,
                background: false,
                background_color: "&H80000000&",
                word_box: false,
                word_box_color: None,
                animation: CaptionAnimation::Karaoke,
                word_pop: true,
                uppercase: true,
                shadow: true,
                glow: false,
                max_words_per_line: 3,
                position_y: 0.70,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
            CaptionPreset::Minimal => CaptionStyle {
                font: Some(FONT_TIKTOKSANS_FAMILY),
                font_size: 50, // round(26 * 1080 / 560)
                primary_color: "&H00FFFFFF&",
                highlight_color: "&H00FFFFFF&",
                emphasis_color: None,
                stroke_color: None,
                stroke_width: 0,
                background: true,
                background_color: "&H7F000000&", // #00000080 (50% alpha)
                word_box: false,
                word_box_color: None,
                animation: CaptionAnimation::Fade,
                word_pop: false,
                uppercase: false,
                shadow: false,
                glow: false,
                max_words_per_line: 6,
                position_y: 0.82,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
            CaptionPreset::TikTok => CaptionStyle {
                font: Some(FONT_TIKTOKSANS_FAMILY),
                font_size: 66, // round(34 * 1080 / 560)
                primary_color: "&H00FFFFFF&",
                highlight_color: "&H00552CFE&", // #FE2C55
                emphasis_color: Some("&H00552CFE&"),
                stroke_color: Some("&H00000000&"),
                stroke_width: 3,
                background: false,
                background_color: "&H80000000&",
                word_box: false,
                word_box_color: None,
                animation: CaptionAnimation::Karaoke,
                word_pop: true,
                uppercase: false,
                shadow: true,
                glow: false,
                max_words_per_line: 4,
                position_y: 0.78,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
            CaptionPreset::Neon => CaptionStyle {
                font: Some(FONT_THEBOLDFONT_FAMILY),
                font_size: 69,                  // round(36 * 1080 / 560)
                primary_color: "&H00FFFF00&",   // #00FFFF (Cyan)
                highlight_color: "&H00FF00FF&", // #FF00FF (Magenta)
                emphasis_color: Some("&H00FF00FF&"),
                stroke_color: Some("&H006B2A00&"), // #002A6B (Dark blue)
                stroke_width: 2,
                background: false,
                background_color: "&H80000000&",
                word_box: false,
                word_box_color: None,
                animation: CaptionAnimation::Karaoke,
                word_pop: true,
                uppercase: false,
                shadow: false,
                glow: true,
                max_words_per_line: 4,
                position_y: 0.76,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
            CaptionPreset::Podcast => CaptionStyle {
                font: Some(FONT_TIKTOKSANS_FAMILY),
                font_size: 54, // round(28 * 1080 / 560)
                primary_color: "&H00FFFFFF&",
                highlight_color: "&H0000B8FF&", // #FFB800 (Warm gold)
                emphasis_color: Some("&H0000B8FF&"),
                stroke_color: Some("&H001A1A1A&"),
                stroke_width: 2,
                background: true,
                background_color: "&H331A1A1A&", // #1A1A1ACC
                word_box: false,
                word_box_color: None,
                animation: CaptionAnimation::Karaoke,
                word_pop: false,
                uppercase: false,
                shadow: false,
                glow: false,
                max_words_per_line: 5,
                position_y: 0.80,
                alignment: CaptionAlignment::Bottom,
                margin_v: 260,
                title_font_size: None,
                title_position: TitlePosition::Top,
            },
        }
    }
}

impl std::fmt::Display for CaptionPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Rango permitido y valor por defecto del tamaño del título superior en píxeles (lienzo 1080×1920).
pub const TITLE_FONT_SIZE_MIN: u32 = 28;
pub const TITLE_FONT_SIZE_MAX: u32 = 96;
pub const TITLE_FONT_SIZE_DEFAULT: u32 = 52;

/// Ubicación vertical del título quemado en el arranque del reel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TitlePosition {
    /// Zona segura superior del cuadro (valor por defecto).
    #[default]
    Top,
    /// Justo por encima de los subtítulos, con separación legible.
    AboveSubtitles,
}

impl TitlePosition {
    pub const ALL: [TitlePosition; 2] = [TitlePosition::Top, TitlePosition::AboveSubtitles];

    pub fn label(self) -> &'static str {
        match self {
            TitlePosition::Top => "Arriba (por defecto)",
            TitlePosition::AboveSubtitles => "Encima de subtítulos",
        }
    }
}

/// Estilo de subtítulos para 9:16.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptionStyle {
    /// Nombre interno de la familia tipográfica. `None` = `"Sans"` de libass.
    pub font: Option<&'static str>,
    /// Tamaño de fuente en píxeles para un lienzo de 1080 px de ancho.
    pub font_size: u32,
    /// Color base de las palabras inactivas en formato ASS (`&HAABBGGRR&`).
    pub primary_color: &'static str,
    /// Color de la palabra activa en karaoke (`&HAABBGGRR&`).
    pub highlight_color: &'static str,
    /// Color de énfasis para números y power words inactivas (`&HAABBGGRR&`).
    pub emphasis_color: Option<&'static str>,
    /// Color del contorno (`&HAABBGGRR&`). `None` = sin contorno.
    pub stroke_color: Option<&'static str>,
    /// Grosor base del contorno (se escala con `font_size`, igual que en SupoClip).
    pub stroke_width: u32,
    /// Si se dibuja una caja de fondo detrás de toda la línea (`BorderStyle = 3`).
    pub background: bool,
    /// Color de fondo/sombra en formato ASS (`&HAABBGGRR&`).
    pub background_color: &'static str,
    /// Si se dibuja una pastilla rellena detrás de la palabra activa (estilo Hormozi).
    pub word_box: bool,
    /// Color de la pastilla de la palabra activa (`&HAABBGGRR&`).
    pub word_box_color: Option<&'static str>,
    /// Animación del subtítulo (`Karaoke`, `Fade`, `Pop`, `Bounce`, `None`).
    pub animation: CaptionAnimation,
    /// Si la línea hace un pop suave de entrada (`92% -> 100%` en 140 ms) en la primera palabra.
    pub word_pop: bool,
    /// Si fuerza todo el texto a mayúsculas.
    pub uppercase: bool,
    /// Si proyecta sombra debajo del contorno.
    pub shadow: bool,
    /// Si aplica desenfoque de brillo neón (`\blur4`).
    pub glow: bool,
    /// Cantidad máxima de palabras por línea visible.
    pub max_words_per_line: usize,
    /// Posición vertical relativa (`0.0..1.0`) cuando `alignment == CaptionAlignment::Bottom`.
    pub position_y: f32,
    /// Alineación vertical del bloque de texto.
    pub alignment: CaptionAlignment,
    /// Distancia al borde inferior en píxeles del lienzo de entrega
    /// (1080×1920), no una fracción. Un valor absoluto es lo que espera el
    /// campo `MarginV` de ASS y evita el bug de multiplicarlo por la altura:
    /// `260 * 1920 = 499200` deja el texto fuera de cuadro.
    pub margin_v: u32,
    /// Tamaño opcional en píxeles del título superior (`Hook`) en 1080×1920.
    /// Si es `None`, se calcula en proporción a `font_size`.
    pub title_font_size: Option<u32>,
    /// Posición vertical del título (`Top` arriba o `AboveSubtitles` sobre los subtítulos).
    pub title_position: TitlePosition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionAlignment {
    Top,
    Center,
    Bottom,
}

impl CaptionAlignment {
    /// Código de alineación ASS (`\an`): 8 = arriba-centro, 5 = medio-centro,
    /// 2 = abajo-centro.
    pub fn ass_code(self) -> u32 {
        match self {
            CaptionAlignment::Top => 8,
            CaptionAlignment::Center => 5,
            CaptionAlignment::Bottom => 2,
        }
    }
}

impl Default for CaptionStyle {
    fn default() -> Self {
        CaptionPreset::Default.style()
    }
}

/// Convierte un color CSS hex (`#RRGGBB` o `#RRGGBBAA`) al formato ASS `&HAABBGGRR&`.
///
/// En ASS el canal alfa está invertido respecto a CSS (`00` = opaco, `FF` = transparente)
/// y el orden de canales es `BBGGRR`. El `&` final evita que libass consuma la
/// primera letra de la palabra siguiente si empieza con `A-F` o `0-9`.
pub fn hex_to_ass_color(hex: &str) -> Option<String> {
    let clean = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    let (rgb, alpha) = match clean.len() {
        6 => (clean, 0u8),
        8 => {
            let css_alpha = u8::from_str_radix(&clean[6..8], 16).ok()?;
            (&clean[..6], 255u8.saturating_sub(css_alpha))
        }
        _ => return None,
    };
    let r = u8::from_str_radix(&rgb[0..2], 16).ok()?;
    let g = u8::from_str_radix(&rgb[2..4], 16).ok()?;
    let b = u8::from_str_radix(&rgb[4..6], 16).ok()?;
    Some(format!("&H{alpha:02X}{b:02X}{g:02X}{r:02X}&"))
}

/// Convierte un color ASS (`&HAABBGGRR&` o `&HBBGGRR&`) a `(r, g, b, alpha_0_1)`.
pub fn ass_color_to_rgba(ass: &str) -> Option<(u8, u8, u8, f32)> {
    let hex = ass
        .trim()
        .strip_prefix("&H")
        .or_else(|| ass.trim().strip_prefix("&h"))?
        .trim_end_matches('&');
    let (ass_alpha, bgr) = match hex.len() {
        8 => (u8::from_str_radix(&hex[0..2], 16).ok()?, &hex[2..8]),
        6 => (0u8, hex),
        _ => return None,
    };
    let b = u8::from_str_radix(&bgr[0..2], 16).ok()?;
    let g = u8::from_str_radix(&bgr[2..4], 16).ok()?;
    let r = u8::from_str_radix(&bgr[4..6], 16).ok()?;
    let alpha = (255u8.saturating_sub(ass_alpha) as f32) / 255.0;
    Some((r, g, b, alpha))
}

/// Una palabra individual dentro de un [`Cue`], con tiempos locales al clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueWord {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Una línea de subtítulo ya resuelta a tiempo local del clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// Milisegundos desde el inicio **del clip**, no de la fuente.
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Palabras individuales con su tiempo local para el karaoke palabra por palabra.
    pub words: Vec<CueWord>,
}

/// Palabras por línea por defecto. Los estudios de lectura dicen 3-5; usamos 4.
pub const WORDS_PER_LINE: usize = 4;

/// Duración objetivo (ms) del título superior quemado en el arranque del reel (SupoClip: `4.0 s`).
pub const HOOK_TITLE_MS: u64 = 4_000;

/// Duración mínima (ms) para mantener legible el título superior (SupoClip: `1.5 s`).
pub const HOOK_TITLE_MIN_MS: u64 = 1_500;

/// Margen superior/lateral relativo del título (`7%` del alto/ancho, piso 48 px).
const HOOK_TITLE_TOP_MARGIN_FRAC: f32 = 0.07;

/// Topes del título en pantalla traídos de `ai.py` en SupoClip.
pub const HOOK_TITLE_MAX_CHARS: usize = 64;
pub const HOOK_TITLE_MAX_WORDS: usize = 10;

/// Palabras de alto impacto que SupoClip destaca con `emphasis_color` incluso
/// cuando están inactivas (inglés original de `emoji_captions.py` + español).
const POWER_WORDS: &[&str] = &[
    // Inglés (SupoClip)
    "never",
    "always",
    "everything",
    "nothing",
    "everyone",
    "nobody",
    "anyone",
    "best",
    "worst",
    "most",
    "biggest",
    "huge",
    "massive",
    "tiny",
    "every",
    "only",
    "first",
    "last",
    "free",
    "now",
    "today",
    "instantly",
    "forever",
    "guaranteed",
    "proven",
    "secret",
    "truth",
    "fact",
    "literally",
    "actually",
    "exactly",
    "must",
    "need",
    "stop",
    "warning",
    "danger",
    "critical",
    "key",
    "important",
    "remember",
    "mistake",
    "wrong",
    "right",
    "perfect",
    "ultimate",
    "powerful",
    "insane",
    "crazy",
    "incredible",
    "amazing",
    "shocking",
    "viral",
    "million",
    "billion",
    "thousand",
    "percent",
    "double",
    "triple",
    "ten",
    // Español
    "nunca",
    "jamas",
    "jamás",
    "siempre",
    "todo",
    "todos",
    "nada",
    "nadie",
    "mejor",
    "peor",
    "enorme",
    "masivo",
    "unico",
    "único",
    "primero",
    "ultimo",
    "último",
    "gratis",
    "ahora",
    "hoy",
    "secreto",
    "verdad",
    "literal",
    "literalmente",
    "exacto",
    "clave",
    "importante",
    "error",
    "perfecto",
    "increible",
    "increíble",
    "locura",
    "millon",
    "millón",
    "millones",
    "mil",
    "doble",
];

/// ¿La palabra debe pintarse con `emphasis_color` cuando no es la palabra activa?
///
/// Replica la regla determinística de `emoji_captions.py` en SupoClip: números,
/// porcentajes (`10x`, `90%`) y `POWER_WORDS`.
pub fn is_emphasized_word(raw: &str) -> bool {
    let token: String = raw
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '%')
        .flat_map(|c| c.to_lowercase())
        .collect();
    if token.is_empty() {
        return false;
    }
    if token.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    if POWER_WORDS.contains(&token.as_str()) {
        return true;
    }
    if let Some(singular) = token.strip_suffix('s')
        && singular.len() >= 3
        && POWER_WORDS.contains(&singular)
    {
        return true;
    }
    false
}

/// Convierte `ms` a `H:MM:SS.cc` (centésimas), el formato de tiempo de ASS.
///
/// ASS usa centésimas, no milisegundos: pasarle milisegundos directo produce
/// subtítulos desincronizados o fuera de rango.
pub fn ass_timestamp(ms: u64) -> String {
    let total_cs = ms / 10;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

/// ¿La palabra pertenece al segmento `[segment_start_ms, segment_end_ms]`?
///
/// Usa el punto medio de la palabra para que una palabra vecina que apenas
/// toca el borde (`prev.end_ms == segment_start_ms` o
/// `next.start_ms == segment_end_ms`) o queda mordida unos milisegundos no se
/// cuele como palabra suelta al inicio o al final del clip. Una palabra de
/// duración cero dentro del rango sí cuenta.
pub fn word_in_segment(word: &Word, segment_start_ms: u64, segment_end_ms: u64) -> bool {
    if word.start_ms == word.end_ms {
        return word.start_ms >= segment_start_ms && word.end_ms <= segment_end_ms;
    }
    let mid_ms = word.start_ms + word.end_ms.saturating_sub(word.start_ms) / 2;
    mid_ms >= segment_start_ms && mid_ms < segment_end_ms
}

/// Agrupa las palabras del segmento en cues de hasta [`WORDS_PER_LINE`],
/// **restando el inicio del segmento** para obtener el tiempo local del clip.
///
/// Las palabras fuera del rango del segmento se descartan: si no, un clip que
/// empieza en medio de una frase mostraría texto que no se escucha.
pub fn build_cues(words: &[Word], segment_start_ms: u64, segment_end_ms: u64) -> Vec<Cue> {
    build_cues_with_limit(words, segment_start_ms, segment_end_ms, WORDS_PER_LINE)
}

/// Como [`build_cues`], pero permitiendo elegir cuántas palabras entran por línea
/// (por ejemplo `3` en `Hormozi`/`MrBeast`, `5` en `Podcast`, `6` en `Minimal`).
pub fn build_cues_with_limit(
    words: &[Word],
    segment_start_ms: u64,
    segment_end_ms: u64,
    words_per_line: usize,
) -> Vec<Cue> {
    let limit = words_per_line.max(1);
    let mut cues: Vec<Cue> = Vec::new();
    let mut chunk: Vec<&Word> = Vec::new();

    for word in words {
        if !word_in_segment(word, segment_start_ms, segment_end_ms) {
            continue;
        }
        if word.text.trim().is_empty() {
            continue;
        }
        chunk.push(word);
        if chunk.len() >= limit {
            cues.push(cue_from_chunk(&chunk, segment_start_ms));
            chunk.clear();
        }
    }
    if !chunk.is_empty() {
        cues.push(cue_from_chunk(&chunk, segment_start_ms));
    }
    cues
}

fn cue_from_chunk(chunk: &[&Word], segment_start_ms: u64) -> Cue {
    let start = chunk[0].start_ms.saturating_sub(segment_start_ms);
    let end = chunk[chunk.len() - 1]
        .end_ms
        .saturating_sub(segment_start_ms);
    // Un cue de duración cero no se ve. Mínimo 300 ms.
    let end = end.max(start + 300);

    let mut cue_words = Vec::with_capacity(chunk.len());
    let mut pieces = Vec::with_capacity(chunk.len());
    for w in chunk {
        let trimmed = w.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let w_start = w.start_ms.saturating_sub(segment_start_ms);
        let w_end = w.end_ms.saturating_sub(segment_start_ms).max(w_start + 50);
        pieces.push(trimmed);
        cue_words.push(CueWord {
            text: trimmed.to_string(),
            start_ms: w_start,
            end_ms: w_end,
        });
    }
    if let Some(last) = cue_words.last_mut() {
        last.end_ms = last.end_ms.max(end);
    }

    Cue {
        start_ms: start,
        end_ms: end,
        text: pieces.join(" "),
        words: cue_words,
    }
}

/// Escapa el texto para ASS: `{` y `}` abren bloques de override, y los
/// saltos de línea rompen el formato.
///
/// Escapa con barra invertida (`\` antes de la llave), que es lo que entiende
/// libass. Ojo: **no** se escapa la barra invertida del propio texto, porque
/// duplicarla convertiría el `\{` recién insertado en `\\{` y la llave volvería
/// a abrir un bloque.
fn escape_ass(text: &str) -> String {
    text.replace('{', "\\{")
        .replace('}', "\\}")
        .replace('\n', " ")
}

/// Posición Y segura dentro del lienzo vertical (portado de `get_safe_vertical_position` en SupoClip).
fn safe_vertical_position(video_height: u32, font_px: u32, position_y: f32) -> u32 {
    let h = video_height as i64;
    let text_height = (font_px as f32 * 1.5) as i64;
    let min_top = 40i64.max((h as f32 * 0.05) as i64);
    let min_bottom = 120i64.max((h as f32 * 0.10) as i64);
    let desired_y = (h as f32 * position_y) as i64 - text_height / 2;
    let max_y = (h - min_bottom - text_height).max(min_top);
    desired_y.clamp(min_top, max_y) as u32
}

/// Distancia en píxeles desde el borde inferior del lienzo `out_h` hasta la base de los subtítulos.
pub fn subtitle_bottom_margin(style: &CaptionStyle, out_h: u32) -> u32 {
    let pos_y = match style.alignment {
        CaptionAlignment::Top => 0.15,
        CaptionAlignment::Center => 0.50,
        CaptionAlignment::Bottom => style.position_y,
    };
    let y_pos = safe_vertical_position(out_h, style.font_size, pos_y);
    out_h.saturating_sub(y_pos)
}

/// Distancia en píxeles desde el borde inferior de `out_h` hasta la base del título cuando
/// se ubica encima de los subtítulos (`TitlePosition::AboveSubtitles`), dejando margen libre
/// para 2 líneas de subtítulos más aire visual.
pub fn hook_above_subtitles_bottom_margin(style: &CaptionStyle, out_h: u32) -> u32 {
    let sub_bottom = subtitle_bottom_margin(style, out_h);
    let sub_block_reserve = (style.font_size as f32 * 2.35) as u32 + 68;
    (sub_bottom + sub_block_reserve).min((out_h * 3) / 4)
}

fn format_word_text(text: &str, uppercase: bool) -> String {
    let transformed = if uppercase {
        text.to_uppercase()
    } else {
        text.to_string()
    };
    escape_ass(&transformed)
}

/// Tope de caracteres por palabra promedio antes de cortar el bloque aunque no
/// se haya llegado a `max_words_per_line`. Evita que 3 o 4 palabras largas en
/// español ("IMPLEMENTANDO ABSOLUTAMENTE CUALQUIER CONFIGURACIÓN") desborden el
/// ancho de 1080 px.
const CHARS_PER_WORD_BUDGET: usize = 6;

fn ends_sentence(text: &str) -> bool {
    let trimmed = text.trim_end_matches(['"', '\'', ')', ']', '»', '”']);
    trimmed.ends_with(['.', '?', '!', ';', ':'])
}

fn ends_clause(text: &str) -> bool {
    text.trim_end().ends_with(',')
}

/// Agrupa palabras respetando tres límites a la vez:
/// 1. `max_words` (ej. 4 en Default, 3 en Hormozi/MrBeast).
/// 2. Presupuesto de caracteres (`max_words * 6`, ej. 24 chars en Default): si
///    la siguiente palabra hace que la línea supere el presupuesto, corta antes.
/// 3. Puntuación: cierra el bloque al terminar una oración (`.`, `?`, `!`, `;`, `:`)
///    o tras una coma `,` si el bloque ya tiene al menos 2 palabras.
fn chunk_cue_words(words: &[CueWord], max_words: usize) -> Vec<&[CueWord]> {
    let max_words = max_words.max(1);
    let max_chars = max_words * CHARS_PER_WORD_BUDGET;
    let mut chunks: Vec<&[CueWord]> = Vec::new();
    let mut start = 0;
    let mut current_chars = 0usize;

    for (i, word) in words.iter().enumerate() {
        let word_chars = word.text.chars().count();
        let current_len = i - start;

        if current_len > 0 {
            let prev = &words[i - 1].text;
            let punctuation_break = ends_sentence(prev) || (ends_clause(prev) && current_len >= 2);
            let exceeds_words = current_len >= max_words;
            let exceeds_chars = current_chars + 1 + word_chars > max_chars;

            if punctuation_break || exceeds_words || exceeds_chars {
                chunks.push(&words[start..i]);
                start = i;
                current_chars = 0;
            }
        }

        current_chars = if current_chars == 0 {
            word_chars
        } else {
            current_chars + 1 + word_chars
        };
    }

    if start < words.len() {
        chunks.push(&words[start..]);
    }
    chunks
}

/// Normaliza el título del clip para quemarlo arriba del reel (portado de
/// `sanitize_hook_title` en `ai.py` de SupoClip).
///
/// Quita comillas envolventes, descarta `#hashtags`, colapsa espacios, limpia
/// puntuación final muda (conservando `?` y `!`) y acota a
/// [`HOOK_TITLE_MAX_WORDS`] palabras y [`HOOK_TITLE_MAX_CHARS`] caracteres sin
/// cortar palabras por la mitad. Devuelve `None` si no queda texto útil.
pub fn sanitize_hook_title(raw: &str) -> Option<String> {
    const QUOTES: &[char] = &['"', '\'', '`', '“', '”', '‘', '’', '«', '»'];
    const TRAILING_PUNCT: &[char] = &['.', ',', ';', ':', '-', '–', '—', '…', ' '];

    let trimmed = raw.trim().trim_matches(QUOTES).trim();
    if trimmed.is_empty() {
        return None;
    }

    // Eliminar `#hashtags` carácter por carácter (sin regex extra).
    let mut no_hashtags = String::with_capacity(trimmed.len());
    let mut chars = trimmed.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '#'
            && chars
                .peek()
                .is_some_and(|next| next.is_alphanumeric() || *next == '_')
        {
            while chars
                .peek()
                .is_some_and(|next| next.is_alphanumeric() || *next == '_')
            {
                chars.next();
            }
        } else {
            no_hashtags.push(ch);
        }
    }

    let collapsed = no_hashtags.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title = collapsed
        .trim_end_matches(TRAILING_PUNCT)
        .trim()
        .to_string();
    if title.is_empty() {
        return None;
    }

    let words: Vec<&str> = title.split_whitespace().collect();
    if words.len() > HOOK_TITLE_MAX_WORDS {
        title = words[..HOOK_TITLE_MAX_WORDS].join(" ");
    }

    if title.chars().count() > HOOK_TITLE_MAX_CHARS {
        let clipped: String = title.chars().take(HOOK_TITLE_MAX_CHARS + 1).collect();
        let cut_chars = clipped
            .chars()
            .enumerate()
            .filter_map(|(char_idx, c)| (c == ' ').then_some(char_idx))
            .last();
        let kept: String = match cut_chars {
            Some(cut) if cut > 20 => title.chars().take(cut).collect(),
            _ => title.chars().take(HOOK_TITLE_MAX_CHARS).collect(),
        };
        title = kept.trim_end_matches(TRAILING_PUNCT).trim().to_string();
    } else {
        title = title.trim_end_matches(TRAILING_PUNCT).trim().to_string();
    }

    (!title.is_empty()).then_some(title)
}

/// Parte las palabras del título en líneas balanceadas para que entren dentro
/// del ancho útil del lienzo `out_w` al tamaño `base_px` elegido.
pub fn split_title_lines(
    raw_title: &str,
    force_uppercase: bool,
    base_px: u32,
    out_w: u32,
) -> Vec<String> {
    let Some(clean) = sanitize_hook_title(raw_title) else {
        return Vec::new();
    };
    let title_text = if force_uppercase {
        clean.to_uppercase()
    } else {
        clean
    };
    let words: Vec<&str> = title_text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let margin_x = 48u32.max((out_w as f32 * HOOK_TITLE_TOP_MARGIN_FRAC) as u32);
    let usable_width = out_w.saturating_sub(margin_x.saturating_mul(2)).max(120);
    let max_chars = 8usize.max((usable_width as f32 / (base_px.max(1) as f32 * 0.52)) as usize);
    balance_title_lines(&words, max_chars)
}

/// Parte las palabras del título en 1 o 2 líneas balanceadas al medio (portado
/// de `_balance_title_lines` en `captions.py` de SupoClip) y, si el tamaño de
/// fuente es muy grande y 2 líneas aún superan `max_chars`, envuelve por renglón.
fn balance_title_lines(words: &[&str], max_chars: usize) -> Vec<String> {
    let text = words.join(" ");
    let total_chars = text.chars().count();
    if total_chars <= max_chars || words.len() < 2 {
        return vec![text];
    }
    let mut best_lines = vec![text];
    let mut best_longest = total_chars;
    for split_at in 1..words.len() {
        let first = words[..split_at].join(" ");
        let second = words[split_at..].join(" ");
        let longest = first.chars().count().max(second.chars().count());
        if longest < best_longest {
            best_longest = longest;
            best_lines = vec![first, second];
        }
    }
    if best_longest <= max_chars || words.len() < 3 {
        return best_lines;
    }

    let mut wrapped: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in words {
        let candidate_len = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if !current.is_empty() && candidate_len > max_chars {
            wrapped.push(current);
            current = (*word).to_string();
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        wrapped.push(current);
    }
    wrapped
}

/// Construye `(style_line, dialogue_line)` para el título superior del reel
/// (portado de `build_hook_title_ass` en `captions.py` de SupoClip).
///
/// Se ubica en la zona segura superior (`Alignment = 8`), hereda la tipografía y
/// paleta del [`CaptionStyle`], resalta números y `POWER_WORDS`, y entra con
/// fade + pop durante los primeros ~4 s del clip.
fn build_hook_title_ass(
    raw_title: &str,
    style: &CaptionStyle,
    out_w: u32,
    out_h: u32,
    duration_ms: u64,
) -> Option<(String, String)> {
    let font_name = style.font.unwrap_or("Sans");
    let force_uppercase = style.uppercase || style.font == Some(FONT_THEBOLDFONT_FAMILY);
    let base_px = style
        .title_font_size
        .map(|px| px.clamp(TITLE_FONT_SIZE_MIN, TITLE_FONT_SIZE_MAX))
        .unwrap_or_else(|| ((style.font_size as f32 * 0.82) as u32).clamp(34, 66));

    let lines = split_title_lines(raw_title, force_uppercase, base_px, out_w);
    if lines.is_empty() {
        return None;
    }

    let primary = style.primary_color;
    let highlight = style.emphasis_color.unwrap_or(style.highlight_color);
    let has_outline = style.stroke_color.is_some() && style.stroke_width > 0;
    let border_style = if !has_outline && style.background {
        3
    } else {
        1
    };
    let outline_color = if border_style == 3 {
        style.background_color
    } else {
        style.stroke_color.unwrap_or("&H00000000&")
    };
    let back_color = style.background_color;

    let margin_x = 48u32.max((out_w as f32 * HOOK_TITLE_TOP_MARGIN_FRAC) as u32);
    let usable_width = out_w.saturating_sub(margin_x.saturating_mul(2)).max(120);
    let max_chars = 8usize.max((usable_width as f32 / (base_px as f32 * 0.52)) as usize);
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1);
    let hook_px = if longest > max_chars {
        ((usable_width as f32 / (longest as f32 * 0.52)) as u32).clamp(24.min(base_px), base_px)
    } else {
        base_px
    };

    let mut outline_px = if has_outline {
        style
            .stroke_width
            .max((hook_px * style.stroke_width + 13) / 26)
    } else {
        0
    };
    if border_style == 3 {
        outline_px = 4u32.max(hook_px / 6);
    } else if outline_px == 0 {
        outline_px = 2u32.max(hook_px / 16);
    }
    let shadow_px = if style.shadow {
        2u32.max(hook_px / 20)
    } else {
        0
    };
    let (hook_alignment, margin_v) = match style.title_position {
        TitlePosition::Top => {
            let mv = 48u32
                .max((out_h as f32 * HOOK_TITLE_TOP_MARGIN_FRAC) as u32)
                .min(out_h);
            (8u32, mv)
        }
        TitlePosition::AboveSubtitles => (2u32, hook_above_subtitles_bottom_margin(style, out_h)),
    };

    let style_line = format!(
        "Style: Hook,{font_name},{hook_px},{primary},&H000000FF&,{outline_color},{back_color},\
         -1,0,0,0,100,100,0,0,{border_style},{outline_px},{shadow_px},{hook_alignment},60,60,{margin_v},1\n"
    );

    let rendered_lines: Vec<String> = lines
        .iter()
        .map(|line| {
            line.split_whitespace()
                .map(|word| {
                    let color = if is_emphasized_word(word) {
                        highlight
                    } else {
                        primary
                    };
                    format!("{{\\c{color}}}{}", escape_ass(word))
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let text = rendered_lines.join("\\N");

    let (start_ms, end_ms) = if duration_ms <= HOOK_TITLE_MIN_MS {
        (0, duration_ms.max(500))
    } else {
        let end = HOOK_TITLE_MS.min(HOOK_TITLE_MIN_MS.max(duration_ms.saturating_sub(250)));
        (120, end)
    };

    let mut entrance = String::from("\\fad(160,240)");
    if style.word_pop {
        entrance.push_str("\\fscx90\\fscy90\\t(0,160,\\fscx100\\fscy100)");
    }
    if style.glow {
        entrance.push_str("\\blur4");
    }

    let dialogue_line = format!(
        "Dialogue: 1,{},{},Hook,,0,0,0,,{{{entrance}}}{text}\n",
        ass_timestamp(start_ms),
        ass_timestamp(end_ms),
    );
    Some((style_line, dialogue_line))
}

/// Genera el archivo `.ass` completo con el estilo y animaciones de SupoClip,
/// sin título superior.
///
/// `out_w`/`out_h` se usan para el `PlayResX/Y` (libass escala en base a esto,
/// y si no coincide el texto sale mal de tamaño).
pub fn build_ass(cues: &[Cue], style: &CaptionStyle, out_w: u32, out_h: u32) -> String {
    build_ass_with_title(cues, style, None, 0, out_w, out_h)
}

/// Como [`build_ass`], pero quema además `hook_title` arriba del reel durante
/// el arranque del clip (igual que `build_assemblyai_ass_subtitles` en SupoClip).
pub fn build_ass_with_title(
    cues: &[Cue],
    style: &CaptionStyle,
    hook_title: Option<&str>,
    duration_ms: u64,
    out_w: u32,
    out_h: u32,
) -> String {
    let font_name = style.font.unwrap_or("Sans");
    let font_px = style.font_size;
    // ASS espera píxeles del `PlayRes`, no una fracción: el valor va tal cual.
    let margin_v = style.margin_v.min(out_h);

    let has_outline = style.stroke_color.is_some() && style.stroke_width > 0;
    let outline_color = style.stroke_color.unwrap_or("&H00000000&");
    let outline_px = if has_outline {
        style
            .stroke_width
            .max((font_px * style.stroke_width + 13) / 26)
    } else {
        0
    };
    let shadow_px = if style.shadow {
        2u32.max(font_px / 20)
    } else {
        0
    };
    let box_bord = (outline_px + 2).max(font_px / 5);
    let border_style = if style.background { 3 } else { 1 };

    let pos_y = match style.alignment {
        CaptionAlignment::Top => 0.15,
        CaptionAlignment::Center => 0.50,
        CaptionAlignment::Bottom => style.position_y,
    };
    let y_pos = safe_vertical_position(out_h, font_px, pos_y);
    let x_pos = out_w / 2;
    let glow_tag = if style.glow { "\\blur4" } else { "" };
    let line_prefix = format!("{{\\pos({x_pos},{y_pos}){glow_tag}}}");
    let font_tag = format!("\\fn{font_name}");

    let primary = style.primary_color;
    let highlight = style.highlight_color;
    let emphasis = style.emphasis_color.unwrap_or(highlight);
    let box_color = style.word_box_color.unwrap_or(highlight);
    // `THEBOLDFONT.ttf` es una fuente 100 % mayúsculas para ASCII (`a-z` dibuja
    // `A-Z`), pero no trae glifos con tilde (`áéíóúñ`). Si no pasamos el texto
    // a mayúsculas antes, `libass` dibuja `CANCI` en mayúscula y pide `ó`
    // minúscula a la fuente de fallback (`CANCIóN`). Forzar mayúsculas cuando
    // se usa `THEBOLDFONT` evita ese salto en español.
    let force_uppercase = style.uppercase || style.font == Some(FONT_THEBOLDFONT_FAMILY);
    let enable_emphasis =
        style.animation != CaptionAnimation::None && style.emphasis_color.is_some();

    let hook =
        hook_title.and_then(|title| build_hook_title_ass(title, style, out_w, out_h, duration_ms));

    let mut out = String::with_capacity(512 + cues.len() * 256);
    out.push_str("[Script Info]\n");
    out.push_str("ScriptType: v4.00+\n");
    out.push_str(&format!("PlayResX: {out_w}\n"));
    out.push_str(&format!("PlayResY: {out_h}\n"));
    // `WrapStyle: 0` (smart wrap con línea superior más ancha): si aún después
    // de acotar por presupuesto de caracteres una palabra o par de palabras
    // supera `PlayResX - MarginL - MarginR` (960 px), libass la baja a un
    // segundo renglón centrado en vez de recortarla fuera del cuadro (que es lo
    // que hacía `WrapStyle: 2`).
    out.push_str("WrapStyle: 0\n");
    out.push_str("ScaledBorderAndShadow: yes\n");
    out.push('\n');
    out.push_str("[V4+ Styles]\n");
    out.push_str(
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n",
    );
    out.push_str(&format!(
        "Style: Default,{font_name},{font_px},{primary},&H000000FF&,{outline_color},{back},\
         -1,0,0,0,100,100,0,0,{border_style},{outline_px},{shadow_px},{an},60,60,{mv},1\n",
        back = style.background_color,
        an = style.alignment.ass_code(),
        mv = margin_v,
    ));
    if let Some((hook_style, _)) = &hook {
        out.push_str(hook_style);
    }
    out.push('\n');
    out.push_str("[Events]\n");
    out.push_str(
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );
    if let Some((_, hook_dialogue)) = &hook {
        out.push_str(hook_dialogue);
    }

    // Reagrupamos las palabras según `style.max_words_per_line` (3 en Hormozi/MrBeast,
    // 4 en Default/TikTok/Neon, 5 en Podcast, 6 en Minimal). Si algún `Cue` se
    // armó a mano sin `words`, usamos su `text` completo como una palabra.
    let all_words: Vec<CueWord> = cues
        .iter()
        .flat_map(|cue| {
            if cue.words.is_empty() {
                let trimmed = cue.text.trim();
                if trimmed.is_empty() {
                    Vec::new()
                } else {
                    vec![CueWord {
                        text: trimmed.to_string(),
                        start_ms: cue.start_ms,
                        end_ms: cue.end_ms.max(cue.start_ms + 300),
                    }]
                }
            } else {
                cue.words.clone()
            }
        })
        .collect();

    let chunk_size = style.max_words_per_line.max(1);
    let line_entrance = if style.word_pop {
        "{\\fscx92\\fscy92\\t(0,140,\\fscx100\\fscy100)}"
    } else {
        ""
    };

    for chunk in chunk_cue_words(&all_words, chunk_size) {
        if chunk.is_empty() {
            continue;
        }
        let chunk_start = chunk[0].start_ms;
        let chunk_end = chunk[chunk.len() - 1].end_ms.max(chunk_start + 300);

        match style.animation {
            CaptionAnimation::Karaoke => {
                for (local_i, word) in chunk.iter().enumerate() {
                    let start = word.start_ms;
                    let raw_end = if local_i + 1 < chunk.len() {
                        chunk[local_i + 1].start_ms
                    } else {
                        chunk_end
                    };
                    let end = raw_end.max(start + 50);

                    let mut parts = Vec::with_capacity(chunk.len());
                    for (local_j, other) in chunk.iter().enumerate() {
                        let disp = format_word_text(&other.text, force_uppercase);
                        if local_j == local_i {
                            // Palabra activa: se distingue por color (y pastilla opcional en Hormozi),
                            // sin escalar palabras individuales para que la línea no vibre.
                            let mut tags = format!("{font_tag}\\c{highlight}");
                            if style.word_box {
                                tags.push_str(&format!("\\3c{box_color}\\bord{box_bord}\\shad0"));
                            }
                            parts.push(format!("{{{tags}}}{disp}"));
                        } else {
                            let color = if enable_emphasis && is_emphasized_word(&other.text) {
                                emphasis
                            } else {
                                primary
                            };
                            let mut tags = format!("{font_tag}\\c{color}");
                            if style.word_box {
                                tags.push_str(&format!(
                                    "\\3c{outline_color}\\bord{outline_px}\\shad{shadow_px}"
                                ));
                            }
                            parts.push(format!("{{{tags}}}{disp}"));
                        }
                    }

                    let entrance = if local_i == 0 { line_entrance } else { "" };
                    out.push_str(&format!(
                        "Dialogue: 0,{},{},Default,,0,0,0,,{line_prefix}{entrance}{}\n",
                        ass_timestamp(start),
                        ass_timestamp(end),
                        parts.join(" "),
                    ));
                }
            }
            animation => {
                let mut spans = Vec::with_capacity(chunk.len());
                for word in chunk {
                    let disp = format_word_text(&word.text, force_uppercase);
                    let color = if enable_emphasis && is_emphasized_word(&word.text) {
                        emphasis
                    } else {
                        primary
                    };
                    spans.push(format!("{{{font_tag}\\c{color}}}{disp}"));
                }
                let effect = match animation {
                    CaptionAnimation::Fade => "{\\fad(120,120)}",
                    CaptionAnimation::Pop => {
                        "{\\fscx88\\fscy88\\t(0,130,\\fscx106\\fscy106)\\t(130,250,\\fscx100\\fscy100)}"
                    }
                    CaptionAnimation::Bounce => {
                        "{\\fscx70\\fscy70\\t(0,120,\\fscx112\\fscy112)\\t(120,240,\\fscx100\\fscy100)}"
                    }
                    CaptionAnimation::None | CaptionAnimation::Karaoke => "",
                };
                out.push_str(&format!(
                    "Dialogue: 0,{},{},Default,,0,0,0,,{line_prefix}{effect}{}\n",
                    ass_timestamp(chunk_start),
                    ass_timestamp(chunk_end),
                    spans.join(" "),
                ));
            }
        }
    }
    out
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

    #[test]
    fn timestamp_uses_centiseconds_not_milliseconds() {
        assert_eq!(ass_timestamp(0), "0:00:00.00");
        assert_eq!(ass_timestamp(1_500), "0:00:01.50");
        assert_eq!(ass_timestamp(61_230), "0:01:01.23");
        assert_eq!(ass_timestamp(3_723_456), "1:02:03.45");
    }

    #[test]
    fn cues_are_relative_to_segment_start() {
        let words = vec![word("hola", 10_000, 10_500), word("mundo", 10_500, 11_000)];
        let cues = build_cues(&words, 10_000, 12_000);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, 0);
        assert_eq!(cues[0].end_ms, 1_000);
        assert_eq!(cues[0].text, "hola mundo");
        assert_eq!(cues[0].words.len(), 2);
        assert_eq!(cues[0].words[0].start_ms, 0);
        assert_eq!(cues[0].words[1].start_ms, 500);
    }

    #[test]
    fn words_outside_segment_are_dropped() {
        let words = vec![
            word("antes", 0, 500),
            word("pegada_anterior.", 8_500, 9_000),
            word("dentro", 10_000, 10_500),
            word("pegada_siguiente", 12_000, 12_500),
            word("despues", 30_000, 30_500),
        ];
        let cues = build_cues(&words, 9_000, 12_000);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "dentro");
    }

    #[test]
    fn long_segments_are_chunked() {
        let words: Vec<Word> = (0..10)
            .map(|i| word(&format!("w{i}"), i * 300, i * 300 + 280))
            .collect();
        let cues = build_cues(&words, 0, 3_000);
        assert_eq!(cues.len(), 3); // 4 + 4 + 2
        assert_eq!(cues[0].text, "w0 w1 w2 w3");
        assert_eq!(cues[2].text, "w8 w9");
    }

    #[test]
    fn zero_length_cues_get_a_minimum_duration() {
        let words = vec![word("x", 0, 0)];
        let cues = build_cues(&words, 0, 1_000);
        assert!(cues[0].end_ms >= cues[0].start_ms + 300);
    }

    #[test]
    fn ass_braces_are_escaped() {
        let text = escape_ass("{bold} y \\");
        assert_eq!(text, "\\{bold\\} y \\");
        // La barra insertada no debe quedar duplicada (seguiría abriendo bloque).
        assert!(!text.contains("\\\\{"));
    }

    #[test]
    fn newlines_become_spaces() {
        assert_eq!(escape_ass("uno\ndos"), "uno dos");
    }

    #[test]
    fn hex_to_ass_color_inverts_alpha_and_swaps_rgb_to_bgr() {
        assert_eq!(hex_to_ass_color("#FFFFFF").unwrap(), "&H00FFFFFF&");
        assert_eq!(hex_to_ass_color("#FFE000").unwrap(), "&H0000E0FF&");
        assert_eq!(hex_to_ass_color("#00FF66").unwrap(), "&H0066FF00&");
        assert_eq!(hex_to_ass_color("#00000080").unwrap(), "&H7F000000&");
        assert_eq!(hex_to_ass_color("#1A1A1ACC").unwrap(), "&H331A1A1A&");
    }

    #[test]
    fn document_has_required_sections_and_karaoke_events() {
        let words = vec![word("uno", 0, 400), word("dos", 400, 800)];
        let cues = build_cues(&words, 0, 1_000);
        let ass = build_ass(&cues, &CaptionStyle::default(), OUT_W_CONST, OUT_H_CONST);

        for section in ["[Script Info]", "[V4+ Styles]", "[Events]"] {
            assert!(ass.contains(section), "falta {section}");
        }
        // PlayRes debe reflejar la resolución real, si no libass escala mal.
        assert!(ass.contains("PlayResX: 1080"));
        assert!(ass.contains("PlayResY: 1920"));
        // Estilo Default de SupoClip usa THE BOLD FONT (FREE VERSION).
        assert!(ass.contains("Style: Default,THE BOLD FONT (FREE VERSION),62,"));

        // Dos palabras en karaoke generan 2 eventos Dialogue consecutivos:
        // 1) "uno" resaltado en amarillo (&H0000E0FF&) con pop de entrada, "dos" en blanco (&H00FFFFFF&).
        // 2) "uno" en blanco, "dos" resaltado en amarillo, sin repetir el pop de entrada.
        let dialogues: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue:")).collect();
        assert_eq!(dialogues.len(), 2, "ass:\n{ass}");
        assert!(
            dialogues[0].contains("0:00:00.00,0:00:00.40")
                && dialogues[0].contains("\\fscx92\\fscy92\\t(0,140,\\fscx100\\fscy100)")
                && dialogues[0].contains("\\c&H0000E0FF&}UNO")
                && dialogues[0].contains("\\c&H00FFFFFF&}DOS"),
            "evento 0 inesperado: {}",
            dialogues[0]
        );
        assert!(
            dialogues[1].contains("0:00:00.40,0:00:00.80")
                && !dialogues[1].contains("\\fscx92")
                && dialogues[1].contains("\\c&H00FFFFFF&}UNO")
                && dialogues[1].contains("\\c&H0000E0FF&}DOS"),
            "evento 1 inesperado: {}",
            dialogues[1]
        );

        // Bug real: multiplicar `margin_v` por la altura lo mandaba a 499200 y
        // los subtítulos quedaban fuera de cuadro sin que nada fallara.
        assert!(
            ass.contains(",60,60,260,1"),
            "MarginV debe quedar en píxeles: {ass}"
        );
        assert!(!ass.contains("499200"));
    }

    #[test]
    fn all_supoclip_presets_produce_valid_ass_with_distinct_features() {
        let words = vec![
            word("secret", 0, 300),
            word("10x", 300, 600),
            word("growth", 600, 900),
            word("today", 900, 1_200),
        ];
        let cues = build_cues(&words, 0, 1_500);

        for preset in CaptionPreset::ALL {
            let style = preset.style();
            let ass = build_ass(&cues, &style, OUT_W_CONST, OUT_H_CONST);
            assert!(ass.contains("[Events]"), "preset {}", preset.id());
            assert!(ass.contains("Dialogue:"), "preset {}", preset.id());
        }

        // Hormozi: mayúsculas, 3 palabras por línea (4 palabras -> 3 + 1 = 4 eventos karaoke)
        // y pastilla verde (\3c&H0049BF00&\bord...) detrás de la palabra activa.
        let hormozi = build_ass(
            &cues,
            &CaptionPreset::Hormozi.style(),
            OUT_W_CONST,
            OUT_H_CONST,
        );
        assert!(hormozi.contains("SECRET"));
        assert!(hormozi.contains("\\3c&H0049BF00&\\bord"));

        // Minimal: animación fade (1 solo Dialogue para las 4 palabras) y sin mayúsculas forzadas.
        let minimal = build_ass(
            &cues,
            &CaptionPreset::Minimal.style(),
            OUT_W_CONST,
            OUT_H_CONST,
        );
        let minimal_dialogues: Vec<&str> = minimal
            .lines()
            .filter(|l| l.starts_with("Dialogue:"))
            .collect();
        assert_eq!(minimal_dialogues.len(), 1);
        assert!(minimal_dialogues[0].contains("{\\fad(120,120)}"));

        // Neon: incluye \blur4.
        let neon = build_ass(
            &cues,
            &CaptionPreset::Neon.style(),
            OUT_W_CONST,
            OUT_H_CONST,
        );
        assert!(neon.contains("\\blur4"));
    }

    #[test]
    fn power_words_and_numbers_are_emphasized_when_idle() {
        assert!(is_emphasized_word("10x"));
        assert!(is_emphasized_word("90%"));
        assert!(is_emphasized_word("Secret!"));
        assert!(is_emphasized_word("increíble,"));
        assert!(!is_emphasized_word("hola"));
    }

    #[test]
    fn long_words_and_sentence_breaks_split_chunks_before_overflowing() {
        // Cuatro palabras largas en español (50+ chars en total) no deben quedar
        // en una sola línea de 4 palabras que se salga de los 1080 px.
        let words = vec![
            word("implementando", 0, 400),
            word("absolutamente", 400, 800),
            word("cualquier", 800, 1_200),
            word("configuración", 1_200, 1_600),
        ];
        let cues = build_cues(&words, 0, 2_000);
        let chunks = chunk_cue_words(&cues[0].words, 4);
        assert!(
            chunks.len() >= 2,
            "palabras largas deben partirse en varios bloques: {chunks:?}"
        );

        // Y un punto intermedio corta el bloque para no pegar dos oraciones.
        let sentence_words = vec![
            word("listo.", 0, 300),
            word("arrancamos", 300, 600),
            word("ahora", 600, 900),
        ];
        let sentence_cues = build_cues(&sentence_words, 0, 1_000);
        let sentence_chunks = chunk_cue_words(&sentence_cues[0].words, 4);
        assert_eq!(sentence_chunks.len(), 2);
        assert_eq!(sentence_chunks[0].len(), 1);
        assert_eq!(sentence_chunks[1].len(), 2);
    }

    #[test]
    fn embedded_fonts_are_non_empty_ttf_files() {
        assert_eq!(EMBEDDED_FONTS.len(), 2);
        for (name, bytes) in EMBEDDED_FONTS {
            assert!(name.ends_with(".ttf"));
            assert!(bytes.len() > 10_000, "{name} demasiado chico");
        }
    }

    #[test]
    fn alignment_codes_map_to_ass_convention() {
        assert_eq!(CaptionAlignment::Top.ass_code(), 8);
        assert_eq!(CaptionAlignment::Center.ass_code(), 5);
        assert_eq!(CaptionAlignment::Bottom.ass_code(), 2);
    }

    #[test]
    fn sanitize_hook_title_strips_quotes_hashtags_and_caps_length() {
        assert_eq!(
            sanitize_hook_title("  \"El error de $40k que veo siempre. #podcast #dev\" "),
            Some("El error de $40k que veo siempre".into())
        );
        // Conserva signos de pregunta y exclamación porque son parte del gancho.
        assert_eq!(
            sanitize_hook_title("¿Por qué el 90% falla en producción?"),
            Some("¿Por qué el 90% falla en producción?".into())
        );
        // Más de 10 palabras se recorta al límite de palabras.
        let eleven = "uno dos tres cuatro cinco seis siete ocho nueve diez once doce";
        assert_eq!(
            sanitize_hook_title(eleven)
                .unwrap()
                .split_whitespace()
                .count(),
            HOOK_TITLE_MAX_WORDS
        );
        assert_eq!(sanitize_hook_title("   \"\" ... #tag  "), None);
    }

    #[test]
    fn hook_title_renders_in_top_safe_area_with_balanced_lines_and_power_accents() {
        let cues = build_cues(&[word("hola", 0, 500)], 0, 10_000);
        let ass = build_ass_with_title(
            &cues,
            &CaptionStyle::default(),
            Some("El secreto que el 90% de los equipos ignora siempre en producción"),
            10_000,
            OUT_W_CONST,
            OUT_H_CONST,
        );

        // Estilo `Hook` alineado arriba-centro (`8`) con margen superior `round(1920 * 0.07) = 134`.
        assert!(
            ass.contains("Style: Hook,THE BOLD FONT (FREE VERSION),")
                && ass.contains(",8,60,60,134,1"),
            "falta Style Hook arriba-centro:\n{ass}"
        );

        // Evento en capa 1 entre 0.12 s y 4.00 s, partido en 2 líneas balanceadas (`\N`),
        // con fade+pop y acento amarillo en "SECRETO", "90%" y "SIEMPRE".
        let hook_event = ass
            .lines()
            .find(|l| l.starts_with("Dialogue: 1,") && l.contains(",Hook,"))
            .expect("debe emitir Dialogue para Hook");
        assert!(hook_event.contains("0:00:00.12,0:00:04.00"), "{hook_event}");
        assert!(hook_event.contains("\\fad(160,240)"), "{hook_event}");
        assert!(
            hook_event.contains("\\fscx90\\fscy90\\t(0,160,\\fscx100\\fscy100)"),
            "{hook_event}"
        );
        assert!(
            hook_event.contains("\\N"),
            "título largo debe balancearse en 2 líneas: {hook_event}"
        );
        assert!(
            hook_event.contains("{\\c&H0000E0FF&}SECRETO"),
            "{hook_event}"
        );
        assert!(hook_event.contains("{\\c&H0000E0FF&}90%"), "{hook_event}");
        assert!(
            hook_event.contains("{\\c&H00FFFFFF&}EQUIPOS"),
            "{hook_event}"
        );
    }

    #[test]
    fn empty_or_short_clip_hook_title_behaves_safely() {
        let cues = build_cues(&[], 0, 1_200);
        // Título vacío -> no agrega estilo ni evento `Hook`.
        let empty = build_ass_with_title(
            &cues,
            &CaptionStyle::default(),
            Some("   "),
            5_000,
            OUT_W_CONST,
            OUT_H_CONST,
        );
        assert!(!empty.contains("Style: Hook,"));
        assert!(!empty.contains(",Hook,"));

        // Clip corto (1.2 s <= 1.5 s) -> arranca en 0.00 s y dura hasta 1.20 s, incluso sin palabras.
        let short = build_ass_with_title(
            &cues,
            &CaptionStyle::default(),
            Some("Corto"),
            1_200,
            OUT_W_CONST,
            OUT_H_CONST,
        );
        assert!(short.contains("Dialogue: 1,0:00:00.00,0:00:01.20,Hook,"));
    }

    #[test]
    fn custom_title_font_size_and_ass_color_parser_work() {
        let style = CaptionStyle {
            title_font_size: Some(78),
            title_position: TitlePosition::AboveSubtitles,
            ..CaptionStyle::default()
        };
        let ass = build_ass_with_title(
            &[],
            &style,
            Some("Gancho corto"),
            5_000,
            OUT_W_CONST,
            OUT_H_CONST,
        );
        let expected_mv = hook_above_subtitles_bottom_margin(&style, OUT_H_CONST);
        assert!(
            ass.contains("Style: Hook,THE BOLD FONT (FREE VERSION),78,")
                && ass.contains(&format!(",2,60,60,{expected_mv},1")),
            "{ass}"
        );
        assert!(expected_mv > subtitle_bottom_margin(&style, OUT_H_CONST) + 150);
        assert_eq!(
            ass_color_to_rgba("&H0000E0FF&"),
            Some((0xFF, 0xE0, 0x00, 1.0))
        );
        let (_, _, _, alpha) = ass_color_to_rgba("&H7F000000&").unwrap();
        assert!((alpha - 128.0 / 255.0).abs() < 0.01);
    }

    const OUT_W_CONST: u32 = 1080;
    const OUT_H_CONST: u32 = 1920;
}
