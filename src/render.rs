//! Render de un clip vertical 9:16 con subtítulos quemados.
//!
//! El módulo tiene dos mitades bien separadas:
//!
//! - **Geometría y armado de comandos (puro)**: `centered_crop`,
//!   `scale_then_crop`, `clip_timing`, `build_filter_chain`, `render_args`.
//!   Todo se testea sin ejecutar ffmpeg.
//! - **`render_clip` (IO)**: une las piezas anteriores, escribe el `.ass`
//!   temporal y ejecuta ffmpeg. Su verificación real vive en
//!   `tests/ffmpeg_integration.rs`.
//!
//! Esa separación es la que permite que el 90% de los bugs de encuadre y de
//! sincronización se detecten en microsegundos.

use crate::face;
use crate::ffmpeg;
use crate::model::{Segment, Word};
use crate::subtitle::{self, CaptionStyle};
use anyhow::Context;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Ancho/alto objetivo: 9:16 = 0.5625.
pub const TARGET_RATIO: f64 = 9.0 / 16.0;

/// Resolución de entrega.
pub const OUT_W: u32 = 1080;
pub const OUT_H: u32 = 1920;

/// Un rectángulo de recorte en píxeles de la fuente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl CropRect {
    /// Fragmento del filtro `crop` de ffmpeg: `crop=w:h:x:y`.
    pub fn filter(&self) -> String {
        format!("crop={}:{}:{}:{}", self.w, self.h, self.x, self.y)
    }

    /// Centro horizontal de la caja (para reutilizarla al seguir una cara).
    pub fn center_x(&self) -> f64 {
        self.x as f64 + self.w as f64 / 2.0
    }

    /// Clampa un rectángulo a los límites de la fuente, manteniendo el tamaño.
    pub fn clamped(self, src_w: u32, src_h: u32) -> Self {
        let max_x = src_w.saturating_sub(self.w);
        let max_y = src_h.saturating_sub(self.h);
        Self {
            x: self.x.min(max_x),
            y: self.y.min(max_y),
            ..self
        }
    }
}

/// Redondea hacia abajo al par más cercano, **sin piso**. Para offsets: un
/// offset de 1 debe quedar en 0, no en 2.
///
/// H.264 con chroma 4:2:0 requiere ancho y alto pares, y offsets pares: un
/// crop impar se ve como desplazamiento de color. No es opcional.
pub fn even_floor(value: u32) -> u32 {
    value & !1
}

/// Como `even_floor`, pero con piso en 2 para **tamaños** de crop: un tamaño
/// cero en el filtro `crop` de ffmpeg es inválido.
pub fn even_size(value: u32) -> u32 {
    even_floor(value).max(2)
}

/// Calcula el recorte 9:16 **centrado** para una fuente de `src_w` x `src_h`.
///
/// - Fuente más ancha que 9:16 (horizontal, 16:9) → recorta a lo ancho.
/// - Fuente más angosta que 9:16 (cuadrada, vertical) → recorta a lo alto.
///
/// La caja resultante siempre queda **dentro** de la fuente; lo que sobre lo
/// cubre el `scale` del paso siguiente hasta 1080x1920.
pub fn centered_crop(src_w: u32, src_h: u32) -> CropRect {
    let src_w = even_size(src_w);
    let src_h = even_size(src_h);

    // Ancho que ocuparía el 9:16 completo a partir del alto.
    let full_w = (src_h as f64 * TARGET_RATIO).floor() as u32;
    if full_w <= src_w {
        let w = even_size(full_w);
        CropRect {
            x: even_floor(src_w.saturating_sub(w) / 2),
            y: 0,
            w,
            h: src_h,
        }
    } else {
        // La fuente es más angosta que 9:16: recortamos alto al 9:16 del ancho.
        let full_h = (src_w as f64 / TARGET_RATIO).floor() as u32;
        let h = even_size(full_h).min(src_h);
        CropRect {
            x: 0,
            y: even_floor(src_h.saturating_sub(h) / 2),
            w: src_w,
            h,
        }
    }
}

