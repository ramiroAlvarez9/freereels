//! Segment selection: LLM (OpenAI/Anthropic/Google/Ollama) or heuristic fallback.

use crate::config::{LlmProvider, ReelDuration};
use crate::model::{Segment, Word};
use anyhow::Context;

const OPENAI_MODEL: &str = "gpt-4o-mini";
const ANTHROPIC_MODEL: &str = "claude-3-5-haiku-latest";
const GOOGLE_MODEL: &str = "gemini-1.5-flash";
const OLLAMA_MODEL: &str = "llama3.1";

/// Límites de la **heurística** (fallback sin LLM). No son reglas del
/// producto: cuando elige el LLM, su duración manda y no se recorta a este
/// rango. El render tarda lo que dure lo elegido.
const HEURISTIC_MIN_MS: u64 = 15_000;
const HEURISTIC_MAX_MS: u64 = 45_000;
/// Tope de clips por video. Es un límite de cantidad, no de duración.
pub const DEFAULT_MAX_CLIPS: usize = 5;

/// Cuántos candidatos se le ofrecen al usuario. Para un video de 2 h son ~20
/// clips repartidos en toda la duración; el usuario elige cuáles renderizar.
pub const DEFAULT_MAX_CANDIDATES: usize = 20;

/// Piso de cordura: un segmento de menos de esto es un error de parseo, no una
/// decisión editorial. No es un mínimo de producto.
pub const MIN_SANE_SEGMENT_MS: u64 = 1_000;

/// Aire antes de la primera palabra (acotado a la mitad del silencio con la
/// palabra anterior) para no morder la primera consonante ni encimar el
/// fade-in de 40 ms sobre la voz.
pub const PRE_ROLL_MS: u64 = 120;

/// Aire después de la última palabra (acotado a la mitad del silencio con la
/// palabra siguiente) para que el fade-out de 40 ms no corte la última sílaba.
pub const POST_ROLL_MS: u64 = 180;

/// Pausa de silencio que actúa como frontera fuerte de oración aunque el ASR
/// no haya insertado un punto.
const SENTENCE_PAUSE_MS: u64 = 500;

/// Pausa breve (respiración) donde es limpio cortar una cláusula.
const CLAUSE_PAUSE_MS: u64 = 180;

/// Duración mínima acumulada antes de partir una frase en una coma/punto y coma
/// para darle al LLM timestamps de cláusula sin atomizar enumeraciones cortas.
const CLAUSE_SPLIT_MIN_MS: u64 = 3_000;

fn system_prompt(duration: ReelDuration) -> String {
    let range = duration.prompt_range();
    format!(
        "You are a short-form video editor. Given a transcript with millisecond timestamps, \
choose the 2-5 most engaging, self-contained segments ({range}, respecting sentence boundaries) \
that would make viral vertical clips. Always start at the exact start_ms of a complete \
sentence/line and end at the exact end_ms of a complete sentence/line; never interpolate \
timestamps mid-line or start mid-thought. Return ONLY a JSON array of objects, no prose, no \
markdown: [{{\"start_ms\": number, \"end_ms\": number, \"title\": \"3-9 word punchy on-screen \
hook headline in the transcript's language (grounded in the segment, reframe rather than \
repeating opening words verbatim; plain text, no quotes, hashtags, or emojis)\", \
\"reason\": \"one short sentence\"}}]. Times must be within the transcript bounds and non-overlapping."
    )
}

