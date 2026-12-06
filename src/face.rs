//! Seguimiento de cara con YuNet (ONNX vía `tract-onnx`) y cámara suavizada.
//!
//! Dos mitades bien separadas:
//!
//! - **Geometría, selección y suavizado (puro)**: [`dominant_face_x`],
//!   [`smooth_track`], [`simplify_keyframes`], [`crop_expr`]. Testeable sin
//!   ejecutar el modelo ni ffmpeg.
//! - **Detección y muestreo (IO / ONNX)**: [`Detector::detect`] y
//!   [`track_segment`] extraen frames a ~3 fps por pipe de ffmpeg y corren
//!   YuNet sobre el modelo embebido (`assets/models/face_detection_yunet_2023mar.onnx`).

use crate::render::{self, ClipTiming, CropRect};
use anyhow::Context;
use std::ffi::OsString;
use std::io::Cursor;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use tract_onnx::prelude::*;

/// Modelo YuNet (232 KB, MIT) embebido en el binario para que funcione desde
/// cualquier directorio de trabajo y en un `.app` / `.exe` instalado.
const YUNET_ONNX: &[u8] = include_bytes!("../assets/models/face_detection_yunet_2023mar.onnx");

const IN: usize = 640;
const CONF_THRESHOLD: f32 = 0.6;
const NMS_IOU: f32 = 0.3;

/// Frecuencia de muestreo de frames para el tracking (frames por segundo).
pub const SAMPLE_FPS: f64 = 5.0;

/// Tope de keyframes en la expresión `crop=...:x='...'` de ffmpeg.
pub const MAX_KEYFRAMES: usize = 60;

/// Una cara detectada en píxeles de la fuente.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

impl Face {
    pub fn center_x(&self) -> f64 {
        self.x as f64 + self.w as f64 / 2.0
    }

    pub fn area(&self) -> f64 {
        (self.w.max(0.0) as f64) * (self.h.max(0.0) as f64)
    }
}

/// Un punto de la trayectoria del recorte: en `t_secs`, el borde izquierdo está
/// en `x`. Si `cut` es `true`, hubo un corte de plano/hablante en este instante
/// y no se interpola desde el keyframe anterior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    pub t_secs: f64,
    pub x: u32,
    pub cut: bool,
}

/// Resultado del seguimiento para un clip: caja base 9:16 + keyframes de `x`.
#[derive(Debug, Clone, PartialEq)]
pub struct CropTrack {
    pub base: CropRect,
    pub keyframes: Vec<Keyframe>,
}

impl CropTrack {
    /// Recorte estático centrado (fallback cuando no hay caras o la fuente ya
    /// ocupa todo el ancho).
    pub fn centered(src_w: u32, src_h: u32) -> Self {
        let base = render::centered_crop(src_w, src_h);
        Self {
            base,
            keyframes: vec![Keyframe {
                t_secs: 0.0,
                x: base.x,
                cut: false,
            }],
        }
    }

    /// Filtro `crop=...` listo para insertar en la cadena `-vf` de ffmpeg.
    pub fn filter(&self) -> String {
        crop_expr(self.base, &self.keyframes)
    }
}

// ---------------------------------------------------------------------------
// Selección y suavizado de trayectoria (puro)
// ---------------------------------------------------------------------------

/// Elige el `center_x` de la cara dominante del frame.
///
/// Regla: **nunca promediar dos caras** (en un plano de dos personas, el
/// promedio encuadra la pared del medio). Se elige la cara de mayor área, con
/// un bonus de estabilidad (+35%) si su centro está cerca de `prev_x` (evita
/// saltar de hablante por un frame suelto).
pub fn dominant_face_x(faces: &[Face], prev_x: Option<f64>, src_w: u32) -> Option<f64> {
    if faces.is_empty() {
        return None;
    }
    let stability_radius = src_w as f64 * 0.14;
    faces
        .iter()
        .max_by(|a, b| {
            let weight = |f: &Face| {
                let mut w = f.area() * (f.score as f64);
                if let Some(px) = prev_x
                    && (f.center_x() - px).abs() <= stability_radius
                {
                    w *= 1.35;
                }
                w
            };
            weight(a).total_cmp(&weight(b))
        })
        .map(Face::center_x)
}

