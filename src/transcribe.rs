//! Transcripción con timestamps por palabra.
//!
//! El transporte (HTTP a AssemblyAI) y el parseo están **separados**: el
//! parseo vive en `parse_transcript`, que es una función pura testeable con un
//! JSON guardado en `tests/fixtures/`. Sin esa separación, probar el pipeline
//! costaría una key y plata en cada corrida.
//!
//! La app habla con AssemblyAI a través del trait [`Transcriber`]; los tests
//! usan [`Fixture`], que devuelve las palabras ya resueltas.

use crate::ffmpeg;
use crate::log;
use crate::model::Word;
use anyhow::Context;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Duration, Instant};

const BASE: &str = "https://api.assemblyai.com/v2";

/// Cuánto esperar como máximo a que AssemblyAI termine una transcripción.
/// Dos horas de audio tardan minutos, no horas; el tope existe para no dejar
/// la UI girando para siempre si la API se queda en `queued`.
const POLL_TIMEOUT: Duration = Duration::from_secs(3 * 60 * 60);

/// AssemblyAI puede devolver un cuerpo enorme en un error. Recortamos para que
/// el mensaje entre en la UI sin perder el motivo.
const MAX_ERROR_CHARS: usize = 600;

#[derive(Debug, serde::Deserialize)]
struct UploadResponse {
    upload_url: String,
}

#[derive(Debug, serde::Deserialize)]
struct TranscriptResponse {
    id: String,
    status: String,
    words: Option<Vec<Word>>,
    /// AssemblyAI pone acá el motivo cuando `status == "error"`.
    error: Option<String>,
}

/// Respuesta completa de `GET /v2/transcript/:id`, reducida a lo que usamos.
#[derive(Debug, serde::Deserialize)]
struct WordResponse {
    words: Option<Vec<Word>>,
}

/// Convierte la respuesta JSON de AssemblyAI en palabras.
///
/// Es pura (no toca disco ni red) para poder testearla con el fixture. Una
/// respuesta sin `words` no es un error: un audio sin habla produce un
/// transcript válido y vacío, y ese caso lo decide la selección, no el parseo.
pub fn parse_transcript(json: &str) -> anyhow::Result<Vec<Word>> {
    let response: WordResponse = serde_json::from_str(json)
        .context("AssemblyAI devolvió un JSON de transcripción inválido")?;
    Ok(response.words.unwrap_or_default())
}

/// Sub-etapas concretas de la transcripción para mostrar progreso en vivo en la
/// UI y saber exactamente en qué punto está trabajando (o esperando) la app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscribeStep {
    ExtractingAudio,
    Uploading { bytes: u64 },
    Submitting,
    Polling { queued: bool, elapsed_secs: u64 },
}

/// De dónde salen las palabras del video.
///
/// El futuro se devuelve boxeado (en vez de `async fn` en el trait) para que
/// el trait sea usable como `Box<dyn Transcriber>`: la pipeline elige el
/// transcriptor en runtime (AssemblyAI real o fixture en tests) sin volverse
/// genérica en toda su firma.
pub trait Transcriber: Send + Sync {
    fn transcribe<'a>(
        &'a self,
        path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Vec<Word>>> + Send + 'a>>;

    fn transcribe_with_progress<'a>(
        &'a self,
        path: &'a Path,
        _on_step: Box<dyn FnMut(TranscribeStep) + Send + 'a>,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Vec<Word>>> + Send + 'a>> {
        self.transcribe(path)
    }
}

/// Transcriptor real: extrae el audio, lo sube y consulta AssemblyAI.
#[derive(Debug, Clone)]
pub struct AssemblyAi {
    key: String,
    /// ffmpeg se usa para no subir el video entero: AssemblyAI solo necesita
    /// el audio, y así un podcast de 2 h entra cómodo en el límite de 2.2 GB.
    ffmpeg: PathBuf,
}

impl AssemblyAi {
    pub fn new(key: impl Into<String>, ffmpeg: impl Into<PathBuf>) -> Self {
        Self {
            key: key.into(),
            ffmpeg: ffmpeg.into(),
        }
    }
}