/// Recorte 9:16 centrado **en una coordenada X** dada (el centro de una cara).
/// Clampea para que nunca se salga de la fuente.
pub fn crop_around_x(src_w: u32, src_h: u32, center_x: f64) -> CropRect {
    let base = centered_crop(src_w, src_h);
    let desired = center_x - base.w as f64 / 2.0;
    let max_x = src_w.saturating_sub(base.w);
    let x = desired.round().clamp(0.0, max_x as f64) as u32;
    CropRect {
        x: even_floor(x),
        ..base
    }
}

/// Lienzo `scale` + `crop` equivalente al filtro encadenado final
/// (`scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920`).
///
/// Existe para testear la equivalencia en vez de confiar en el orden de filtros.
///
/// El escaneo previo encontró un borde real: con `scale=1.7822` el alto escalado
/// es `1924.8 → 1924`, y un `y` calculado como `(1924-1920)/2 = 2` **más** el
/// clamping a par podía dar `4`, dejando un pixel sin cubrir. Por eso los
/// offsets se alinean hacia abajo y se clampean contra el lienzo escalado.
pub fn scale_then_crop(src: CropRect) -> (f64, CropRect) {
    let scale = (OUT_W as f64 / src.w as f64).max(OUT_H as f64 / src.h as f64);
    let scaled_w = (src.w as f64 * scale).floor().max(OUT_W as f64) as u32;
    let scaled_h = (src.h as f64 * scale).floor().max(OUT_H as f64) as u32;

    let max_x = scaled_w - OUT_W;
    let max_y = scaled_h - OUT_H;
    let x = even_floor(((scaled_w - OUT_W) / 2).min(max_x));
    let y = even_floor(((scaled_h - OUT_H) / 2).min(max_y));
    (
        scale,
        CropRect {
            x,
            y,
            w: OUT_W,
            h: OUT_H,
        },
    )
}

// ---------------------------------------------------------------------------
// Tiempos del clip
// ---------------------------------------------------------------------------

/// Tramo efectivo de la fuente que se va a renderizar, ya acotado al video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipTiming {
    pub start_ms: u64,
    pub end_ms: u64,
    /// `true` si el pedido original excedía la duración del video y se recortó.
    /// La UI puede avisar "pediste 10 s, el video tiene 2 s" en vez de mentir.
    pub truncated: bool,
}

impl ClipTiming {
    pub fn duration_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    pub fn start_secs(&self) -> f64 {
        self.start_ms as f64 / 1000.0
    }

    pub fn duration_secs(&self) -> f64 {
        self.duration_ms() as f64 / 1000.0
    }
}

/// Acota un segmento pedido (por el LLM o por la heurística) a la duración
/// real de la fuente.
///
/// Reglas:
/// - Un segmento que empieza después de que termina el video no existe: error.
/// - Un segmento invertido (`end <= start`) es un error de parseo, no una
///   decisión editorial: error.
/// - Un final más allá del video se recorta (con `truncated = true`).
pub fn clip_timing(
    start_ms: u64,
    end_ms: u64,
    source_duration_ms: u64,
) -> anyhow::Result<ClipTiming> {
    if end_ms <= start_ms {
        anyhow::bail!("segmento inválido: termina ({end_ms} ms) antes de empezar ({start_ms} ms)");
    }
    if start_ms >= source_duration_ms {
        anyhow::bail!(
            "el segmento empieza en {start_ms} ms, después del final del video ({source_duration_ms} ms)"
        );
    }
    let clamped_end = end_ms.min(source_duration_ms);
    if clamped_end <= start_ms {
        anyhow::bail!("el segmento no deja ningún milisegundo dentro del video");
    }
    Ok(ClipTiming {
        start_ms,
        end_ms: clamped_end,
        truncated: clamped_end < end_ms,
    })
}

// ---------------------------------------------------------------------------
// Armado de comandos (puro)
// ---------------------------------------------------------------------------