/// Convierte una serie de centros detectados (`Option<f64>` a `fps`) en
/// keyframes de coordenada `x` del crop, aplicando:
///
/// 1. Relleno de huecos (`None` conserva la última posición conocida, o el
///    centro del video si todavía no hubo cara).
/// 2. Filtro mediano de ventana 5 (elimina spikes de detección).
/// 3. Deadzone suave (7% del ancho del crop, ~42 px en 1080p) + spring
///    críticamente amortiguado (`omega = 2.2` rad/s) con velocidad máxima
///    acotada para emular un cabezal fluido de trípode.
///    Si el salto supera 32% del ancho (cambio de plano / hablante), marca
///    `cut = true` y corta en seco en vez de panear por el vacío.
/// 4. Simplificación que preserva los inicios y finales de cada meseta quieta
///    para que la interpolación lineal en ffmpeg mueva la cámara de forma
///    continua a 30/60 fps sin escalones.
pub fn smooth_track(samples: &[Option<f64>], src_w: u32, src_h: u32, fps: f64) -> CropTrack {
    let base = render::centered_crop(src_w, src_h);
    // Si el recorte ya abarca todo el ancho (video vertical), no hay paneo X.
    if base.w >= src_w || samples.is_empty() || samples.iter().all(Option::is_none) {
        return CropTrack::centered(src_w, src_h);
    }

    let first_known = samples
        .iter()
        .flatten()
        .copied()
        .next()
        .unwrap_or(src_w as f64 / 2.0);
    let mut filled = Vec::with_capacity(samples.len());
    let mut last = first_known;
    for s in samples {
        if let Some(x) = *s {
            last = x;
        }
        filled.push(last);
    }

    // 1. Filtro mediano (ventana 5 si hay suficientes muestras, 3 en clips cortos).
    let n = filled.len();
    let mut median = Vec::with_capacity(n);
    for i in 0..n {
        if n >= 5 {
            let a = filled[i.saturating_sub(2)];
            let b = filled[i.saturating_sub(1)];
            let c = filled[i];
            let d = filled[(i + 1).min(n - 1)];
            let e = filled[(i + 2).min(n - 1)];
            median.push(median5(a, b, c, d, e));
        } else {
            let a = filled[i.saturating_sub(1)];
            let b = filled[i];
            let c = filled[(i + 1).min(n - 1)];
            median.push(median3(a, b, c));
        }
    }

    // 2. Deadzone suave + spring críticamente amortiguado tipo cabezal fluido.
    let dt = 1.0 / fps.max(1.0);
    let deadzone = base.w as f64 * 0.07;
    let snap_threshold = src_w as f64 * 0.32;
    let max_speed = src_w as f64 * 0.35; // px/s máximos durante un paneo continuo
    let omega = 2.2_f64; // frecuencia natural baja = movimiento suave con inercia

    let mut pos = median[0];
    let mut vel = 0.0_f64;
    let mut target = pos;
    let mut raw_keyframes = Vec::with_capacity(n);

    for (i, &m) in median.iter().enumerate() {
        let delta = (m - pos).abs();
        let mut is_cut = false;
        if i > 0 && delta >= snap_threshold {
            // Cambio de plano/hablante: corte limpio.
            pos = m;
            vel = 0.0;
            target = m;
            is_cut = true;
        } else {
            // Deadzone continua: solo desplazamos el target por el excedente
            // fuera de la zona muerta para no pegar un tirón al cruzar el umbral.
            let err = m - target;
            if err.abs() > deadzone {
                target += err - err.signum() * deadzone;
            }
            // Spring críticamente amortiguado (solución analítica estable).
            let x0 = pos - target;
            let v0 = vel;
            let exp = (-omega * dt).exp();
            let next_pos = target + (x0 + (v0 + omega * x0) * dt) * exp;
            let next_vel = (v0 - omega * (v0 + omega * x0) * dt) * exp;

            let max_step = max_speed * dt;
            let step = (next_pos - pos).clamp(-max_step, max_step);
            pos += step;
            vel = next_vel.clamp(-max_speed, max_speed);
        }
        let rect = render::crop_around_x(src_w, src_h, pos);
        raw_keyframes.push(Keyframe {
            t_secs: i as f64 * dt,
            x: rect.x,
            cut: is_cut,
        });
    }

    let keyframes = simplify_keyframes(&raw_keyframes, MAX_KEYFRAMES);
    CropTrack { base, keyframes }
}

