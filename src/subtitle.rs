//! Generación de subtítulos `.ass` sincronizados por palabra.
//!
//! ASS (Advanced SubStation Alpha) es el formato que entiende libass en
//! ffmpeg. La razón de usarlo y no SRT: permite estilos, contorno y
//! posicionamiento, y los clips verticales necesitan todo eso.
//!
//! Igual que `render`, este módulo es **puro**: no toca disco. Devuelve el
//! texto ASS y quien llama decide dónde guardarlo.

use crate::model::Word;

/// Estilo de subtítulos para 9:16.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptionStyle {
    /// Nombre de la familia instalada. `None` = la default de libass.
    pub font: Option<&'static str>,
    pub font_size: u32,
    /// De 0 a 1. Alineación horizontal del bloque de texto.
    ///
    /// Poner el texto en arcos (no centrado) evita tapar una cara que no está
    /// centrada, y es lo que hacen los clips de referencia.
    pub alignment: CaptionAlignment,
    /// Distancia al borde inferior en píxeles del lienzo de entrega
    /// (1080×1920), no una fracción. Un valor absoluto es lo que espera el
    /// campo `MarginV` de ASS y evita el bug de multiplicarlo por la altura:
    /// `260 * 1920 = 499200` deja el texto fuera de cuadro.
    pub margin_v: u32,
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
        Self {
            font: None,
            font_size: 64,
            alignment: CaptionAlignment::Bottom,
            margin_v: 260,
        }
    }
}

/// Una línea de subtítulo ya resuelta a tiempo local del clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// Milisegundos desde el inicio **del clip**, no de la fuente.
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Palabras por línea. Los estudios de lectura dicen 3-5; usamos 4.
pub const WORDS_PER_LINE: usize = 4;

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

/// Agrupa las palabras del segmento en cues de hasta `words_per_line`,
/// **restando el inicio del segmento** para obtener el tiempo local del clip.
///
/// Las palabras fuera del rango del segmento se descartan: si no, un clip que
/// empieza en medio de una frase mostraría texto que no se escucha.
pub fn build_cues(words: &[Word], segment_start_ms: u64, segment_end_ms: u64) -> Vec<Cue> {
    let mut cues: Vec<Cue> = Vec::new();
    let mut chunk: Vec<&Word> = Vec::new();

    for word in words {
        if !word_in_segment(word, segment_start_ms, segment_end_ms) {
            continue;
        }
        chunk.push(word);
        if chunk.len() >= WORDS_PER_LINE {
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
    let text = chunk
        .iter()
        .map(|w| w.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Cue {
        start_ms: start,
        end_ms: end,
        text,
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

/// Genera el archivo `.ass` completo.
///
/// `clip_ms` es la duración del clip: se usa para el `PlayResX/Y` (libass
/// escala en base a esto, y si no coincide el texto sale mal de tamaño).
pub fn build_ass(cues: &[Cue], style: &CaptionStyle, out_w: u32, out_h: u32) -> String {
    let font_name = style.font.unwrap_or("Sans");
    // ASS espera píxeles del `PlayRes`, no una fracción: el valor va tal cual.
    let margin_v = style.margin_v.min(out_h);

    let mut out = String::with_capacity(512 + cues.len() * 96);
    out.push_str("[Script Info]\n");
    out.push_str("ScriptType: v4.00+\n");
    out.push_str(&format!("PlayResX: {out_w}\n"));
    out.push_str(&format!("PlayResY: {out_h}\n"));
    out.push_str("WrapStyle: 0\n");
    out.push_str("ScaledBorderAndShadow: yes\n");
    out.push('\n');
    out.push_str("[V4+ Styles]\n");
    out.push_str(
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n",
    );
    // Amarillo &H0000FFFF+…: ASS usa AABBGGRR en hex, no RGB.
    out.push_str(&format!(
        "Style: Default,{font_name},{fs},&H0000FFFF,&H0000FFFF,&H00000000,&H80000000,\
         -1,0,0,0,100,100,0,0,1,4,2,{an},60,60,{mv},1\n",
        fs = style.font_size,
        an = style.alignment.ass_code(),
        mv = margin_v,
    ));
    out.push('\n');
    out.push_str("[Events]\n");
    out.push_str(
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );

    for cue in cues {
        if cue.text.trim().is_empty() {
            continue;
        }
        out.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            ass_timestamp(cue.start_ms),
            ass_timestamp(cue.end_ms),
            escape_ass(&cue.text),
        ));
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
    fn document_has_required_sections_and_matching_resolution() {
        let words = vec![word("uno", 0, 400), word("dos", 400, 800)];
        let cues = build_cues(&words, 0, 1_000);
        let ass = build_ass(&cues, &CaptionStyle::default(), OUT_W_CONST, OUT_H_CONST);

        for section in ["[Script Info]", "[V4+ Styles]", "[Events]"] {
            assert!(ass.contains(section), "falta {section}");
        }
        // PlayRes debe reflejar la resolución real, si no libass escala mal.
        assert!(ass.contains("PlayResX: 1080"));
        assert!(ass.contains("PlayResY: 1920"));
        assert!(ass.contains("Dialogue: 0,0:00:00.00,0:00:00.80,Default,,0,0,0,,uno dos"));
        // Bug real: multiplicar `margin_v` por la altura lo mandaba a 499200 y
        // los subtítulos quedaban fuera de cuadro sin que nada fallara.
        assert!(
            ass.contains(",60,60,260,1"),
            "MarginV debe quedar en píxeles: {ass}"
        );
        assert!(!ass.contains("499200"));
    }

    #[test]
    fn alignment_codes_map_to_ass_convention() {
        assert_eq!(CaptionAlignment::Top.ass_code(), 8);
        assert_eq!(CaptionAlignment::Center.ass_code(), 5);
        assert_eq!(CaptionAlignment::Bottom.ass_code(), 2);
    }

    const OUT_W_CONST: u32 = 1080;
    const OUT_H_CONST: u32 = 1920;
}