impl Transcriber for AssemblyAi {
    fn transcribe<'a>(
        &'a self,
        path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Vec<Word>>> + Send + 'a>> {
        self.transcribe_with_progress(path, Box::new(|_| {}))
    }

    fn transcribe_with_progress<'a>(
        &'a self,
        path: &'a Path,
        mut on_step: Box<dyn FnMut(TranscribeStep) + Send + 'a>,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Vec<Word>>> + Send + 'a>> {
        Box::pin(async move {
            on_step(TranscribeStep::ExtractingAudio);
            let temp = tempfile::tempdir().context("no se pudo crear el temporal del audio")?;
            let temp_dir = temp.path().to_path_buf();

            log::info(format!(
                "[transcribe] separando audio con ffmpeg: {}",
                path.display()
            ));
            let t_extract = Instant::now();
            let ffmpeg = self.ffmpeg.clone();
            let source = path.to_path_buf();
            let audio_path = tokio::task::spawn_blocking(move || {
                ffmpeg::extract_audio_for_upload(&ffmpeg, &source, &temp_dir)
            })
            .await
            .context("la extracción de audio se cortó")??;

            let bytes = tokio::fs::read(&audio_path)
                .await
                .with_context(|| format!("no se pudo leer {}", audio_path.display()))?;
            let byte_len = bytes.len() as u64;
            let file_name = audio_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "audio".to_string());
            log::info(format!(
                "[transcribe] audio listo en {:.1}s ({:.2} MB, {file_name})",
                t_extract.elapsed().as_secs_f64(),
                byte_len as f64 / (1024.0 * 1024.0)
            ));

            on_step(TranscribeStep::Uploading { bytes: byte_len });
            let client = client();
            let t_upload = Instant::now();
            log::info(format!(
                "[transcribe] subiendo {:.2} MB a {BASE}/upload (HTTP/1.1, connect_timeout=15s, timeout=600s)…",
                byte_len as f64 / (1024.0 * 1024.0)
            ));
            let audio_url = upload(&client, &self.key, bytes).await?;
            log::info(format!(
                "[transcribe] subida completada en {:.1}s",
                t_upload.elapsed().as_secs_f64()
            ));

            on_step(TranscribeStep::Submitting);
            log::info("[transcribe] creando job en AssemblyAI (/v2/transcript)…");
            let id = submit(&client, &self.key, &audio_url).await?;
            log::info(format!("[transcribe] job aceptado por AssemblyAI: id={id}"));

            poll(&client, &self.key, &id, &mut *on_step).await
        })
    }
}

/// Transcriptor de tests: devuelve palabras predefinidas sin red ni costo.
#[derive(Debug, Clone, Default)]
pub struct Fixture(pub Vec<Word>);

impl Fixture {
    pub fn new(words: Vec<Word>) -> Self {
        Self(words)
    }
}

impl Transcriber for Fixture {
    fn transcribe<'a>(
        &'a self,
        _path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Vec<Word>>> + Send + 'a>> {
        Box::pin(async move { Ok(self.0.clone()) })
    }
}

fn client() -> reqwest::Client {
    // `http1_only()` + `connect_timeout(15s)`: en Windows nativo (`schannel`),
    // negociar HTTP/2 contra Cloudflare con un POST grande de audio puede quedar
    // bloqueado por ventana de flujo, y una ruta IPv6 rota cuelga el SYN sin tope.
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .http1_only()
        .build()
        .expect("failed to build http client")
}

/// Sube el audio ya extraído y devuelve su URL hospedada.
///
/// `/v2/upload` espera **los bytes crudos** con `Content-Type:
/// application/octet-stream` (así lo muestran los ejemplos de la API). Con
/// multipart, AssemblyAI guardaba el sobre MIME completo y al transcribir
/// fallaba con "File type application/octet-stream (data)".
async fn upload(client: &reqwest::Client, key: &str, bytes: Vec<u8>) -> anyhow::Result<String> {
    upload_to(client, BASE, key, bytes).await
}

