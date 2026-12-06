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

use freereels::ffmpeg::VideoInfo;
use freereels::model::{Segment, Word};
use freereels::pipeline::{Pipeline, Progress, RunMetadata};
use freereels::render::{
    OUT_H, OUT_W, RenderRequest, build_filter_chain, centered_crop, render_clip, scale_then_crop,
};
use freereels::subtitle::{CaptionStyle, build_ass, build_cues};
use freereels::transcribe::Fixture;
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

/// Video sintético horizontal con la resolución pedida.
fn make_source(ffmpeg: &Path, dir: &Path, w: u32, h: u32) -> PathBuf {
    make_source_with(ffmpeg, dir, w, h, 2.0, true)
}

/// Video sintético con duración y audio configurables. `audio = false` prueba
/// el caso que rompe renders: un video mudo.
fn make_source_with(ffmpeg: &Path, dir: &Path, w: u32, h: u32, secs: f64, audio: bool) -> PathBuf {
    let file = dir.join(format!(
        "src-{w}x{h}-{secs}s-{}.mp4",
        if audio { "audio" } else { "mudo" }
    ));
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("testsrc=size={w}x{h}:rate=10:duration={secs}"),
    ];
    if audio {
        args.extend([
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            format!("sine=frequency=440:duration={secs}"),
        ]);
    }
    args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
    ]);
    if audio {
        args.extend(["-c:a".into(), "aac".into(), "-shortest".into()]);
    }
    args.push(file.to_str().unwrap().into());
    run_ffmpeg(ffmpeg, &args);
    file
}

/// Metadata real del archivo (dimensiones, duración, audio) parseada por la
/// **misma** función que usa la app.
fn probe_media(ffmpeg: &Path, file: &Path) -> VideoInfo {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(file)
        .output()
        .expect("ffmpeg -i");
    let log = String::from_utf8_lossy(&out.stderr);
    freereels::ffmpeg::parse_video_info(&log)
        .unwrap_or_else(|| panic!("no se pudo parsear la metadata de {file:?}:\n{log}"))
}

/// Cuenta píxeles claros en `(mitad_superior, mitad_inferior)` de un frame
/// `1080×1920`. Sobre una fuente negra permite verificar por separado el título
/// superior (`Hook`) y los subtítulos inferiores (`Default`).
fn bright_pixels_by_half(ffmpeg: &Path, file: &Path, at: &str) -> (usize, usize) {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-ss", at, "-i"])
        .arg(file)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .expect("extraer frame");
    assert!(out.status.success(), "no se pudo extraer el frame");
    let total_pixels = out.stdout.len() / 3;
    let mid_pixel = total_pixels / 2;
    let mut top = 0usize;
    let mut bottom = 0usize;
    for (idx, pixel) in out.stdout.chunks_exact(3).enumerate() {
        if pixel[0] > 40 || pixel[1] > 40 || pixel[2] > 40 {
            if idx < mid_pixel {
                top += 1;
            } else {
                bottom += 1;
            }
        }
    }
    (top, bottom)
}

