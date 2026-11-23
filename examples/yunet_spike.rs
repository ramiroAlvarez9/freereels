//! Spike (temporal): ¿corre YuNet en Rust puro con tract, y a qué costo?
//!
//! Uso: cargo run --release --example yunet_spike -- <raw_rgb24> <src_w> <src_h>
//!
//! Lee un frame RGB24 crudo (el mismo formato que escupe `ffmpeg -f rawvideo`),
//! lo letterboxea a 640x640, corre YuNet y decodifica cajas + score.
//! No forma parte de la app: sirve para decidir runtime y medir tiempos.
//!
//! Layout del modelo `face_detection_yunet_2023mar.onnx` (12 salidas):
//!   0..3  = cls  @ stride 8, 16, 32   (80x80, 40x40, 20x20)
//!   3..6  = obj  @ stride 8, 16, 32
//!   6..9  = bbox @ stride 8, 16, 32   (dx, dy, dw, dh)
//!   9..12 = kps  @ stride 8, 16, 32   (5 puntos x 2)
//! score = sqrt(cls * obj).
//! cx = (col + dx) * stride; cy = (row + dy) * stride; w = exp(dw) * stride.

use std::time::Instant;
use tract_onnx::prelude::*;

const MODEL: &str = "assets/models/face_detection_yunet_2023mar.onnx";
const IN: usize = 640;
const CONF_THRESHOLD: f32 = 0.6;
const NMS_IOU: f32 = 0.3;

#[derive(Debug, Clone, Copy)]
struct Det {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    score: f32,
}

/// RGB24 → CHW BGR f32, con letterbox a INxIN. Devuelve (plano, escala, off_x, off_y).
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

fn iou(a: &Det, b: &Det) -> f32 {
    let x1 = a.x.max(b.x);
    let y1 = a.y.max(b.y);
    let x2 = (a.x + a.w).min(b.x + b.w);
    let y2 = (a.y + a.h).min(b.y + b.h);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let union = a.w * a.h + b.w * b.h - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

fn nms(mut dets: Vec<Det>) -> Vec<Det> {
    dets.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Det> = Vec::new();
    for d in dets {
        if keep.iter().all(|k| iou(k, &d) < NMS_IOU) {
            keep.push(d);
        }
    }
    keep
}

struct Tensors<'a> {
    cls: Vec<&'a [f32]>,
    obj: Vec<&'a [f32]>,
    bbox: Vec<&'a [f32]>,
}

fn decode(t: &Tensors, scale: f32, off_x: f32, off_y: f32) -> Vec<Det> {
    let strides = [8usize, 16, 32];
    let mut dets = Vec::new();
    for (gi, s) in strides.iter().enumerate() {
        let gh = IN / s;
        let gw = IN / s;
        let n = gh * gw;
        assert_eq!(t.bbox[gi].len(), n * 4);
        for row in 0..gh {
            for col in 0..gw {
                let idx = row * gw + col;
                let cls = t.cls[gi][idx];
                let obj = t.obj[gi][idx];
                let score = (cls * obj).max(0.0).sqrt();
                if score <= CONF_THRESHOLD {
                    continue;
                }
                let b = &t.bbox[gi][idx * 4..idx * 4 + 4];
                let cx = (col as f32 + b[0]) * *s as f32;
                let cy = (row as f32 + b[1]) * *s as f32;
                let w = b[2].exp() * *s as f32;
                let h = b[3].exp() * *s as f32;
                // Letterbox → píxeles del fuente.
                let x = (cx - w / 2.0 - off_x) / scale;
                let y = (cy - h / 2.0 - off_y) / scale;
                dets.push(Det {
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

fn main() -> TractResult<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("uso: {} <raw_rgb24> <src_w> <src_h>", args[0]);
        std::process::exit(2);
    }
    let (sw, sh): (usize, usize) = (args[2].parse()?, args[3].parse()?);
    let bytes = std::fs::read(&args[1])?;
    assert_eq!(bytes.len(), sw * sh * 3, "tamaño de raw inesperado");

    let t0 = Instant::now();
    let model = tract_onnx::onnx()
        .model_for_path(MODEL)?
        .with_input_fact(0, f32::fact([1, 3, IN, IN]).into())?
        .into_optimized()?
        .into_runnable()?;
    println!("modelo cargado en {:?}", t0.elapsed());

    let (chw, scale, off_x, off_y) = letterbox_bgr_chw(&bytes, sw, sh);
    let input = tract_ndarray::Array4::from_shape_vec((1, 3, IN, IN), chw).expect("shape");

    let t1 = Instant::now();
    let mut outs = None;
    for _ in 0..10 {
        outs = Some(model.run(tvec!(input.clone().into_tensor().into()))?);
    }
    println!("inferencia: {:?} por frame", t1.elapsed() / 10);

    let outs = outs.unwrap();
    let views: Vec<_> = outs
        .iter()
        .map(|o| {
            o.to_plain_array_view::<f32>()
                .map(|v| v.iter().copied().collect::<Vec<f32>>())
        })
        .collect::<Result<Vec<_>, _>>()?;

    let t = Tensors {
        cls: vec![&views[0], &views[1], &views[2]],
        obj: vec![&views[3], &views[4], &views[5]],
        bbox: vec![&views[6], &views[7], &views[8]],
    };

    let raw = decode(&t, scale, off_x, off_y);
    let kept = nms(raw.clone());
    println!(
        "\n{} caras sobre el umbral, {} tras NMS (fuente {}x{}, letterbox escala {scale:.3})",
        raw.len(),
        kept.len(),
        sw,
        sh
    );
    for d in kept.iter().take(8) {
        println!(
            "  centro=({:6.0},{:5.0})  tamaño={:5.0}x{:4.0}  score={:.3}",
            d.x + d.w / 2.0,
            d.y + d.h / 2.0,
            d.w,
            d.h,
            d.score
        );
    }
    Ok(())
}