fn median3(a: f64, b: f64, c: f64) -> f64 {
    let mut v = [a, b, c];
    v.sort_by(f64::total_cmp);
    v[1]
}

fn median5(a: f64, b: f64, c: f64, d: f64, e: f64) -> f64 {
    let mut v = [a, b, c, d, e];
    v.sort_by(f64::total_cmp);
    v[2]
}

/// Simplifica la curva de keyframes preservando:
/// - los cortes de plano (`cut == true`),
/// - el primer y último punto de cada tramo quieto (para que la cámara no
///   empiece a derivar antes de tiempo al interpolar linealmente),
/// - y reduciendo puntos colineales hasta `max_keyframes`.
pub fn simplify_keyframes(keyframes: &[Keyframe], max_keyframes: usize) -> Vec<Keyframe> {
    if keyframes.is_empty() {
        return vec![Keyframe {
            t_secs: 0.0,
            x: 0,
            cut: false,
        }];
    }
    let max_keyframes = max_keyframes.max(1);

    // 1. Cuantizar micro-vibraciones menores a 4 px manteniendo el inicio y el
    //    fin de cada meseta quieta.
    let mut stabilized = Vec::with_capacity(keyframes.len());
    let mut anchor_x = keyframes[0].x;
    for &kf in keyframes {
        let x = if !kf.cut && kf.x.abs_diff(anchor_x) < 4 {
            anchor_x
        } else {
            anchor_x = kf.x;
            kf.x
        };
        stabilized.push(Keyframe { x, ..kf });
    }

    // 2. Eliminar puntos intermedios colineales (misma pendiente o meseta
    //    plana) salvo cuando hay un corte (`cut`).
    let mut compact: Vec<Keyframe> = Vec::with_capacity(stabilized.len());
    for kf in stabilized {
        if compact.len() >= 2 {
            let prev = compact[compact.len() - 1];
            let prev2 = compact[compact.len() - 2];
            if !prev.cut && !kf.cut {
                // Tres puntos con el mismo X: el del medio sobra.
                if prev2.x == prev.x && prev.x == kf.x {
                    compact.pop();
                } else {
                    // Si `prev` cae casi sobre la recta `prev2 -> kf` (error <= 3 px),
                    // podemos unir el tramo en una sola rampa lineal suave.
                    let dt_total = kf.t_secs - prev2.t_secs;
                    if dt_total > 1e-6 {
                        let frac = (prev.t_secs - prev2.t_secs) / dt_total;
                        let interp_x = prev2.x as f64 + (kf.x as f64 - prev2.x as f64) * frac;
                        if (prev.x as f64 - interp_x).abs() <= 3.0 && prev2.x != prev.x {
                            compact.pop();
                        }
                    }
                }
            }
        }
        compact.push(kf);
    }

    // 3. Un segundo punto de meseta (`prev.x == cur.x`) solo hace falta si el
    //    punto **siguiente** inicia un paneo continuo (`!next.cut && next.x != cur.x`).
    //    Si la meseta llega hasta el final del clip o termina en un corte en
    //    seco (`next.cut`), `crop_expr` ya mantiene `prev.x` constante.
    let mut trimmed: Vec<Keyframe> = Vec::with_capacity(compact.len());
    for (i, &kf) in compact.iter().enumerate() {
        if let Some(&prev) = trimmed.last()
            && !kf.cut
            && prev.x == kf.x
        {
            let next_starts_pan = compact
                .get(i + 1)
                .is_some_and(|next| !next.cut && next.x != kf.x);
            if !next_starts_pan {
                continue;
            }
        }
        trimmed.push(kf);
    }

    if trimmed.len() <= max_keyframes {
        return trimmed;
    }
    let mut out = Vec::with_capacity(max_keyframes);
    let last_idx = trimmed.len() - 1;
    for i in 0..max_keyframes {
        let idx = i * last_idx / (max_keyframes - 1).max(1);
        out.push(trimmed[idx]);
    }
    out
}