/// Cuenta píxeles claros en un frame. Sobre una fuente negra, eso es
/// exactamente "hay subtítulos dibujados".
fn bright_pixels(ffmpeg: &Path, file: &Path, at: &str) -> usize {
    let (top, bottom) = bright_pixels_by_half(ffmpeg, file, at);
    top + bottom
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

/// `render_clip` completo: geometría 1080×1920, audio presente y un segmento
/// que excede la duración del video recortado en vez de fallar (T4 + T5).
#[test]
fn render_clip_produces_1080x1920_with_audio_and_clamps_the_segment() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    if !have_ass(&ffmpeg) {
        eprintln!("SKIP: el ffmpeg no trae libass (filtro `ass`)");
        return;
    }
    let dir = workdir("render-clip");
    let src = make_source(&ffmpeg, &dir, 1280, 720);
    let words = vec![
        Word {
            text: "hola".into(),
            start_ms: 100,
            end_ms: 900,
        },
        Word {
            text: "mundo".into(),
            start_ms: 900,
            end_ms: 1_800,
        },
    ];
    // Pedimos 10 s de un video de 2 s: tiene que recortar, no fallar.
    let segment = Segment {
        start_ms: 0,
        end_ms: 10_000,
        title: "Prueba".into(),
        reason: "test".into(),
    };
    let out = dir.join("clips").join("01-prueba.mp4");
    let style = CaptionStyle::default();

    let receipt = render_clip(
        &ffmpeg,
        &RenderRequest {
            source: &src,
            segment: &segment,
            words: &words,
            out: &out,
            style: &style,
        },
    )
    .expect("el render debe funcionar");

    assert_eq!((receipt.width, receipt.height), (OUT_W, OUT_H));
    assert_eq!(receipt.start_ms, 0);
    assert_eq!(
        receipt.end_ms, 2_000,
        "el segmento debe recortarse al video"
    );
    assert!(receipt.had_audio);
    assert!(
        (receipt.duration_secs - 2.0).abs() < 0.3,
        "duración del recibo: {}",
        receipt.duration_secs
    );

    // Y lo que realmente quedó en disco, medido aparte del recibo.
    let info = probe_media(&ffmpeg, &out);
    assert_eq!((info.width, info.height), (OUT_W, OUT_H));
    assert!(info.has_audio, "el clip debe conservar el audio");
    assert!(
        (info.duration_secs - 2.0).abs() < 0.3,
        "duración del archivo: {}",
        info.duration_secs
    );
    assert!(std::fs::metadata(&out).unwrap().len() > 0);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Un video sin audio es un caso válido, no un error: `-map 0:a?` debe hacer
/// su trabajo.
#[test]
fn render_clip_works_on_a_silent_video() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    if !have_ass(&ffmpeg) {
        eprintln!("SKIP: el ffmpeg no trae libass (filtro `ass`)");
        return;
    }
    let dir = workdir("render-mudo");
    let src = make_source_with(&ffmpeg, &dir, 320, 240, 1.5, false);
    let words: Vec<Word> = Vec::new();
    let segment = Segment {
        start_ms: 0,
        end_ms: 1_500,
        title: "Mudo".into(),
        reason: "test".into(),
    };
    let out = dir.join("mudo.mp4");

    let receipt = render_clip(
        &ffmpeg,
        &RenderRequest {
            source: &src,
            segment: &segment,
            words: &words,
            out: &out,
            style: &CaptionStyle::default(),
        },
    )
    .expect("un video mudo no debe romper el render");

    assert_eq!((receipt.width, receipt.height), (OUT_W, OUT_H));
    assert!(!receipt.had_audio, "el clip debe seguir sin audio");
    assert!(!probe_media(&ffmpeg, &out).has_audio);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn ass_filter_survives_colons_and_spaces_in_the_path() {
    // El filtro `ass=` pasa por el parser del filtergraph: un `:` o un `,` en
    // la ruta del `.ass` lo rompe si no se escapa. En Unix esos caracteres son
    // legales en un nombre de archivo, así que se puede probar de verdad.
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    if !have_ass(&ffmpeg) {
        eprintln!("SKIP: el ffmpeg no trae libass (filtro `ass`)");
        return;
    }
    let dir = workdir("escaped-ass");
    let src = make_source(&ffmpeg, &dir, 320, 240);

    let tricky = dir.join("mi carpeta: rara, [1]; q='x'");
    std::fs::create_dir_all(&tricky).expect("crear carpeta rara");
    let ass_file = tricky.join("subs.ass");
    let cues = build_cues(
        &[Word {
            text: "hola".into(),
            start_ms: 0,
            end_ms: 1_000,
        }],
        0,
        2_000,
    );
    std::fs::write(
        &ass_file,
        build_ass(&cues, &CaptionStyle::default(), OUT_W, OUT_H),
    )
    .expect("escribir ass");

    let crop = centered_crop(320, 240);
    let (_, scaled) = scale_then_crop(crop);
    let filter = build_filter_chain(crop, scaled, Some(&ass_file));
    let out = dir.join("out.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-y".into(),
            "-i".into(),
            src.to_str().unwrap().into(),
            "-vf".into(),
            filter.clone(),
            "-frames:v".into(),
            "5".into(),
            "-c:v".into(),
            "libx264".into(),
            out.to_str().unwrap().into(),
        ],
    );
    assert!(out.is_file(), "filtro que falló: {filter}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Antes de subir a AssemblyAI se extrae solo el audio: un video de 2 h pesa
/// mucho más que el límite de 2.2 GB de `/v2/upload`, el audio no.
#[test]
fn audio_extraction_produces_a_small_audio_only_file() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    let dir = workdir("audio");
    let src = make_source_with(&ffmpeg, &dir, 640, 480, 5.0, true);
    let audio = dir.join("narracion.m4a");

    freereels::ffmpeg::extract_audio(&ffmpeg, &src, &audio).expect("extraer audio");

    assert!(audio.is_file());
    let out = Command::new(&ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(&audio)
        .output()
        .expect("ffmpeg -i");
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("Audio:"), "el m4a debe tener audio:\n{log}");
    assert!(
        !log.contains("Video:"),
        "el m4a no debe tener video:\n{log}"
    );
    assert!(std::fs::metadata(&audio).unwrap().len() < 3_000_000);

    // `extract_audio_for_upload`: copia AAC directo a `.m4a`, cae a AAC si la
    // fuente trae PCM crudo (`mov`), y rechaza un video mudo.
    let copy_dir = dir.join("upload-copy");
    let copied =
        freereels::ffmpeg::extract_audio_for_upload(&ffmpeg, &src, &copy_dir).expect("copy m4a");
    assert_eq!(copied.extension().and_then(|e| e.to_str()), Some("m4a"));
    assert!(copied.is_file());

    let pcm_mov = dir.join("pcm.mov");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "color=c=black:s=160x120:d=1".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=f=440:d=1".into(),
            "-c:v".into(),
            "libx264".into(),
            "-c:a".into(),
            "pcm_s16le".into(),
            pcm_mov.to_str().unwrap().into(),
        ],
    );
    let fallback_dir = dir.join("upload-fallback");
    let transcoded = freereels::ffmpeg::extract_audio_for_upload(&ffmpeg, &pcm_mov, &fallback_dir)
        .expect("fallback PCM -> m4a");
    assert_eq!(transcoded.extension().and_then(|e| e.to_str()), Some("m4a"));
    assert!(transcoded.is_file());

    let silent = make_source_with(&ffmpeg, &dir, 160, 120, 1.0, false);
    assert!(
        freereels::ffmpeg::extract_audio_for_upload(&ffmpeg, &silent, &dir.join("mudo")).is_err()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// El pipeline completo con un transcriptor de fixture: sin red y sin gastar
/// una transcripción, pero con ffmpeg real (T6 + T7).
#[tokio::test]
async fn pipeline_runs_end_to_end_with_a_fixture_transcriber() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    if !have_ass(&ffmpeg) {
        eprintln!("SKIP: el ffmpeg no trae libass (filtro `ass`)");
        return;
    }
    let dir = workdir("pipeline");
    let src = make_source_with(&ffmpeg, &dir, 320, 240, 20.0, true);

    // Una sola frase de 18 s: la heurística exige ≥15 s, y así el test no
    // depende de cómo agrupa párrafos.
    let words = vec![Word {
        text: "Una frase de prueba que ocupa casi todo el video.".into(),
        start_ms: 0,
        end_ms: 18_000,
    }];
    let mut pipeline = Pipeline::new(Box::new(Fixture::new(words.clone())), &ffmpeg);
    pipeline.max_candidates = 1;
    pipeline.reel_duration = freereels::config::ReelDuration::Short;

    let out_dir = dir.join("clips");
    let mut progress: Vec<Progress> = Vec::new();

    // Fase 1: solo analizar. No debe renderizar nada.
    let prepared = pipeline
        .prepare(&src, |step| progress.push(step))
        .await
        .expect("la preparación debe terminar");
    assert_eq!(prepared.candidates.len(), 1);
    assert!(out_dir.read_dir().is_err(), "prepare no escribe clips");

    // Fase 2: renderizar lo elegido (todo, en este caso).
    let chosen = prepared.candidates.clone();
    let metadata = pipeline
        .render(&src, &out_dir, &prepared, &chosen, |step| {
            progress.push(step)
        })
        .await
        .expect("el render debe terminar");

    assert_eq!(
        progress,
        vec![
            Progress::Transcribing,
            Progress::Selecting,
            Progress::Rendering { done: 1, total: 1 },
            Progress::Finished { clips: 1 },
        ]
    );

    assert_eq!(metadata.clips.len(), 1);
    assert_eq!(metadata.candidates, prepared.candidates);
    assert_eq!(metadata.transcript, words);
    assert_eq!(metadata.selector, "heuristic");
    assert!((metadata.source_duration_secs - 20.0).abs() < 0.5);

    let clip = &metadata.clips[0];
    let clip_path = PathBuf::from(&clip.path);
    assert!(clip_path.is_file(), "no existe {}", clip.path);
    assert_eq!((clip.start_ms, clip.end_ms), (0, 18_000));
    assert!((clip.duration_secs - 18.0).abs() < 0.5);

    let info = probe_media(&ffmpeg, &clip_path);
    assert_eq!((info.width, info.height), (OUT_W, OUT_H));
    assert!(info.has_audio);

    // T7: el JSON en disco se parsea de vuelta a la misma struct.
    let json = std::fs::read_to_string(RunMetadata::job_path(&out_dir)).expect("leer job.json");
    let from_disk = RunMetadata::from_json(&json).expect("job.json debe parsear");
    assert_eq!(from_disk, metadata);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Un clip puede "renderizar bien" (exit 0, 1080×1920) y no mostrar nada: si
/// libass no encuentra fuente o el `MarginV` queda fuera de cuadro, ffmpeg no
/// falla. Este test mira **píxeles**: sobre una fuente negra, el texto es la
/// única fuente de píxeles claros.
#[test]
fn subtitles_are_actually_visible_in_the_output() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    if !have_ass(&ffmpeg) {
        eprintln!("SKIP: el ffmpeg no trae libass (filtro `ass`)");
        return;
    }
    let dir = workdir("visible");
    let src = dir.join("negro.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "color=c=black:size=320x240:rate=10:duration=2".into(),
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
            src.to_str().unwrap().into(),
        ],
    );

    let segment = Segment {
        start_ms: 0,
        end_ms: 2_000,
        title: "Titulo arriba del reel".into(),
        reason: "test".into(),
    };
    let words = vec![Word {
        text: "UNO DOS TRES".into(),
        start_ms: 0,
        end_ms: 1_800,
    }];
    let style = CaptionStyle::default();

    let with_subs = dir.join("con-subs.mp4");
    render_clip(
        &ffmpeg,
        &RenderRequest {
            source: &src,
            segment: &segment,
            words: &words,
            out: &with_subs,
            style: &style,
        },
    )
    .expect("render con subtítulos y título");
    let (top_pixels, bottom_pixels) = bright_pixels_by_half(&ffmpeg, &with_subs, "0.5");

    // Control: sin título ni palabras, el cuadro debe seguir negro.
    let empty_segment = Segment {
        title: String::new(),
        ..segment
    };
    let without_subs = dir.join("sin-subs.mp4");
    render_clip(
        &ffmpeg,
        &RenderRequest {
            source: &src,
            segment: &empty_segment,
            words: &[],
            out: &without_subs,
            style: &style,
        },
    )
    .expect("render sin subtítulos ni título");
    let control = bright_pixels(&ffmpeg, &without_subs, "0.5");

    assert!(
        top_pixels > 200,
        "el título superior no se ve en la mitad alta: {top_pixels} píxeles claros"
    );
    assert!(
        bottom_pixels > 200,
        "los subtítulos no se ven en la mitad baja: {bottom_pixels} píxeles claros (control: {control})"
    );
    assert!(
        control < 20,
        "el control no debería tener texto: {control} píxeles claros"
    );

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

