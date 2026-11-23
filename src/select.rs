//! Segment selection: LLM (OpenAI/Anthropic/Google/Ollama) or heuristic fallback.

use crate::config::LlmProvider;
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

const SYSTEM_PROMPT: &str = "\
You are a short-form video editor. Given a transcript with millisecond timestamps, \
choose the 2-5 most engaging, self-contained segments (typically 15-45 seconds, but \
trust your editorial judgment: a longer segment is fine if it needs the room) that would make \
viral vertical clips. Return ONLY a JSON array of objects, no prose, no markdown: \
[{\"start_ms\": number, \"end_ms\": number, \"title\": \"3-9 words, in the transcript's language\", \
\"reason\": \"one short sentence\"}]. Times must be within the transcript bounds and non-overlapping.";

/// A phrase (usually a sentence) with its time span.
#[derive(Debug, Clone)]
struct Phrase {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

fn is_sentence_end(text: &str) -> bool {
    matches!(text.chars().last(), Some('.' | '!' | '?' | '…'))
}

/// Group words into phrases ending at sentence punctuation.
fn group_phrases(words: &[Word]) -> Vec<Phrase> {
    let mut phrases = Vec::new();
    let mut cur: Option<Phrase> = None;

    for w in words {
        let text = w.text.trim();
        if text.is_empty() {
            continue;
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
        if is_sentence_end(text)
            && let Some(p) = cur.take()
        {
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
    if max == 0 {
        return Vec::new();
    }
    let phrases = group_phrases(words);
    let mut segments: Vec<Segment> = Vec::new();
    let mut index = 0;

    while index < phrases.len() {
        let start_ms = phrases[index].start_ms;
        let limit_ms = start_ms.saturating_add(HEURISTIC_MAX_MS);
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

        if end_ms.saturating_sub(start_ms) >= HEURISTIC_MIN_MS {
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
    if text.chars().count() > 60 {
        text.chars().take(60).collect()
    } else {
        text.to_string()
    }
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
) -> anyhow::Result<Vec<Segment>> {
    let transcript = transcript_for_llm(words);
    let user = format!("Transcript (times in ms):\n{transcript}");

    let raw = match provider {
        LlmProvider::OpenAi => openai_chat(key, OPENAI_MODEL, SYSTEM_PROMPT, &user).await?,
        LlmProvider::Anthropic => {
            anthropic_chat(key, ANTHROPIC_MODEL, SYSTEM_PROMPT, &user).await?
        }
        LlmProvider::Google => google_chat(key, GOOGLE_MODEL, SYSTEM_PROMPT, &user).await?,
        LlmProvider::Ollama => {
            ollama_chat(ollama_base_url, OLLAMA_MODEL, SYSTEM_PROMPT, &user).await?
        }
    };

    let segments = parse_segments(&raw)?;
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
}