async fn upload_to(
    client: &reqwest::Client,
    base: &str,
    key: &str,
    bytes: Vec<u8>,
) -> anyhow::Result<String> {
    let resp = client
        .post(format!("{base}/upload"))
        .header("authorization", key)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        // 10 minutos alcanzan incluso para pistas copiadas sin recodificar (~100 MB)
        // en conexiones domésticas lentas; si la red cae al conectar, `connect_timeout(15s)` corta rápido.
        .timeout(Duration::from_secs(600))
        .body(bytes)
        .send()
        .await
        .context("no se pudo subir el audio a AssemblyAI")?;

    let uploaded: UploadResponse = read_json(resp, "la subida del audio").await?;
    Ok(uploaded.upload_url)
}

/// Submit a transcript job for a hosted audio URL.
async fn submit(client: &reqwest::Client, key: &str, audio_url: &str) -> anyhow::Result<String> {
    let resp = client
        .post(format!("{BASE}/transcript"))
        .header("authorization", key)
        .json(&serde_json::json!({ "audio_url": audio_url }))
        .send()
        .await
        .context("no se pudo enviar el audio a transcribir")?;

    let transcript: TranscriptResponse = read_json(resp, "el envío a transcripción").await?;
    Ok(transcript.id)
}

/// Poll until the job finishes and return word-level timestamps.
async fn poll(
    client: &reqwest::Client,
    key: &str,
    id: &str,
    on_step: &mut (dyn FnMut(TranscribeStep) + Send),
) -> anyhow::Result<Vec<Word>> {
    let started = Instant::now();
    let deadline = started + POLL_TIMEOUT;
    let mut last_status = String::new();
    let mut last_heartbeat_secs = 0u64;
    let mut transient_failures = 0u32;

    loop {
        let elapsed_secs = started.elapsed().as_secs();
        let send_res = client
            .get(format!("{BASE}/transcript/{id}"))
            .header("authorization", key)
            .send()
            .await;

        let resp = match send_res {
            Ok(resp) => {
                transient_failures = 0;
                resp
            }
            Err(err) if transient_failures < 3 => {
                transient_failures += 1;
                log::warn(format!(
                    "[transcribe] fallo transitorio consultando {id} (intento {transient_failures}/3): {err}"
                ));
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
            Err(err) => {
                return Err(err).context("no se pudo consultar el estado de la transcripción");
            }
        };

        let resp: TranscriptResponse = read_json(resp, "la consulta del transcript").await?;

        match resp.status.as_str() {
            "completed" => {
                let words = resp.words.unwrap_or_default();
                log::info(format!(
                    "[transcribe] transcripción {id} completada en {elapsed_secs}s ({} palabras)",
                    words.len()
                ));
                return Ok(words);
            }
            "error" => {
                let msg = transcript_failure(&resp);
                log::error(format!("[transcribe] {msg}"));
                anyhow::bail!("{msg}");
            }
            status if Instant::now() >= deadline => {
                anyhow::bail!(
                    "AssemblyAI no terminó la transcripción en {} horas (estado: {status}). Reintentá más tarde.",
                    POLL_TIMEOUT.as_secs() / 3600,
                )
            }
            status => {
                let queued = status == "queued";
                on_step(TranscribeStep::Polling {
                    queued,
                    elapsed_secs,
                });
                if status != last_status || elapsed_secs >= last_heartbeat_secs + 15 {
                    log::info(format!(
                        "[transcribe] AssemblyAI estado={status} ({elapsed_secs}s)"
                    ));
                    last_status.clear();
                    last_status.push_str(status);
                    last_heartbeat_secs = elapsed_secs;
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }
    }
}

/// Convierte una respuesta HTTP en el JSON esperado, con un error que diga
/// **qué** devolvió AssemblyAI.
///
/// `error_for_status()` descartaba el cuerpo, así que un 402, un 401 o un 413
/// se veían todos igual: "AssemblyAI devolvió un error". Eso hacía imposible
/// diagnosticar desde la UI.
async fn read_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    what: &str,
) -> anyhow::Result<T> {
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();

    if !(200..300).contains(&status) {
        anyhow::bail!("{}", api_error(what, status, &body));
    }

    serde_json::from_str(&body).with_context(|| {
        format!(
            "AssemblyAI devolvió algo inesperado en {what}: {}",
            truncate_body(&body)
        )
    })
}

/// Mensaje de error con el código HTTP, una pista accionable y el texto de la API.
fn api_error(what: &str, status: u16, body: &str) -> String {
    let hint = match status {
        401 | 403 => " — la key de AssemblyAI es inválida o no tiene permisos",
        402 => " — la cuenta de AssemblyAI no tiene saldo o plan activo",
        413 => " — el audio supera el límite de tamaño (2.2 GB)",
        429 => " — demasiadas solicitudes seguidas; esperá unos segundos",
        _ => "",
    };
    format!(
        "Falló {what} en AssemblyAI (HTTP {status}){hint}: {}",
        api_detail(body)
    )
}

/// Extrae `{"error": "..."}` del cuerpo; si no hay JSON, muestra el cuerpo crudo.
fn api_detail(body: &str) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|error| error.as_str())
                .map(str::to_string)
                .or_else(|| {
                    value
                        .get("message")
                        .and_then(|message| message.as_str())
                        .map(str::to_string)
                })
        })
        .unwrap_or_else(|| body.to_string());

    if detail.trim().is_empty() {
        "sin detalle".to_string()
    } else {
        truncate_body(&detail)
    }
}