/// Escapa una ruta para usarla como argumento de un filtro de ffmpeg.
///
/// El problema real: en Windows la ruta es `C:\Users\...` y tanto `\` como `:`
/// son especiales en el filtergraph (`:` separa opciones, `\` escapa). Se
/// normaliza la barra a `/` y se escapan los caracteres que rompen el parser.
/// Los espacios no hace falta escaparlos: el filtro va como **un solo**
/// argumento de `argv`.
///
/// Cada carácter lleva **tres** barras porque hay **dos** parsers anidados: el
/// del filtergraph consume una barra al armar el argumento del filtro, y el
/// parser de opciones del filtro consume otra al separar `clave=valor`. Con una
/// sola barra, una ruta con `:` termina partiendo el argumento (bug real: el
/// filtro `ass` interpretaba el pedazo siguiente como `original_size`).
pub fn escape_filter_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut escaped = String::with_capacity(normalized.len() + 24);
    for character in normalized.chars() {
        if matches!(
            character,
            '\\' | '\'' | ':' | '[' | ']' | ',' | ';' | '"' | '='
        ) {
            escaped.push_str(FILTER_ESCAPE);
        }
        escaped.push(character);
    }
    escaped
}

/// Tres barras: una por cada nivel de parseo (ver [`escape_filter_path`]).
const FILTER_ESCAPE: &str = "\\\\\\";

/// Cadena de filtros: recorte 9:16 → escala forzada a 1080×1920 → subtítulos.
///
/// Se construye acá, y no dentro de `render_clip`, para poder compararla en un
/// unit test y para que el test de integración use exactamente lo mismo.
pub fn build_filter_chain(
    source_crop: CropRect,
    scaled_crop: CropRect,
    ass_path: Option<&Path>,
) -> String {
    build_tracked_filter_chain(&source_crop.filter(), scaled_crop, ass_path)
}

/// Como [`build_filter_chain`], pero acepta un filtro `crop=...` dinámico
/// (generado por [`face::CropTrack::filter`]) para seguir la cara del hablante.
pub fn build_tracked_filter_chain(
    source_crop_filter: &str,
    scaled_crop: CropRect,
    ass_path: Option<&Path>,
) -> String {
    let mut chain = format!(
        "{source_crop_filter},scale={OUT_W}:{OUT_H}:force_original_aspect_ratio=increase,{}",
        scaled_crop.filter()
    );
    if let Some(path) = ass_path {
        chain.push_str(",ass=");
        chain.push_str(&escape_filter_path(path));
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            chain.push_str(":fontsdir=");
            chain.push_str(&escape_filter_path(parent));
        }
    }
    chain
}

/// Fades de 40 ms en los dos bordes del audio.
///
/// Un corte en seco sobre una onda produce un click audible, y el MVP exige
/// "audio sin clicks en los bordes". En clips demasiado cortos para dos fades
/// no se aplica nada.
pub fn audio_filter(duration_secs: f64) -> Option<String> {
    const FADE: f64 = 0.04;
    if duration_secs > 2.0 * FADE {
        Some(format!(
            "afade=t=in:st=0:d={FADE},afade=t=out:st={:.3}:d={FADE}",
            duration_secs - FADE
        ))
    } else {
        None
    }
}

/// Argumentos completos de ffmpeg para renderizar un clip (CPU `libx264`).
///
/// Puro para poder verificar el detalle que más rompe: **`-ss` va antes de
/// `-i`**. Con seek de entrada los timestamps del clip arrancan en 0, que es
/// lo que asumen los cues del `.ass`. Con seek de salida, los subtítulos se
/// corren exactamente los segundos que se buscaron.
pub fn render_args(
    source: &Path,
    out: &Path,
    timing: ClipTiming,
    filter: &str,
    has_audio: bool,
) -> Vec<OsString> {
    render_args_with_encoder(
        source,
        out,
        timing,
        filter,
        has_audio,
        ffmpeg::VideoEncoder::Libx264,
    )
}