/// Genera el filtro `crop` de ffmpeg.
///
/// - Si la cámara no se mueve, devuelve `crop=w:h:x:y` fijo.
/// - Si se mueve, interpola linealmente `x(t)` entre keyframes consecutivos
///   (`x0 + pendiente * (t - t0)`) para que ffmpeg deslice el recorte de forma
///   continua en cada frame (30/60 fps), salvo en los cortes de plano
///   (`cut == true`), donde salta en seco al nuevo hablante.
pub fn crop_expr(base: CropRect, keyframes: &[Keyframe]) -> String {
    if keyframes.len() <= 1 || keyframes.iter().all(|k| k.x == keyframes[0].x) {
        let x = keyframes.first().map_or(base.x, |k| k.x);
        return CropRect { x, ..base }.filter();
    }

    let mut expr = keyframes.last().unwrap().x.to_string();
    for pair in keyframes.windows(2).rev() {
        let k0 = pair[0];
        let k1 = pair[1];
        let dt = k1.t_secs - k0.t_secs;
        let seg_expr = if k1.cut || k0.x == k1.x || dt <= 1e-3 {
            k0.x.to_string()
        } else {
            let slope = (k1.x as f64 - k0.x as f64) / dt;
            format!("trunc(({}{slope:+.1}*(t-{:.2}))/2)*2", k0.x, k0.t_secs)
        };
        expr = format!("if(lt(t\\,{:.2})\\,{seg_expr}\\,{expr})", k1.t_secs);
    }
    format!("crop={}:{}:x='{expr}':y={}", base.w, base.h, base.y)
}

// ---------------------------------------------------------------------------
// Inferencia con YuNet (ONNX) y muestreo por ffmpeg
// ---------------------------------------------------------------------------

type RunnableModel = std::sync::Arc<TypedSimplePlan>;

static MODEL: OnceLock<RunnableModel> = OnceLock::new();

fn runnable_model() -> anyhow::Result<&'static RunnableModel> {
    if let Some(m) = MODEL.get() {
        return Ok(m);
    }
    let mut cursor = Cursor::new(YUNET_ONNX);
    let loaded = tract_onnx::onnx()
        .model_for_read(&mut cursor)
        .map_err(|e| anyhow::anyhow!("no se pudo leer el modelo YuNet: {e}"))?
        .with_input_fact(0, f32::fact([1, 3, IN, IN]).into())
        .map_err(|e| anyhow::anyhow!("input fact YuNet: {e}"))?
        .into_optimized()
        .map_err(|e| anyhow::anyhow!("optimizar YuNet: {e}"))?
        .into_runnable()
        .map_err(|e| anyhow::anyhow!("compilar YuNet: {e}"))?;
    let _ = MODEL.set(loaded);
    Ok(MODEL.get().expect("MODEL recién inicializado"))
}

