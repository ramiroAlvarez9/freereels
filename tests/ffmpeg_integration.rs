//! Tests de integración que ejecutan **ffmpeg de verdad**.
//!
//! Prueban lo que los unit tests no pueden: que los filtros que generamos
//! (crop 9:16 + subtítulos ASS) produzcan un archivo válido con la geometría
//! esperada. Un unit test puede verificar `crop=606:1080:656:0`, pero no que
//! ffmpeg lo acepte sin quejarse.
//!
//! Si ffmpeg no está disponible, los tests se saltan con un mensaje en vez de
//! fallar: no queremos que la suite roja en una máquina sin ffmpeg diga
//! "el código está roto" cuando lo que falta es una herramienta.

use freereels::render::{OUT_H, OUT_W, centered_crop, scale_then_crop};
use freereels::subtitle::{CaptionStyle, build_ass, build_cues};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Genera el ffmpeg de test con `lavfi` (sin archivos externos).
fn have_ffmpeg() -> Option<PathBuf> {
    let candidates = [
        std::env::var_os("FREEREELS_FFMPEG").map(PathBuf::from),
        Some(PathBuf::from("ffmpeg")),
    ];
    for candidate in candidates.into_iter().flatten() {
        let ok = Command::new(&candidate)
            .arg("-hide_banner")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return Some(candidate);
        }
    }
    None
}

/// ffmpeg que trae libass, o `None` (los tests de subtítulos se saltan).
fn have_ass(ffmpeg: &Path) -> bool {
    let Ok(out) = Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .output()
    else {
        return false;
    };
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .any(|t| t == "ass")
}

fn workdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("freereels-it-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("crear workdir");
    dir
}

/// Corre ffmpeg y devuelve stderr; paniquea con el log si falla.
fn run_ffmpeg(ffmpeg: &Path, args: &[String]) -> String {
    let out = Command::new(ffmpeg)
        .args(args)
        .output()
        .expect("ejecutar ffmpeg");
    let log = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "ffmpeg falló ({}):\n{log}\n\nargs: {args:?}",
        out.status
    );
    log
}

/// (ancho, alto) del primer stream de video.
fn probe_dimensions(ffmpeg: &Path, file: &Path) -> (u32, u32) {
    let out = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-i",
            file.to_str().unwrap(),
            "-f",
            "null",
            "-",
        ])
        .output()
        .expect("ffprobe via ffmpeg");
    let log = String::from_utf8_lossy(&out.stderr);
    // ffmpeg imprime "Video: ..., 1920x1080, ..."

    log.split_whitespace()
        .find_map(|tok| {
            let tok = tok.trim_end_matches(',');
            let (w, h) = tok.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .expect("dimensiones en la salida de ffmpeg")
}

/// Video sintético horizontal 320x240 con la resolución pedida.
fn make_source(ffmpeg: &Path, dir: &Path, w: u32, h: u32) -> PathBuf {
    let file = dir.join(format!("src-{w}x{h}.mp4"));
    run_ffmpeg(
        ffmpeg,
        &[
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            format!("testsrc=size={w}x{h}:rate=10:duration=2"),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:duration=2".into(),
            "-c:v".into(),
            "libx264".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-c:a".into(),
            "aac".into(),
            "-shortest".into(),
            file.to_str().unwrap().into(),
        ],
    );
    file
}

#[test]
fn crop_and_scale_produce_exact_1080x1920() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    let dir = workdir("crop");
    let src = make_source(&ffmpeg, &dir, 1920, 1080);

    let (_, src_dims) = (0, probe_dimensions(&ffmpeg, &src));
    assert_eq!(src_dims, (1920, 1080));

    let crop = centered_crop(1920, 1080);
    let (scale, out_crop) = scale_then_crop(crop);
    let out = dir.join("out.mp4");

    // La cadena exacta que va a usar el render: crop 9:16 + scale forzado.
    let filter = format!(
        "{},scale={OUT_W}:{OUT_H}:force_original_aspect_ratio=increase,crop={}:{}:{}:{}",
        crop.filter(),
        out_crop.w,
        out_crop.h,
        out_crop.x,
        out_crop.y
    );
    run_ffmpeg(
        &ffmpeg,
        &[
            "-y".into(),
            "-i".into(),
            src.to_str().unwrap().into(),
            "-vf".into(),
            filter.clone(),
            "-frames:v".into(),
            "3".into(),
            "-c:v".into(),
            "libx264".into(),
            out.to_str().unwrap().into(),
        ],
    );

    assert_eq!(
        probe_dimensions(&ffmpeg, &out),
        (OUT_W, OUT_H),
        "filtro: {filter}"
    );
    assert!(scale > 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ass_subtitles_are_burned_into_the_clip() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    if !have_ass(&ffmpeg) {
        eprintln!("SKIP: el ffmpeg no trae libass (filtro `ass`)");
        return;
    }
    let dir = workdir("ass");
    let src = make_source(&ffmpeg, &dir, 1280, 720);

    // Palabras ficticias: el clip dura 2 s, escribimos texto desde el inicio.
    let words = freereels::model::Word {
        text: "hola mundo".into(),
        start_ms: 100,
        end_ms: 900,
    };
    let cues = build_cues(std::slice::from_ref(&words), 0, 2_000);
    assert!(!cues.is_empty());
    let style = CaptionStyle {
        font: None,
        font_size: 72,
        ..CaptionStyle::default()
    };
    let ass_text = build_ass(&cues, &style, OUT_W, OUT_H);
    let ass_file = dir.join("subs.ass");
    std::fs::write(&ass_file, &ass_text).expect("escribir ass");

    // ffmpeg necesita que la ruta del filtro no tenga caracteres especiales de
    // filtro: en Unix se escapan los `:` y `\`.
    let ass_path = ass_file.to_string_lossy().replace('\\', "/");
    let escaped = ass_path.replace(':', "\\:");

    let out = dir.join("out.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-y".into(),
            "-i".into(),
            src.to_str().unwrap().into(),
            "-vf".into(),
            format!("scale={OUT_W}:{OUT_H},ass={escaped}"),
            "-frames:v".into(),
            "10".into(),
            "-c:v".into(),
            "libx264".into(),
            out.to_str().unwrap().into(),
        ],
    );
    assert!(out.is_file());
    assert!(std::fs::metadata(&out).unwrap().len() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_filter_produces_a_clear_failure() {
    // Guard: si ffmpeg acepta basura, el test de arriba no prueba nada.
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    let dir = workdir("bad");
    let src = make_source(&ffmpeg, &dir, 320, 240);
    let out = dir.join("out.mp4");
    let result = Command::new(&ffmpeg)
        .args([
            "-y",
            "-i",
            src.to_str().unwrap(),
            "-vf",
            "crop=999999:1:0:0",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("ffmpeg");
    assert!(
        !result.status.success(),
        "un filtro inválido debería fallar, no producir un archivo"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