/// Como [`render_args`], eligiendo entre CPU (`libx264`) y GPU NVIDIA (`h264_nvenc`).
pub fn render_args_with_encoder(
    source: &Path,
    out: &Path,
    timing: ClipTiming,
    filter: &str,
    has_audio: bool,
    encoder: ffmpeg::VideoEncoder,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-nostdin".into(),
        "-hide_banner".into(),
        "-nostats".into(),
        "-y".into(),
        "-ss".into(),
        format!("{:.3}", timing.start_secs()).into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
        "-t".into(),
        format!("{:.3}", timing.duration_secs()).into(),
        "-map".into(),
        "0:v:0".into(),
        // El `?` es obligatorio: un video sin audio no debe romper el render.
        "-map".into(),
        "0:a?".into(),
        "-vf".into(),
        filter.into(),
    ];

    match encoder {
        ffmpeg::VideoEncoder::Libx264 => {
            args.extend([
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "medium".into(),
                "-crf".into(),
                "19".into(),
            ]);
        }
        ffmpeg::VideoEncoder::Nvenc => {
            args.extend([
                "-c:v".into(),
                "h264_nvenc".into(),
                "-preset".into(),
                "p4".into(),
                "-rc".into(),
                "vbr".into(),
                "-cq".into(),
                "21".into(),
                "-b:v".into(),
                "0".into(),
            ]);
        }
    }
    args.extend(["-pix_fmt".into(), "yuv420p".into()]);

    if has_audio {
        args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        if let Some(filter) = audio_filter(timing.duration_secs()) {
            args.extend(["-af".into(), filter.into()]);
        }
    }

    args.extend([
        "-movflags".into(),
        "+faststart".into(),
        out.as_os_str().to_os_string(),
    ]);
    args
}

// ---------------------------------------------------------------------------
// Render (IO)
// ---------------------------------------------------------------------------

/// Todo lo que hace falta para renderizar un clip.
pub struct RenderRequest<'a> {
    pub source: &'a Path,
    pub segment: &'a Segment,
    pub words: &'a [Word],
    pub out: &'a Path,
    pub style: &'a CaptionStyle,
}

/// Lo que realmente se produjo. Devolverlo permite que el test verifique la
/// geometría y la duración del archivo, en vez de confiar en que el proceso
/// salió con 0.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderReceipt {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub start_ms: u64,
    pub end_ms: u64,
    pub had_audio: bool,
}