/// Detecta caras en un frame `RGB24` crudo de dimensiones `sw × sh`.
pub fn detect_faces(rgb24: &[u8], sw: u32, sh: u32) -> anyhow::Result<Vec<Face>> {
    let (sw, sh) = (sw as usize, sh as usize);
    anyhow::ensure!(
        rgb24.len() == sw * sh * 3,
        "tamaño de frame RGB24 inválido: {} bytes (esperado {})",
        rgb24.len(),
        sw * sh * 3
    );

    let model = runnable_model()?;
    let (chw, scale, off_x, off_y) = letterbox_bgr_chw(rgb24, sw, sh);
    let input =
        tract_ndarray::Array4::from_shape_vec((1, 3, IN, IN), chw).context("shape YuNet")?;
    let outs = model
        .run(tvec!(input.into_tensor().into()))
        .map_err(|e| anyhow::anyhow!("inferencia YuNet falló: {e}"))?;

    let views: Vec<Vec<f32>> = outs
        .iter()
        .take(9)
        .map(|o| {
            o.to_plain_array_view::<f32>()
                .map(|v| v.iter().copied().collect::<Vec<f32>>())
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| anyhow::anyhow!("salida YuNet inválida: {e}"))?;

    let raw = decode(
        [&views[0], &views[1], &views[2]],
        [&views[3], &views[4], &views[5]],
        [&views[6], &views[7], &views[8]],
        scale,
        off_x,
        off_y,
    );
    Ok(nms(raw))
}

/// Argumentos de ffmpeg para extraer frames `RGB24` a `SAMPLE_FPS` en una
/// resolución reducida (`sample_w × sample_h`), directo por stdout.
pub fn sample_frames_args(
    source: &Path,
    timing: ClipTiming,
    sample_w: u32,
    sample_h: u32,
) -> Vec<OsString> {
    vec![
        "-nostdin".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-ss".into(),
        format!("{:.3}", timing.start_secs()).into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
        "-t".into(),
        format!("{:.3}", timing.duration_secs()).into(),
        "-vf".into(),
        format!("fps={SAMPLE_FPS},scale={sample_w}:{sample_h}").into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "-".into(),
    ]
}

/// Analiza un tramo de `source` con YuNet y devuelve el [`CropTrack`] 9:16.
///
/// Escala los frames muestreados a un máximo de 640 px de lado antes de salir
/// de ffmpeg (YuNet trabaja a 640×640, así que transferir 4K por pipe solo
/// gastaría RAM y CPU).
pub fn track_segment(
    ffmpeg: &Path,
    source: &Path,
    timing: ClipTiming,
    src_w: u32,
    src_h: u32,
) -> anyhow::Result<CropTrack> {
    let base = render::centered_crop(src_w, src_h);
    if base.w >= src_w {
        return Ok(CropTrack::centered(src_w, src_h));
    }

    let ratio = (IN as f64 / src_w.max(1) as f64)
        .min(IN as f64 / src_h.max(1) as f64)
        .min(1.0);
    let sample_w = render::even_size((src_w as f64 * ratio).round() as u32);
    let sample_h = render::even_size((src_h as f64 * ratio).round() as u32);
    let scale_back_x = src_w as f64 / sample_w as f64;

    let args = sample_frames_args(source, timing, sample_w, sample_h);
    let mut cmd = Command::new(ffmpeg);
    cmd.args(&args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .output()
        .with_context(|| format!("no se pudo muestrear frames de {}", source.display()))?;
    if !output.status.success() {
        anyhow::bail!(
            "ffmpeg falló al muestrear frames: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let frame_bytes = (sample_w as usize) * (sample_h as usize) * 3;
    if frame_bytes == 0 || output.stdout.len() < frame_bytes {
        return Ok(CropTrack::centered(src_w, src_h));
    }

    let mut samples = Vec::new();
    let mut prev_x: Option<f64> = None;
    for chunk in output.stdout.chunks_exact(frame_bytes) {
        let mut faces = detect_faces(chunk, sample_w, sample_h)?;
        for f in &mut faces {
            f.x *= scale_back_x as f32;
            f.w *= scale_back_x as f32;
        }
        let chosen = dominant_face_x(&faces, prev_x, src_w);
        if chosen.is_some() {
            prev_x = chosen;
        }
        samples.push(chosen);
    }

    Ok(smooth_track(&samples, src_w, src_h, SAMPLE_FPS))
}

/// RGB24 → CHW BGR f32 con letterbox a `IN × IN`.
fn letterbox_bgr_chw(src: &[u8], sw: usize, sh: usize) -> (Vec<f32>, f32, f32, f32) {
    let scale = (IN as f32 / sw as f32).min(IN as f32 / sh as f32);
    let nw = ((sw as f32 * scale).round() as usize).min(IN);
    let nh = ((sh as f32 * scale).round() as usize).min(IN);
    let off_x = ((IN - nw) / 2) as f32;
    let off_y = ((IN - nh) / 2) as f32;

    let mut chw = vec![0.0f32; 3 * IN * IN];
    let plane = IN * IN;
    for dy in 0..nh {
        let sy = ((dy as f32 + 0.5) / scale - 0.5).clamp(0.0, sh as f32 - 1.0);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        for dx in 0..nw {
            let sx = ((dx as f32 + 0.5) / scale - 0.5).clamp(0.0, sw as f32 - 1.0);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let px = |x: usize, y: usize, c: usize| src[(y * sw + x) * 3 + c] as f32;
            let (ox, oy) = (dx + off_x as usize, dy + off_y as usize);
            for (c, ch) in [(0usize, 2usize), (1, 1), (2, 0)] {
                let v = (px(x0, y0, c) * (1.0 - fx) + px(x1, y0, c) * fx) * (1.0 - fy)
                    + (px(x0, y1, c) * (1.0 - fx) + px(x1, y1, c) * fx) * fy;
                chw[ch * plane + oy * IN + ox] = v;
            }
        }
    }
    (chw, scale, off_x, off_y)
}

fn iou(a: &Face, b: &Face) -> f32 {
    let x1 = a.x.max(b.x);
    let y1 = a.y.max(b.y);
    let x2 = (a.x + a.w).min(b.x + b.w);
    let y2 = (a.y + a.h).min(b.y + b.h);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let union = a.w * a.h + b.w * b.h - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

fn nms(mut dets: Vec<Face>) -> Vec<Face> {
    dets.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Face> = Vec::new();
    for d in dets {
        if keep.iter().all(|k| iou(k, &d) < NMS_IOU) {
            keep.push(d);
        }
    }
    keep
}

fn decode(
    cls: [&[f32]; 3],
    obj: [&[f32]; 3],
    bbox: [&[f32]; 3],
    scale: f32,
    off_x: f32,
    off_y: f32,
) -> Vec<Face> {
    let strides = [8usize, 16, 32];
    let mut dets = Vec::new();
    for (gi, s) in strides.iter().enumerate() {
        let gh = IN / s;
        let gw = IN / s;
        for row in 0..gh {
            for col in 0..gw {
                let idx = row * gw + col;
                let score = (cls[gi][idx] * obj[gi][idx]).max(0.0).sqrt();
                if score <= CONF_THRESHOLD {
                    continue;
                }
                let b = &bbox[gi][idx * 4..idx * 4 + 4];
                let cx = (col as f32 + b[0]) * *s as f32;
                let cy = (row as f32 + b[1]) * *s as f32;
                let w = b[2].exp() * *s as f32;
                let h = b[3].exp() * *s as f32;
                let x = (cx - w / 2.0 - off_x) / scale;
                let y = (cy - h / 2.0 - off_y) / scale;
                dets.push(Face {
                    x,
                    y,
                    w: w / scale,
                    h: h / scale,
                    score,
                });
            }
        }
    }
    dets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dominant_face_picks_largest_never_averages() {
        let left = Face {
            x: 200.0,
            y: 200.0,
            w: 120.0,
            h: 120.0,
            score: 0.9,
        };
        let right = Face {
            x: 1400.0,
            y: 200.0,
            w: 180.0,
            h: 180.0,
            score: 0.9,
        };
        let chosen = dominant_face_x(&[left, right], None, 1920).unwrap();
        assert!((chosen - right.center_x()).abs() < 1e-3);
    }

    #[test]
    fn dominant_face_prefers_stable_speaker_on_close_tie() {
        let left = Face {
            x: 300.0,
            y: 200.0,
            w: 150.0,
            h: 150.0,
            score: 0.9,
        };
        let right = Face {
            x: 1400.0,
            y: 200.0,
            w: 155.0,
            h: 155.0,
            score: 0.9,
        };
        // Con prev_x cerca de la cara izquierda, el bonus de estabilidad evita
        // saltar a la derecha por una diferencia chica de tamaño.
        let chosen = dominant_face_x(&[left, right], Some(left.center_x()), 1920).unwrap();
        assert!((chosen - left.center_x()).abs() < 1e-3);
    }

    #[test]
    fn smooth_track_falls_back_to_center_when_no_faces() {
        let track = smooth_track(&[None, None, None], 1920, 1080, 3.0);
        assert_eq!(track, CropTrack::centered(1920, 1080));
        assert_eq!(track.filter(), "crop=606:1080:656:0");
    }

    #[test]
    fn smooth_track_rejects_single_frame_outlier_and_tracks_speaker() {
        // Hablante a la izquierda (x=450) con un frame basura a la derecha (x=1600).
        let samples = vec![
            Some(450.0),
            Some(450.0),
            Some(1600.0), // outlier de 1 frame: el filtro mediano lo borra
            Some(450.0),
            Some(450.0),
        ];
        let track = smooth_track(&samples, 1920, 1080, 3.0);
        let expected = render::crop_around_x(1920, 1080, 450.0).x;
        assert_eq!(track.keyframes.len(), 1);
        assert_eq!(track.keyframes[0].x, expected);
    }

    #[test]
    fn smooth_track_snaps_on_speaker_cut_and_emits_if_expression() {
        // Dos hablantes: 1 s a la izquierda (x=400), luego corte a la derecha (x=1500).
        let samples = vec![
            Some(400.0),
            Some(400.0),
            Some(400.0),
            Some(1500.0),
            Some(1500.0),
            Some(1500.0),
        ];
        let track = smooth_track(&samples, 1920, 1080, 3.0);
        assert_eq!(track.keyframes.len(), 2);
        assert!(track.keyframes[1].cut);
        let filter = track.filter();
        assert!(
            filter.starts_with("crop=606:1080:x='if(lt(t\\,1.00)\\,96\\,1196)':y=0"),
            "filtro inesperado: {filter}"
        );
    }

    #[test]
    fn smooth_track_interpolates_linearly_during_continuous_pan() {
        // Un solo hablante se desplaza suavemente de x=700 a x=1100 (dentro del
        // umbral de paneo, sin corte de plano).
        let samples = vec![
            Some(700.0),
            Some(800.0),
            Some(900.0),
            Some(1000.0),
            Some(1100.0),
            Some(1100.0),
        ];
        let track = smooth_track(&samples, 1920, 1080, 5.0);
        assert!(track.keyframes.len() >= 2);
        assert!(track.keyframes.iter().all(|k| !k.cut));
        let filter = track.filter();
        assert!(
            filter.contains("*(t-"),
            "el paneo debe interpolar linealmente en función de t: {filter}"
        );
    }

    #[test]
    fn embedded_yunet_runs_on_blank_frame() {
        // Verifica que el modelo ONNX embebido carga y corre en Rust puro.
        let blank = vec![0u8; 320 * 240 * 3];
        let faces = detect_faces(&blank, 320, 240).expect("inferencia YuNet");
        assert!(faces.is_empty());
    }
}