fn truncate_body(body: &str) -> String {
    let body = body.trim();
    if body.chars().count() <= MAX_ERROR_CHARS {
        return body.to_string();
    }
    let cut: String = body.chars().take(MAX_ERROR_CHARS).collect();
    format!("{cut}…")
}

/// Motivo del fallo cuando el transcript queda en `status: "error"`.
fn transcript_failure(resp: &TranscriptResponse) -> String {
    let detail = resp
        .error
        .as_deref()
        .map(truncate_body)
        .unwrap_or_else(|| "AssemblyAI no dio un motivo; probá de nuevo".to_string());
    format!(
        "AssemblyAI falló al transcribir el audio (transcript {}): {detail}",
        resp.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixture real de respuesta de AssemblyAI, embebido en el binario de test:
    /// `include_str!` no toca disco al correr, así el test sigue siendo unitario.
    const FIXTURE: &str = include_str!("../tests/fixtures/transcript.json");

    #[test]
    fn parses_a_real_assemblyai_response() {
        let words = parse_transcript(FIXTURE).expect("el fixture debe parsear");
        assert_eq!(words.len(), 11);
        assert_eq!(words[0].text, "Cómo");
        assert_eq!((words[0].start_ms, words[0].end_ms), (0, 320));
        assert_eq!(words[10].text, "real.");
        assert_eq!((words[10].start_ms, words[10].end_ms), (3300, 3800));
    }

    #[test]
    fn parser_ignores_unknown_fields() {
        // AssemblyAI agrega campos con el tiempo (`punctuated_word`,
        // `extra_field_the_app_ignores`...). Si el parseo los exigiera, la app
        // se rompería con cada cambio de la API.
        assert!(FIXTURE.contains("extra_field_the_app_ignores"));
        assert!(parse_transcript(FIXTURE).is_ok());
    }

    #[test]
    fn broken_json_fails_with_context() {
        let error = parse_transcript("{ esto no es json").expect_err("debe fallar");
        let message = error.to_string();
        assert!(
            message.contains("JSON de transcripción inválido"),
            "error sin contexto: {message}"
        );
    }

    #[test]
    fn a_transcript_without_words_is_empty_not_an_error() {
        let words = parse_transcript(r#"{"id":"x","status":"completed"}"#).unwrap();
        assert!(words.is_empty());
        let words = parse_transcript(r#"{"words":null}"#).unwrap();
        assert!(words.is_empty());
    }

    #[test]
    fn fixture_words_are_ordered_and_within_bounds() {
        let words = parse_transcript(FIXTURE).unwrap();
        for pair in words.windows(2) {
            assert!(
                pair[0].end_ms <= pair[1].start_ms,
                "palabras desordenadas: {pair:?}"
            );
        }
        assert!(words.iter().all(|word| word.start_ms <= word.end_ms));
    }

    #[tokio::test]
    async fn fixture_transcriber_returns_the_words_without_network() {
        let words = parse_transcript(FIXTURE).unwrap();
        let transcriber = Fixture::new(words.clone());
        let returned = transcriber
            .transcribe(Path::new("/no/existe.mp4"))
            .await
            .expect("un fixture no debe leer el archivo");
        assert_eq!(returned.len(), words.len());
        assert_eq!(returned[3].text, "IA.");
    }

    #[test]
    fn transcriber_is_usable_as_a_boxed_trait_object() {
        // La pipeline guarda `Box<dyn Transcriber>`: si el trait dejara de ser
        // dyn-compatible, esto no compilaría.
        let _boxed: Box<dyn Transcriber> = Box::new(Fixture::default());
    }

    #[test]
    fn api_error_explains_a_bad_key() {
        let message = api_error("la subida del audio", 401, r#"{"error":"Invalid API key"}"#);
        assert!(message.contains("HTTP 401"), "sin código: {message}");
        assert!(
            message.contains("key de AssemblyAI"),
            "sin pista: {message}"
        );
        assert!(
            message.contains("Invalid API key"),
            "sin detalle: {message}"
        );
    }

    #[test]
    fn api_error_explains_no_balance() {
        let message = api_error("el envío a transcripción", 402, "");
        assert!(message.contains("HTTP 402"));
        assert!(message.contains("saldo"), "sin pista de saldo: {message}");
        assert!(message.contains("sin detalle"));
    }

    #[test]
    fn api_error_prefers_the_api_message_over_raw_json() {
        let message = api_error(
            "la consulta del transcript",
            400,
            r#"{"message":"bad audio"}"#,
        );
        assert!(message.contains("bad audio"));
        assert!(
            !message.contains("\"message\""),
            "mostró el JSON crudo: {message}"
        );
    }

    #[test]
    fn api_error_truncates_giant_bodies() {
        let body = "x".repeat(MAX_ERROR_CHARS * 3);
        let message = api_error("la subida del audio", 500, &body);
        assert!(message.ends_with('…'), "no recortó: {message}");
        assert!(
            message.chars().count() < MAX_ERROR_CHARS + 200,
            "quedó demasiado largo: {} chars",
            message.chars().count()
        );
    }

    #[test]
    fn transcript_failure_names_the_transcript_and_the_reason() {
        let resp: TranscriptResponse = serde_json::from_str(
            r#"{"id":"tr_123","status":"error","error":"Audio duration is too short"}"#,
        )
        .unwrap();
        let message = transcript_failure(&resp);
        assert!(message.contains("tr_123"), "sin id: {message}");
        assert!(
            message.contains("Audio duration is too short"),
            "sin motivo: {message}"
        );
    }

    #[test]
    fn transcript_failure_without_reason_says_so() {
        let resp: TranscriptResponse =
            serde_json::from_str(r#"{"id":"tr_1","status":"error"}"#).unwrap();
        assert!(transcript_failure(&resp).contains("no dio un motivo"));
    }

    /// Regresión: `/v2/upload` recibe bytes crudos. Con multipart, AssemblyAI
    /// guardaba el sobre MIME y fallaba con "File type application/octet-stream
    /// (data)". Se usa un servidor local: el test no sale a internet.
    #[tokio::test]
    async fn upload_sends_raw_bytes_as_octet_stream() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];

            let header_end = loop {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break None;
                }
                request.extend_from_slice(&buffer[..read]);
                if let Some(pos) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(pos);
                }
            };
            let Some(header_end) = header_end else {
                return (String::new(), Vec::new());
            };

            let headers = String::from_utf8_lossy(&request[..header_end]).to_string();
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);

            while request.len() < header_end + 4 + length {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            let body = request[header_end + 4..].to_vec();

            let payload = r#"{"upload_url":"https://cdn.example/upload/1"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                payload.len(),
                payload
            );
            stream.write_all(response.as_bytes()).unwrap();
            (headers, body)
        });

        let url = upload_to(
            &client(),
            &format!("http://{addr}"),
            "test-key",
            b"audio-bytes".to_vec(),
        )
        .await
        .expect("la subida debe funcionar");
        assert_eq!(url, "https://cdn.example/upload/1");

        let (headers, body) = server.join().unwrap();
        let headers = headers.to_ascii_lowercase();
        assert!(
            headers.contains("content-type: application/octet-stream"),
            "content-type incorrecto:\n{headers}"
        );
        assert!(!headers.contains("multipart/form-data"), "mandó multipart");
        assert_eq!(body, b"audio-bytes", "el cuerpo no es el audio crudo");
    }
}