#[test]
fn tracked_crop_expression_is_accepted_by_ffmpeg() {
    let Some(ffmpeg) = have_ffmpeg() else {
        eprintln!("SKIP: ffmpeg no disponible");
        return;
    };
    let dir = workdir("tracked-crop");
    let src = make_source(&ffmpeg, &dir, 1280, 720);

    // Dos hablantes simulados: primero izquierda (x=250), luego derecha (x=1000).
    let samples = [
        Some(250.0),
        Some(250.0),
        Some(250.0),
        Some(1000.0),
        Some(1000.0),
        Some(1000.0),
    ];
    let track = freereels::face::smooth_track(&samples, 1280, 720, 3.0);
    assert!(track.filter().contains("if(lt(t\\,"));

    let (_, scaled) = scale_then_crop(track.base);
    let filter = freereels::render::build_tracked_filter_chain(&track.filter(), scaled, None);
    let out = dir.join("tracked.mp4");
    run_ffmpeg(
        &ffmpeg,
        &[
            "-y".into(),
            "-i".into(),
            src.to_str().unwrap().into(),
            "-vf".into(),
            filter.clone(),
            "-c:v".into(),
            "libx264".into(),
            out.to_str().unwrap().into(),
        ],
    );
    assert_eq!(probe_dimensions(&ffmpeg, &out), (OUT_W, OUT_H));
    let _ = std::fs::remove_dir_all(&dir);
}