/// A phrase (usually a sentence) with its time span.
#[derive(Debug, Clone)]
struct Phrase {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

fn trim_closing_delimiters(text: &str) -> &str {
    text.trim()
        .trim_end_matches(['"', '\'', '”', '’', ')', ']', '»'])
}

fn is_sentence_end(text: &str) -> bool {
    matches!(
        trim_closing_delimiters(text).chars().last(),
        Some('.' | '!' | '?' | '…')
    )
}

fn is_clause_end(text: &str) -> bool {
    is_sentence_end(text)
        || matches!(
            trim_closing_delimiters(text).chars().last(),
            Some(',' | ';' | ':' | '—' | '–')
        )
}

/// Group words into phrases ending at sentence punctuation, long pauses, or
/// multi-second clauses so the LLM sees real timestamps at every natural cut.
fn group_phrases(words: &[Word]) -> Vec<Phrase> {
    let mut phrases = Vec::new();
    let mut cur: Option<Phrase> = None;

    for w in words {
        let text = w.text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some(p) = &cur
            && w.start_ms.saturating_sub(p.end_ms) >= SENTENCE_PAUSE_MS
            && let Some(finished) = cur.take()
        {
            phrases.push(finished);
        }
        match &mut cur {
            None => {
                cur = Some(Phrase {
                    start_ms: w.start_ms,
                    end_ms: w.end_ms,
                    text: text.to_string(),
                });
            }
            Some(p) => {
                p.end_ms = w.end_ms;
                p.text.push(' ');
                p.text.push_str(text);
            }
        }
        let split_here = is_sentence_end(text)
            || (is_clause_end(text)
                && cur
                    .as_ref()
                    .is_some_and(|p| p.end_ms.saturating_sub(p.start_ms) >= CLAUSE_SPLIT_MIN_MS));
        if split_here && let Some(p) = cur.take() {
            phrases.push(p);
        }
    }
    if let Some(p) = cur.take() {
        phrases.push(p);
    }
    phrases
}

/// Heuristic fallback (no LLM): build segments of 15-45 s from phrases.
///
/// Los límites son de la heurística, no del producto: existen para tener algo
/// razonable sin LLM, no para imponer una duración.
pub fn select_heuristic(words: &[Word]) -> Vec<Segment> {
    select_heuristic_with_max(words, DEFAULT_MAX_CLIPS)
}

/// Igual que [`select_heuristic`], con tope de clips configurable. La pipeline
/// pasa el suyo para que el límite sea uno solo, no dos que se contradicen.
pub fn select_heuristic_with_max(words: &[Word], max_clips: usize) -> Vec<Segment> {
    let phrases = group_phrases(words);
    let mut segments: Vec<Segment> = Vec::new();

    let mut i = 0;
    while i < phrases.len() && segments.len() < max_clips {
        let start_ms = phrases[i].start_ms;
        let mut end_ms = phrases[i].end_ms;
        let mut title_parts = vec![phrases[i].text.clone()];

        let mut j = i + 1;
        while j < phrases.len() && end_ms - start_ms < HEURISTIC_MAX_MS {
            end_ms = phrases[j].end_ms;
            title_parts.push(phrases[j].text.clone());
            j += 1;
        }

        if end_ms - start_ms >= HEURISTIC_MIN_MS {
            segments.push(Segment {
                start_ms,
                end_ms,
                title: truncate_title(&title_parts.join(" ")),
                reason: "heurística".to_string(),
            });
        }
        i = j;
    }

    segments
}

/// Genera **candidatos** que cubren todo el video, no solo el principio.
///
/// A diferencia de [`select_heuristic`], que corta al llegar al tope y por eso
/// en un podcast de 2 h solo mira los primeros minutos, acá se arman ventanas
/// de 15-45 s a lo largo de toda la transcripción. Si sobran candidatos, se
/// muestrean de forma pareja para que el usuario vea todo el video.
pub fn candidate_segments(words: &[Word], max: usize) -> Vec<Segment> {
    candidate_segments_with_bounds(words, max, HEURISTIC_MIN_MS, HEURISTIC_MAX_MS)
}

/// Igual que [`candidate_segments`], usando el rango de duración elegido en Configuración.
pub fn candidate_segments_for_duration(
    words: &[Word],
    max: usize,
    duration: ReelDuration,
) -> Vec<Segment> {
    let (min_ms, max_ms) = duration.bounds_ms();
    candidate_segments_with_bounds(words, max, min_ms, max_ms)
}

fn candidate_segments_with_bounds(
    words: &[Word],
    max: usize,
    min_ms: u64,
    max_ms: u64,
) -> Vec<Segment> {
    if max == 0 {
        return Vec::new();
    }
    let phrases = group_phrases(words);
    let mut segments: Vec<Segment> = Vec::new();
    let mut index = 0;

    while index < phrases.len() {
        let start_ms = phrases[index].start_ms;
        let limit_ms = start_ms.saturating_add(max_ms);
        let mut end_ms = phrases[index].end_ms;
        let mut title = phrases[index].text.clone();
        let mut next = index + 1;

        // Sumar frases mientras la ventana no pase el máximo.
        while next < phrases.len() && phrases[next].end_ms <= limit_ms {
            end_ms = phrases[next].end_ms;
            title.push(' ');
            title.push_str(&phrases[next].text);
            next += 1;
        }

        if end_ms.saturating_sub(start_ms) >= min_ms {
            segments.push(Segment {
                start_ms,
                end_ms,
                title: truncate_title(&title),
                reason: "candidato".to_string(),
            });
        }
        index = if next > index { next } else { index + 1 };
    }

    if segments.len() > max {
        sample_evenly(segments, max)
    } else {
        segments
    }
}

/// Toma `max` elementos repartidos a lo largo de la lista.
fn sample_evenly(items: Vec<Segment>, max: usize) -> Vec<Segment> {
    let total = items.len();
    let mut sampled = Vec::with_capacity(max);
    for step in 0..max {
        let index = step * total / max;
        if let Some(item) = items.get(index)
            && sampled
                .last()
                .is_none_or(|last: &Segment| last.start_ms != item.start_ms)
        {
            sampled.push(item.clone());
        }
    }
    sampled
}

fn truncate_title(text: &str) -> String {
    crate::subtitle::sanitize_hook_title(text).unwrap_or_else(|| {
        if text.chars().count() > 60 {
            text.chars().take(60).collect()
        } else {
            text.to_string()
        }
    })
}

/// Trozo de transcript con sus tiempos absolutos, para mandar de a uno al LLM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptChunk {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Parte el transcript en trozos de hasta `max_chars` caracteres, sin cortar
/// frases. Una frase individual más larga que el límite viaja sola.
pub fn chunk_transcript(words: &[Word], max_chars: usize) -> Vec<TranscriptChunk> {
    let max_chars = max_chars.max(200);
    let mut chunks: Vec<TranscriptChunk> = Vec::new();
    let mut current: Option<TranscriptChunk> = None;

    for phrase in group_phrases(words) {
        let line = format!(
            "{}\u{2013}{}: {}\n",
            phrase.start_ms, phrase.end_ms, phrase.text
        );
        match &mut current {
            None => {
                current = Some(TranscriptChunk {
                    start_ms: phrase.start_ms,
                    end_ms: phrase.end_ms,
                    text: line,
                });
            }
            Some(chunk) if chunk.text.chars().count() + line.chars().count() <= max_chars => {
                chunk.text.push_str(&line);
                chunk.end_ms = phrase.end_ms;
            }
            Some(_) => {
                chunks.push(current.take().expect("current existe"));
                current = Some(TranscriptChunk {
                    start_ms: phrase.start_ms,
                    end_ms: phrase.end_ms,
                    text: line,
                });
            }
        }
    }
    if let Some(chunk) = current {
        chunks.push(chunk);
    }
    chunks
}

/// Format the transcript compactly for the LLM.
fn transcript_for_llm(words: &[Word]) -> String {
    let mut out = String::new();
    for p in group_phrases(words) {
        out.push_str(&format!("{}–{}: {}\n", p.start_ms, p.end_ms, p.text));
    }
    if out.chars().count() > 16_000 {
        out = out.chars().take(16_000).collect();
    }
    out
}

/// Ask the LLM to pick segments (provider-specific HTTP).
pub async fn select_with_llm(
    provider: LlmProvider,
    key: &str,
    ollama_base_url: Option<&str>,
    words: &[Word],
    duration: ReelDuration,
) -> anyhow::Result<Vec<Segment>> {
    let transcript = transcript_for_llm(words);
    let user = format!("Transcript (times in ms):\n{transcript}");
    let system = system_prompt(duration);

    let raw = match provider {
        LlmProvider::OpenAi => openai_chat(key, OPENAI_MODEL, &system, &user).await?,
        LlmProvider::Anthropic => anthropic_chat(key, ANTHROPIC_MODEL, &system, &user).await?,
        LlmProvider::Google => google_chat(key, GOOGLE_MODEL, &system, &user).await?,
        LlmProvider::Ollama => ollama_chat(ollama_base_url, OLLAMA_MODEL, &system, &user).await?,
    };

    let segments = parse_segments(&raw)?;
    let segments = snap_segments_to_words(segments, words);
    Ok(sanitize_segments(
        segments,
        transcript_end_ms(words),
        DEFAULT_MAX_CLIPS,
    ))
}

/// Fin del contenido hablado: el techo natural de un segmento. Un clip no
/// puede empezar después de la última palabra.
pub fn transcript_end_ms(words: &[Word]) -> u64 {
    words.iter().map(|w| w.end_ms).max().unwrap_or(0)
}

/// Alinea los bordes de cada segmento con palabras y fronteras naturales
/// (oraciones/pausas o cláusulas) del transcript, y agrega aire (pre/post-roll)
/// acotado a la mitad del silencio con las palabras vecinas.
///
/// Resuelve tres problemas reales:
/// 1. Si el LLM interpola un timestamp a mitad de una palabra o frase, el corte
///    salta al inicio/fin real de la oración o cláusula más cercana.
/// 2. Si el borde cae sobre una cola huérfana de 1–3 palabras de la frase
///    anterior (`"...desastre. La clave es..."`), avanza al inicio limpio de la
///    oración siguiente.
/// 3. Deja hasta [`PRE_ROLL_MS`] antes de la primera palabra y [`POST_ROLL_MS`]
///    después de la última (sin pisar jamás la palabra vecina) para que ni el
///    ataque acústico ni el fade de 40 ms muerdan la voz.
pub fn snap_segments_to_words(segments: Vec<Segment>, words: &[Word]) -> Vec<Segment> {
    if words.is_empty() {
        return segments;
    }
    segments
        .into_iter()
        .map(|segment| snap_segment(segment, words))
        .collect()
}

fn snap_segment(mut segment: Segment, words: &[Word]) -> Segment {
    if segment.end_ms <= segment.start_ms {
        return segment;
    }
    let Some(mut first_idx) = words
        .iter()
        .position(|w| crate::subtitle::word_in_segment(w, segment.start_ms, segment.end_ms))
    else {
        return segment;
    };
    let mut last_idx = words
        .iter()
        .rposition(|w| crate::subtitle::word_in_segment(w, segment.start_ms, segment.end_ms))
        .unwrap_or(first_idx);

    // Solo ajustamos un borde si hay palabras reales cerca de ese borde (evita
    // colapsar segmentos en tests con transcripts sintéticos de 1 sola palabra).
    let snap_start = words[first_idx].start_ms.abs_diff(segment.start_ms) <= 4_000;
    let snap_end = words[last_idx].end_ms.abs_diff(segment.end_ms) <= 4_000;

    if snap_start {
        first_idx = snap_start_index(words, first_idx, last_idx);
    }
    if snap_end {
        last_idx = snap_end_index(words, first_idx, last_idx);
    }

    let new_start = if snap_start {
        let word_start = words[first_idx].start_ms;
        let pre_roll = if first_idx > 0 {
            let prev_end = words[first_idx - 1].end_ms;
            (word_start.saturating_sub(prev_end) / 2).min(PRE_ROLL_MS)
        } else {
            word_start.min(PRE_ROLL_MS)
        };
        word_start.saturating_sub(pre_roll)
    } else {
        segment.start_ms
    };

    let new_end = if snap_end {
        let word_end = words[last_idx].end_ms;
        let post_roll = if last_idx + 1 < words.len() {
            let next_start = words[last_idx + 1].start_ms;
            (next_start.saturating_sub(word_end) / 2).min(POST_ROLL_MS)
        } else {
            0
        };
        word_end.saturating_add(post_roll)
    } else {
        segment.end_ms
    };

    if new_end.saturating_sub(new_start) >= MIN_SANE_SEGMENT_MS {
        segment.start_ms = new_start;
        segment.end_ms = new_end;
    }
    segment
}

fn is_sentence_start(words: &[Word], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = &words[i - 1];
    let cur = &words[i];
    is_sentence_end(&prev.text) || cur.start_ms.saturating_sub(prev.end_ms) >= SENTENCE_PAUSE_MS
}

fn is_clause_start(words: &[Word], i: usize) -> bool {
    if is_sentence_start(words, i) {
        return true;
    }
    let prev = &words[i - 1];
    let cur = &words[i];
    is_clause_end(&prev.text) || cur.start_ms.saturating_sub(prev.end_ms) >= CLAUSE_PAUSE_MS
}

fn is_sentence_end_at(words: &[Word], i: usize) -> bool {
    if i + 1 >= words.len() {
        return true;
    }
    let cur = &words[i];
    let next = &words[i + 1];
    is_sentence_end(&cur.text) || next.start_ms.saturating_sub(cur.end_ms) >= SENTENCE_PAUSE_MS
}

fn is_clause_end_at(words: &[Word], i: usize) -> bool {
    if is_sentence_end_at(words, i) {
        return true;
    }
    let cur = &words[i];
    let next = &words[i + 1];
    is_clause_end(&cur.text) || next.start_ms.saturating_sub(cur.end_ms) >= CLAUSE_PAUSE_MS
}

fn snap_start_index(words: &[Word], first_idx: usize, last_idx: usize) -> usize {
    if is_sentence_start(words, first_idx) {
        return first_idx;
    }
    let anchor_ms = words[first_idx].start_ms;
    let end_ms = words[last_idx].end_ms;
    let valid_candidate =
        |i: usize| i <= last_idx && end_ms.saturating_sub(words[i].start_ms) >= MIN_SANE_SEGMENT_MS;
    // Distancia en habla afectada (sin penalizar el silencio después de un punto).
    let speech_dist = |i: usize| {
        if i <= first_idx {
            anchor_ms.saturating_sub(words[i].start_ms)
        } else {
            words[i - 1].end_ms.saturating_sub(anchor_ms)
        }
    };

    // 1. Prioridad a inicios de oración reales (hasta 2.0 s de habla atrás o adelante).
    let best_sentence = (0..=last_idx)
        .filter(|&i| valid_candidate(i) && is_sentence_start(words, i) && speech_dist(i) <= 2_000)
        .min_by_key(|&i| speech_dist(i));
    if let Some(idx) = best_sentence {
        return idx;
    }

    // 2. Fallback a frontera de cláusula/pausa breve (±1.5 s de habla).
    (0..=last_idx)
        .filter(|&i| valid_candidate(i) && is_clause_start(words, i) && speech_dist(i) <= 1_500)
        .min_by_key(|&i| speech_dist(i))
        .unwrap_or(first_idx)
}

fn snap_end_index(words: &[Word], first_idx: usize, last_idx: usize) -> usize {
    if is_sentence_end_at(words, last_idx) {
        return last_idx;
    }
    let anchor_ms = words[last_idx].end_ms;
    let start_ms = words[first_idx].start_ms;
    let valid_candidate = |i: usize| {
        i >= first_idx && words[i].end_ms.saturating_sub(start_ms) >= MIN_SANE_SEGMENT_MS
    };
    // Distancia en habla afectada (sin penalizar el silencio antes de la frase siguiente).
    let speech_dist = |i: usize| {
        if i < last_idx {
            anchor_ms.saturating_sub(words[i + 1].start_ms)
        } else {
            words[i].end_ms.saturating_sub(anchor_ms)
        }
    };

    // 1. Prioridad a fines de oración reales (hasta 2.0 s de habla atrás o adelante).
    let best_sentence = (first_idx..words.len())
        .filter(|&i| valid_candidate(i) && is_sentence_end_at(words, i) && speech_dist(i) <= 2_000)
        .min_by_key(|&i| speech_dist(i));
    if let Some(idx) = best_sentence {
        return idx;
    }

    // 2. Fallback a fin de cláusula/pausa breve (±1.5 s de habla).
    (first_idx..words.len())
        .filter(|&i| valid_candidate(i) && is_clause_end_at(words, i) && speech_dist(i) <= 1_500)
        .min_by_key(|&i| speech_dist(i))
        .unwrap_or(last_idx)
}

/// Ajusta lo que devolvió el LLM a algo renderizable, **sin imponer duración**.
///
/// Reglas, en orden:
/// 1. Tirar segmentos con tiempo inválido (`end <= start`).
/// 2. Acotarlos a la duración real del video (el LLM inventa tiempos).
/// 3. Tirar los que quedaron por debajo del piso de cordura.
/// 4. Quedarse con el primero de cada par que se solape más de la mitad.
/// 5. Cortar la lista al máximo pedido.
///
/// Un segmento de 90 s se **conserva**: la duración la decide el LLM, y el
/// render tarda lo que dure lo elegido. Acotarla acá sería una regla que nadie
/// pidió.
pub fn sanitize_segments(
    segments: Vec<Segment>,
    source_duration_ms: u64,
    max_clips: usize,
) -> Vec<Segment> {
    let mut cleaned: Vec<Segment> = Vec::new();

    for mut segment in segments {
        if segment.end_ms <= segment.start_ms {
            continue;
        }
        // Acotar al video real. Si empieza después del final, no existe.
        if segment.start_ms >= source_duration_ms {
            continue;
        }
        segment.end_ms = segment.end_ms.min(source_duration_ms);
        if segment.end_ms.saturating_sub(segment.start_ms) < MIN_SANE_SEGMENT_MS {
            continue;
        }
        if cleaned.iter().any(|kept| overlaps_most_of(kept, &segment)) {
            continue;
        }
        cleaned.push(segment);
        if cleaned.len() >= max_clips {
            break;
        }
    }

    cleaned
}

/// ¿Se solapan más de la mitad del más corto de los dos?
fn overlaps_most_of(a: &Segment, b: &Segment) -> bool {
    let overlap_start = a.start_ms.max(b.start_ms);
    let overlap_end = a.end_ms.min(b.end_ms);
    if overlap_end <= overlap_start {
        return false;
    }
    let overlap = overlap_end - overlap_start;
    let shorter = (a.end_ms - a.start_ms).min(b.end_ms - b.start_ms);
    overlap * 2 > shorter
}

fn extract_json(raw: &str) -> &str {
    let s = raw.trim();
    let s = s
        .strip_prefix("```json")
        .or_else(|| s.strip_prefix("```"))
        .unwrap_or(s);
    let s = s.strip_suffix("```").unwrap_or(s);
    s.trim()
}

/// Parsea la respuesta del LLM: acepta un array JSON o un bloque markdown.
pub fn parse_segments(raw: &str) -> anyhow::Result<Vec<Segment>> {
    let cleaned = extract_json(raw);
    serde_json::from_str(cleaned)
        .with_context(|| format!("respuesta del LLM no es JSON válido: {cleaned}"))
}

async fn openai_chat(key: &str, model: &str, system: &str, user: &str) -> anyhow::Result<String> {
    let resp: serde_json::Value = reqwest::Client::new()
        .post("https://api.openai.com/v1/chat/completions")
        .bearer_auth(key)
        .json(&serde_json::json!({
            "model": model,
            "temperature": 0.4,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ]
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string())
}

async fn anthropic_chat(
    key: &str,
    model: &str,
    system: &str,
    user: &str,
) -> anyhow::Result<String> {
    let resp: serde_json::Value = reqwest::Client::new()
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&serde_json::json!({
            "model": model,
            "max_tokens": 2048,
            "system": system,
            "messages": [{"role": "user", "content": user}]
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string())
}

async fn google_chat(key: &str, model: &str, system: &str, user: &str) -> anyhow::Result<String> {
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={key}"
    );
    let resp: serde_json::Value = reqwest::Client::new()
        .post(url)
        .json(&serde_json::json!({
            "system_instruction": {"parts": [{"text": system}]},
            "contents": [{"role": "user", "parts": [{"text": user}]}]
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string())
}

async fn ollama_chat(
    base_url: Option<&str>,
    model: &str,
    system: &str,
    user: &str,
) -> anyhow::Result<String> {
    let base = base_url.unwrap_or("http://localhost:11434");
    let resp: serde_json::Value = reqwest::Client::new()
        .post(format!("{base}/api/chat"))
        .json(&serde_json::json!({
            "model": model,
            "stream": false,
            "format": "json",
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ]
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string())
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
    fn groups_phrases_at_punctuation() {
        let words = vec![
            word("Hola", 0, 100),
            word("mundo.", 100, 200),
            word("Segunda", 300, 400),
            word("frase", 400, 500),
        ];
        let phrases = group_phrases(&words);
        assert_eq!(phrases.len(), 2);
        assert_eq!(phrases[0].text, "Hola mundo.");
        assert_eq!(phrases[1].start_ms, 300);
    }

    #[test]
    fn heuristic_respects_a_custom_clip_cap() {
        // Frases cortas separadas por huecos: cada una dura más de 15 s.
        let words: Vec<Word> = (0..10)
            .map(|i| word("frase.", i * 20_000, i * 20_000 + 16_000))
            .collect();
        assert!(select_heuristic(&words).len() > 2, "hay más clips posibles");
        assert_eq!(select_heuristic_with_max(&words, 2).len(), 2);
        assert_eq!(select_heuristic_with_max(&words, 0).len(), 0);
    }

    #[test]
    fn heuristic_respects_minimum_duration() {
        let words = vec![word("corto.", 0, 1000)];
        assert!(select_heuristic(&words).is_empty());
    }

    #[test]
    fn heuristic_selects_long_enough_segment() {
        let words = vec![
            word("esto", 0, 10_000),
            word("dura", 10_000, 20_000),
            word("bastante.", 20_000, 20_000),
        ];
        let segments = select_heuristic(&words);
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].start_ms, 0);
        assert!(segments[0].end_ms - segments[0].start_ms >= HEURISTIC_MIN_MS);
    }

    fn segment(start: u64, end: u64) -> Segment {
        Segment {
            start_ms: start,
            end_ms: end,
            title: "t".into(),
            reason: "r".into(),
        }
    }

    #[test]
    fn sanitize_keeps_a_long_segment() {
        // 90 s: lo que una regla estricta de 45 s habría recortado.
        let kept = sanitize_segments(vec![segment(0, 90_000)], 600_000, 5);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].end_ms, 90_000);
    }

    #[test]
    fn sanitize_clamps_to_the_source_duration() {
        let kept = sanitize_segments(vec![segment(590_000, 999_000)], 600_000, 5);
        assert_eq!(kept[0].end_ms, 600_000);
    }

    #[test]
    fn sanitize_drops_inverted_and_empty_ranges() {
        let kept = sanitize_segments(
            vec![segment(5_000, 5_000), segment(9_000, 3_000)],
            600_000,
            5,
        );
        assert!(kept.is_empty());
    }

    #[test]
    fn sanitize_drops_segments_beyond_the_source() {
        let kept = sanitize_segments(vec![segment(700_000, 720_000)], 600_000, 5);
        assert!(kept.is_empty());
    }

    #[test]
    fn sanitize_drops_suspiciously_short_segments() {
        let kept = sanitize_segments(vec![segment(1_000, 1_200)], 600_000, 5);
        assert!(kept.is_empty());
    }

    #[test]
    fn sanitize_deduplicates_heavy_overlap_keeping_the_first() {
        let kept = sanitize_segments(vec![segment(0, 30_000), segment(2_000, 32_000)], 600_000, 5);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].start_ms, 0);
    }

    #[test]
    fn sanitize_allows_adjacent_segments() {
        let kept = sanitize_segments(
            vec![segment(0, 30_000), segment(30_000, 60_000)],
            600_000,
            5,
        );
        assert_eq!(kept.len(), 2, "tocarse no es solaparse");
    }

    #[test]
    fn sanitize_respects_the_clip_cap() {
        let many: Vec<Segment> = (0..10)
            .map(|i| segment(i * 60_000, i * 60_000 + 30_000))
            .collect();
        let kept = sanitize_segments(many, 600_000, 3);
        assert_eq!(kept.len(), 3);
    }

    #[test]
    fn candidates_cover_the_whole_video_without_overlap() {
        // 10 frases de 20 s: la heurística vieja solo miraba el principio.
        let words: Vec<Word> = (0..10)
            .map(|i| word("frase.", i * 20_000, i * 20_000 + 16_000))
            .collect();
        let candidates = candidate_segments(&words, 20);
        assert!(candidates.len() >= 2);
        let first = candidates.first().unwrap();
        let last = candidates.last().unwrap();
        assert_eq!(first.start_ms, 0);
        assert!(last.start_ms > 60_000, "debe llegar al final: {last:?}");
        for pair in candidates.windows(2) {
            assert!(pair[0].end_ms <= pair[1].start_ms, "se solapan: {pair:?}");
        }
        for candidate in &candidates {
            let duration = candidate.end_ms - candidate.start_ms;
            assert!(
                (HEURISTIC_MIN_MS..=HEURISTIC_MAX_MS).contains(&duration),
                "{candidate:?}"
            );
        }
    }

    #[test]
    fn candidates_are_sampled_evenly_when_there_are_too_many() {
        let words: Vec<Word> = (0..100)
            .map(|i| word("frase.", i * 20_000, i * 20_000 + 16_000))
            .collect();
        let all = candidate_segments(&words, 1000);
        assert!(all.len() > 5);
        let sampled = candidate_segments(&words, 5);
        assert_eq!(sampled.len(), 5);
        assert_eq!(
            sampled.first().unwrap().start_ms,
            all.first().unwrap().start_ms
        );
        assert!(sampled.last().unwrap().start_ms > all[all.len() / 2].start_ms);
    }

    #[test]
    fn candidate_generation_handles_zero_and_empty() {
        assert!(candidate_segments(&[], 10).is_empty());
        let words = vec![word("hola.", 0, 20_000)];
        assert!(candidate_segments(&words, 0).is_empty());
        assert_eq!(candidate_segments(&words, 10).len(), 1);
    }

    #[test]
    fn transcript_chunks_keep_every_phrase_and_respect_the_budget() {
        let words: Vec<Word> = (0..40)
            .map(|i| word(&format!("palabra{i}."), i * 1_000, i * 1_000 + 900))
            .collect();
        let chunks = chunk_transcript(&words, 300);
        assert!(chunks.len() > 1, "debería partirse");
        for chunk in &chunks {
            assert!(chunk.end_ms >= chunk.start_ms);
            // El límite puede excederse por una sola frase, no por varias.
            assert!(chunk.text.chars().count() <= 320, "{}", chunk.text.len());
        }
        let joined: String = chunks.iter().map(|chunk| chunk.text.clone()).collect();
        for i in 0..40 {
            assert!(joined.contains(&format!("palabra{i}.")), "falta palabra{i}");
        }
        assert_eq!(chunks.first().unwrap().start_ms, 0);
        assert_eq!(chunks.last().unwrap().end_ms, 39_900);
    }

    #[test]
    fn pasing_a_markdown_fence_works_for_llm_output() {
        let raw =
            "```json\n[{\"start_ms\":0,\"end_ms\":2000,\"title\":\"t\",\"reason\":\"r\"}]\n```";
        assert_eq!(parse_segments(raw).unwrap().len(), 1);
    }

    #[test]
    fn transcript_end_is_the_last_word_end() {
        let words = vec![word("a", 0, 1_000), word("b", 1_000, 2_500)];
        assert_eq!(transcript_end_ms(&words), 2_500);
        assert_eq!(transcript_end_ms(&[]), 0);
    }

    #[test]
    fn snap_segments_drops_orphan_tail_and_pads_into_silence_gaps() {
        let words = vec![
            word("Todo", 8_000, 8_400),
            word("un", 8_400, 8_700),
            word("desastre.", 8_700, 9_200),
            // Hueco de 400 ms (9_200..9_600) antes de la oración principal:
            word("La", 9_600, 9_900),
            word("clave", 9_900, 10_400),
            word("fue", 10_400, 10_800),
            word("empezar", 10_800, 11_400),
            word("de", 11_400, 11_700),
            word("nuevo.", 11_700, 12_300),
            // Hueco de 500 ms (12_300..12_800) antes de la oración siguiente:
            word("Porque", 12_800, 13_200),
            word("después", 13_200, 13_700),
        ];

        // El LLM cortó en 8_600 (mordiendo "un desastre." de la frase anterior)
        // y en 13_300 (colando "Porque" de la frase siguiente).
        let raw = vec![segment(8_600, 13_300)];
        let snapped = snap_segments_to_words(raw, &words);
        assert_eq!(snapped.len(), 1);
        // Debe arrancar en "La" (9_600) menos PRE_ROLL_MS (120) = 9_480,
        // y terminar en "nuevo." (12_300) más POST_ROLL_MS (180) = 12_480.
        assert_eq!(snapped[0].start_ms, 9_600 - PRE_ROLL_MS);
        assert_eq!(snapped[0].end_ms, 12_300 + POST_ROLL_MS);

        // Y es idempotente si se vuelve a pasar en render_selected.
        let again = snap_segments_to_words(snapped.clone(), &words);
        assert_eq!(again, snapped);
    }

    #[test]
    fn candidate_segments_for_duration_honors_all_three_ranges() {
        // 12 frases de 10 s seguidas (total 120 s).
        let words: Vec<Word> = (0..12)
            .map(|i| word("frase.", i * 10_000, i * 10_000 + 9_500))
            .collect();

        // Short (7–45 s) acepta hasta una frase suelta de ~9.5 s.
        let short_single = vec![word("breve.", 0, 8_000)];
        assert_eq!(
            candidate_segments_for_duration(&short_single, 10, ReelDuration::Short).len(),
            1
        );
        assert!(
            candidate_segments_for_duration(&short_single, 10, ReelDuration::Medium).is_empty()
        );

        // Medium (30–45 s) acota a ≤ 45 s; Long (30–90 s) arma bloques de hasta 90 s.
        let med = candidate_segments_for_duration(&words, 10, ReelDuration::Medium);
        let long = candidate_segments_for_duration(&words, 10, ReelDuration::Long);
        assert!(
            med.iter()
                .all(|s| (30_000..=45_000).contains(&(s.end_ms - s.start_ms)))
        );
        assert!(long.iter().any(|s| s.end_ms - s.start_ms > 45_000));
        assert!(
            long.iter()
                .all(|s| (30_000..=90_000).contains(&(s.end_ms - s.start_ms)))
        );
    }
}