/// Renderiza un segmento de `source` como clip vertical 9:16 con subtítulos
/// quemados.
pub fn render_clip(ffmpeg: &Path, request: &RenderRequest<'_>) -> anyhow::Result<RenderReceipt> {
    let info = ffmpeg::probe_video(ffmpeg, request.source)
        .with_context(|| format!("no se pudo leer {}", request.source.display()))?;
    let source_duration_ms = (info.duration_secs * 1000.0).round() as u64;

    let timing = clip_timing(
        request.segment.start_ms,
        request.segment.end_ms,
        source_duration_ms,
    )
    .with_context(|| {
        format!(
            "segmento fuera del video {} ({source_duration_ms} ms)",
            request.source.display()
        )
    })?;

    // Cues relativos al inicio del clip. Se usan los tiempos **ya recortados**:
    // si el segmento pedía 10 s de un video de 2 s, no debe quedar texto
    // flotando después del final. El título del segmento se quema arriba del
    // reel durante el arranque, igual que `hook_title` en SupoClip.
    let cues = subtitle::build_cues(request.words, timing.start_ms, timing.end_ms);
    let ass = subtitle::build_ass_with_title(
        &cues,
        request.style,
        Some(&request.segment.title),
        timing.duration_ms(),
        OUT_W,
        OUT_H,
    );

    // TempDir se libera solo, incluso si ffmpeg falla a mitad de camino.
    let temp = tempfile::Builder::new()
        .prefix("freereels-render-")
        .tempdir()
        .context("no se pudo crear el directorio temporal para los subtítulos")?;
    let ass_path = temp.path().join("captions.ass");
    std::fs::write(&ass_path, ass)
        .with_context(|| format!("no se pudo escribir {}", ass_path.display()))?;
    for (font_file, font_bytes) in subtitle::EMBEDDED_FONTS {
        let font_path = temp.path().join(font_file);
        std::fs::write(&font_path, font_bytes)
            .with_context(|| format!("no se pudo escribir la fuente {}", font_path.display()))?;
    }

    let track = face::track_segment(ffmpeg, request.source, timing, info.width, info.height)
        .unwrap_or_else(|_| face::CropTrack::centered(info.width, info.height));
    let (_, scaled_crop) = scale_then_crop(track.base);
    let filter = build_tracked_filter_chain(&track.filter(), scaled_crop, Some(&ass_path));

    if let Some(parent) = request.out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("no se pudo crear {}", parent.display()))?;
    }

    let encoder = ffmpeg::preferred_video_encoder(ffmpeg);
    let args = render_args_with_encoder(
        request.source,
        request.out,
        timing,
        &filter,
        info.has_audio,
        encoder,
    );
    if let Err(err) = ffmpeg::exec(ffmpeg, args) {
        if encoder != ffmpeg::VideoEncoder::Libx264 {
            crate::log::warn(format!(
                "[render] {} falló ({err:#}); reintentando con libx264 en CPU",
                encoder.as_str()
            ));
            let fallback =
                render_args(request.source, request.out, timing, &filter, info.has_audio);
            ffmpeg::exec(ffmpeg, fallback).with_context(|| {
                format!(
                    "ffmpeg falló al renderizar el clip {} ({}–{} ms)",
                    request.out.display(),
                    timing.start_ms,
                    timing.end_ms
                )
            })?;
        } else {
            return Err(err).with_context(|| {
                format!(
                    "ffmpeg falló al renderizar el clip {} ({}–{} ms)",
                    request.out.display(),
                    timing.start_ms,
                    timing.end_ms
                )
            });
        }
    }

    // Verificamos lo producido, no lo pedido: ffmpeg puede aceptar el comando
    // y devolver otra geometría.
    let produced = ffmpeg::probe_video(ffmpeg, request.out)
        .with_context(|| format!("el clip {} no es legible", request.out.display()))?;
    if (produced.width, produced.height) != (OUT_W, OUT_H) {
        anyhow::bail!(
            "geometría inesperada en {}: {}×{} (se esperaba {}×{})",
            request.out.display(),
            produced.width,
            produced.height,
            OUT_W,
            OUT_H
        );
    }

    Ok(RenderReceipt {
        path: request.out.to_path_buf(),
        width: produced.width,
        height: produced.height,
        duration_secs: produced.duration_secs,
        start_ms: timing.start_ms,
        end_ms: timing.end_ms,
        had_audio: produced.has_audio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landscape_1080p_crops_to_narrow_center() {
        // 1920x1080 → 1080 * 9/16 = 607.5, que se redondea a par hacia abajo: 606.
        let c = centered_crop(1920, 1080);
        assert_eq!(c.h, 1080);
        assert_eq!(c.w, 606);
        // (1920 - 606) / 2 = 657, alineado a par hacia abajo: 656.
        assert_eq!(c.x, 656);
        assert_eq!(c.y, 0);
        assert!(c.x.is_multiple_of(2) && c.w.is_multiple_of(2));
        // Lo que importa: el recorte queda centrado (±1 px es imperceptible).
        assert!((c.center_x() - 960.0).abs() <= 1.0);
    }

    #[test]
    fn four_by_three_source_is_handled() {
        // 640x480 → más ancha que 0.5625 pero menos que 16:9.
        let c = centered_crop(640, 480);
        assert_eq!(c.h, 480);
        assert_eq!(c.w, 270); // 480 * 0.5625 = 270
        assert_eq!(c.x, 184); // (640 - 270) / 2 = 185 → par hacia abajo
        assert!(c.w.is_multiple_of(2));
        assert!((c.center_x() - 320.0).abs() <= 1.0);
    }

    #[test]
    fn already_vertical_source_needs_no_width_crop() {
        // 1080x1920 ya es 9:16 exacto.
        let c = centered_crop(1080, 1920);
        assert_eq!(
            c,
            CropRect {
                x: 0,
                y: 0,
                w: 1080,
                h: 1920
            }
        );
    }

    #[test]
    fn square_source_crops_width_to_nine_sixteen() {
        // 1080x1080: en vez de recortar alto (lo que agrandaría y perdería
        // encuadre), recortamos ancho hasta el 9:16 del alto: 606x1080.
        let c = centered_crop(1080, 1080);
        assert_eq!(
            c,
            CropRect {
                x: 236,
                y: 0,
                w: 606,
                h: 1080
            }
        );
        let (scale, out) = scale_then_crop(c);
        // Para 606x1080 domina el factor del **ancho** (1.7822 > 1.7778): el
        // alto queda en 1924.75 y el clamp a par desperdicia los 4.75 px.
        assert!((scale - OUT_W as f64 / 606.0).abs() < 1e-9, "{scale}");
        assert!(scale * 1080.0 >= OUT_H as f64);
        assert_eq!((out.w, out.h), (OUT_W, OUT_H));
    }

    #[test]
    fn very_tall_source_crops_inside_the_height() {
        // 500x2000: en vez de recortar ancho (el 9:16 del alto no entra en
        // 500), recortamos alto a 888 y centramos verticalmente.
        let c = centered_crop(500, 2000);
        assert_eq!(
            c,
            CropRect {
                x: 0,
                y: 556,
                w: 500,
                h: 888
            }
        );
        let (_, out) = scale_then_crop(c);
        assert_eq!((out.w, out.h), (OUT_W, OUT_H));
    }

    #[test]
    fn never_returns_zero_sized_crop() {
        let c = centered_crop(1, 1);
        assert!(c.w >= 2 && c.h >= 2, "{c:?}");
        let c = centered_crop(0, 0);
        assert!(c.w >= 2 && c.h >= 2, "{c:?}");
    }

    #[test]
    fn all_dims_and_offsets_are_even() {
        for (w, h) in [
            (1920, 1080),
            (1280, 720),
            (3840, 2160),
            (640, 480),
            (1080, 1080),
            (1000, 1000),
            (1918, 1079),
        ] {
            let c = centered_crop(w, h);
            assert_eq!(c.w % 2, 0, "{w}x{h} → {c:?}");
            assert_eq!(c.h % 2, 0, "{w}x{h} → {c:?}");
            assert_eq!(c.x % 2, 0, "{w}x{h} → {c:?}");
            assert_eq!(c.y % 2, 0, "{w}x{h} → {c:?}");
            assert!(c.x + c.w <= w.max(2), "{w}x{h} → {c:?}");
            assert!(c.y + c.h <= h.max(2), "{w}x{h} → {c:?}");
        }
    }

    #[test]
    fn crop_around_x_follows_face_and_clamps() {
        let src_w = 1920;
        let base = centered_crop(src_w, 1080);

        // Cara en el centro: igual al centrado.
        assert_eq!(crop_around_x(1920, 1080, 960.0).x, base.x);

        // Cara a la izquierda: el crop se pega al borde 0.
        assert_eq!(crop_around_x(1920, 1080, 10.0).x, 0);

        // Cara a la derecha: se pega al máximo.
        let r = crop_around_x(1920, 1080, 1910.0);
        assert_eq!(r.x, src_w - base.w);

        // Cualquier X produce un rect válido.
        for cx in 0..=1920 {
            let r = crop_around_x(1920, 1080, cx as f64);
            assert!(r.x + r.w <= 1920, "cx={cx} → {r:?}");
            assert_eq!(r.x % 2, 0);
        }
    }

    #[test]
    fn scale_then_crop_lands_exactly_on_1080x1920() {
        for (w, h) in [
            (1920, 1080),
            (1280, 720),
            (640, 480),
            (1080, 1920),
            (1080, 1080),
        ] {
            let src = centered_crop(w, h);
            let (scale, out) = scale_then_crop(src);
            assert_eq!((out.w, out.h), (OUT_W, OUT_H), "{w}x{h}");

            // El crop nunca debe salirse del lienzo escalado (borde real: el
            // alto escalado trunca y deja un pixel, ver la doc de la función).
            let scaled_w = (src.w as f64 * scale).floor() as u32;
            let scaled_h = (src.h as f64 * scale).floor() as u32;
            assert!(
                out.x + out.w <= scaled_w,
                "{w}x{h} → {out:?} sobre {scaled_w}"
            );
            assert!(
                out.y + out.h <= scaled_h,
                "{w}x{h} → {out:?} sobre {scaled_h}"
            );
        }
    }

    #[test]
    fn filter_string_is_well_formed() {
        let c = CropRect {
            x: 12,
            y: 0,
            w: 606,
            h: 1080,
        };
        assert_eq!(c.filter(), "crop=606:1080:12:0");
    }

    fn args_as_strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn clip_timing_within_the_source_is_untouched() {
        let timing = clip_timing(5_000, 20_000, 60_000).unwrap();
        assert_eq!((timing.start_ms, timing.end_ms), (5_000, 20_000));
        assert!(!timing.truncated);
        assert_eq!(timing.duration_ms(), 15_000);
        assert!((timing.duration_secs() - 15.0).abs() < 1e-9);
        assert!((timing.start_secs() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn clip_timing_clamps_the_end_to_the_video() {
        // El riesgo del plan: el LLM pide 10 s de un video de 2 s.
        let timing = clip_timing(0, 10_000, 2_000).unwrap();
        assert_eq!((timing.start_ms, timing.end_ms), (0, 2_000));
        assert!(timing.truncated, "debe avisar que recortó");
    }

    #[test]
    fn clip_timing_rejects_a_start_after_the_video() {
        let error = clip_timing(9_000, 12_000, 2_000).unwrap_err();
        assert!(error.to_string().contains("después del final"));
    }

    #[test]
    fn clip_timing_rejects_inverted_ranges() {
        let error = clip_timing(5_000, 5_000, 60_000).unwrap_err();
        assert!(error.to_string().contains("segmento inválido"));
        assert!(clip_timing(9_000, 3_000, 60_000).is_err());
    }

    #[test]
    fn escape_filter_path_escapes_separators_for_two_parsers() {
        // En Unix un `:` es un nombre de archivo válido y rompe el filtergraph.
        // Tres barras: una la consume el filtergraph, otra el parser de
        // opciones del filtro.
        assert_eq!(
            escape_filter_path(Path::new("/tmp/a:b/captions.ass")),
            r"/tmp/a\\\:b/captions.ass"
        );
        // En Windows además hay que normalizar la barra.
        assert_eq!(
            escape_filter_path(Path::new(r"C:\Users\ana\Temp\captions.ass")),
            r"C\\\:/Users/ana/Temp/captions.ass"
        );
    }

    #[test]
    fn escape_filter_path_keeps_spaces_readable() {
        assert_eq!(
            escape_filter_path(Path::new("/tmp/mi carpeta/captions.ass")),
            "/tmp/mi carpeta/captions.ass"
        );
    }

    #[test]
    fn escape_filter_path_escapes_every_special_character() {
        // Sin comillas en el input para poder escribir el valor con raw string.
        assert_eq!(
            escape_filter_path(Path::new("/tmp/a,b[c];d=e'f/h.ass")),
            r"/tmp/a\\\,b\\\[c\\\]\\\;d\\\=e\\\'f/h.ass"
        );

        // La comilla doble rompería el raw string: se arma aparte.
        let quote = '"';
        let path = PathBuf::from(format!("/tmp/a{quote}b.ass"));
        assert_eq!(
            escape_filter_path(&path),
            format!("/tmp/a{}{quote}b.ass", "\\".repeat(3))
        );
    }

    #[test]
    fn filter_chain_crops_scales_and_burns_subtitles() {
        let source = centered_crop(1920, 1080);
        let (_, scaled) = scale_then_crop(source);
        let chain = build_filter_chain(source, scaled, Some(Path::new("/tmp/subs.ass")));

        assert_eq!(
            chain,
            "crop=606:1080:656:0,\
             scale=1080:1920:force_original_aspect_ratio=increase,\
             crop=1080:1920:0:2,ass=/tmp/subs.ass:fontsdir=/tmp"
        );
    }

    #[test]
    fn filter_chain_without_subtitles_has_no_ass() {
        let crop = centered_crop(640, 480);
        let (_, scaled) = scale_then_crop(crop);
        let chain = build_filter_chain(crop, scaled, None);
        assert!(!chain.contains("ass="));
        assert!(chain.starts_with("crop=270:480:184:0"));
    }

    #[test]
    fn audio_filter_fades_both_edges() {
        let filter = audio_filter(10.0).expect("10 s alcanzan para dos fades");
        assert!(filter.contains("afade=t=in:st=0:d=0.04"));
        assert!(filter.contains("afade=t=out:st=9.960:d=0.04"));
    }

    #[test]
    fn audio_filter_is_skipped_for_tiny_clips() {
        assert!(audio_filter(0.05).is_none());
        assert!(audio_filter(0.0).is_none());
    }

    #[test]
    fn render_args_seek_before_input() {
        // El bug que rompe la sincronización: buscar a la salida. `-ss` tiene
        // que ir ANTES de `-i`.
        let timing = ClipTiming {
            start_ms: 12_500,
            end_ms: 22_500,
            truncated: false,
        };
        let args = args_as_strings(&render_args(
            Path::new("/videos/input.mp4"),
            Path::new("/out/clip.mp4"),
            timing,
            "crop=606:1080:656:0",
            true,
        ));

        let seek = args.iter().position(|a| a == "-ss").unwrap();
        let input = args.iter().position(|a| a == "-i").unwrap();
        assert!(seek < input, "args: {args:?}");
        assert_eq!(args[seek + 1], "12.500");
        assert_eq!(args[input + 1], "/videos/input.mp4");

        let duration = args.iter().position(|a| a == "-t").unwrap();
        assert_eq!(args[duration + 1], "10.000");
    }

    #[test]
    fn render_args_map_audio_is_optional() {
        let args = args_as_strings(&render_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            ClipTiming {
                start_ms: 0,
                end_ms: 2_000,
                truncated: false,
            },
            "crop=2:2:0:0",
            true,
        ));
        // Sin el `?`, un video mudo hace fallar el render.
        let map = args.iter().position(|a| a == "-map").unwrap();
        assert_eq!(args[map + 1], "0:v:0");
        assert!(args.iter().any(|a| a == "0:a?"));
        assert!(
            !args.iter().any(|a| a == "0:a"),
            "el mapeo debe ser opcional"
        );
    }

    #[test]
    fn render_args_omit_audio_options_for_a_silent_video() {
        let args = args_as_strings(&render_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            ClipTiming {
                start_ms: 0,
                end_ms: 3_000,
                truncated: false,
            },
            "crop=2:2:0:0",
            false,
        ));
        assert!(!args.iter().any(|a| a == "-c:a"));
        assert!(!args.iter().any(|a| a == "-af"));
    }

    #[test]
    fn render_args_apply_the_audio_fade_and_faststart() {
        let args = args_as_strings(&render_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            ClipTiming {
                start_ms: 0,
                end_ms: 5_000,
                truncated: false,
            },
            "crop=2:2:0:0",
            true,
        ));
        let audio_filter = args.iter().position(|a| a == "-af").unwrap();
        assert!(args[audio_filter + 1].contains("afade=t=in"));
        assert!(args.iter().any(|a| a == "+faststart"));
        assert_eq!(args.last().unwrap(), "out.mp4");
    }

    #[test]
    fn render_args_use_nvenc_when_requested() {
        let args = args_as_strings(&render_args_with_encoder(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            ClipTiming {
                start_ms: 0,
                end_ms: 5_000,
                truncated: false,
            },
            "crop=2:2:0:0",
            true,
            ffmpeg::VideoEncoder::Nvenc,
        ));
        assert!(args.windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        assert!(args.windows(2).any(|w| w == ["-preset", "p4"]));
        assert!(args.windows(2).any(|w| w == ["-cq", "21"]));
        assert!(!args.iter().any(|a| a == "libx264"));
    }
}
