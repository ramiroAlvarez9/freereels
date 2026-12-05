//! "Sign in with ChatGPT" (flujo OSS de OpenAI) + Responses API.
//!
//! La app no pide una API key de OpenAI: usa la suscripción de ChatGPT del
//! usuario, como documenta OpenAI para apps open source que corren localmente.
//! El flujo es OAuth 2.0 + PKCE con registro dinámico:
//!
//! 1. Se abre el navegador del sistema en `auth.openai.com` con un `state`,
//!    un `nonce` y un `code_challenge` nuevos.
//! 2. OpenAI redirige a un loopback (`127.0.0.1:<puerto>/auth/callback`) y
//!    devuelve un `code` y el `client_id` emitido para esta instalación.
//! 3. Se canjea el código por tokens (sin client secret) y se validan los
//!    claims del ID token.
//! 4. La sesión (tokens + identidad) se guarda en el keychain del SO.
//! 5. Para inferencia se usa `POST https://api.openai.com/v1/responses` con
//!    `store: false` y `stream: true`.
//!
//! El `ext_agent_host_id` identifica esta máquina y se persiste una sola vez.
//! El `client_id` emitido se reutiliza en los siguientes inicios de sesión.
//!
//! Deuda conocida: no se valida la **firma** del ID token contra el JWKS de
//! OpenAI. Sí se validan emisor, audiencia, expiración y nonce, y el token
//! llega por TLS directo del endpoint de tokens. Queda anotado para el próximo
//! paso de endurecimiento.

use crate::config;
use crate::log;
use crate::model::{Segment, Word};
use crate::select;
use anyhow::{Context, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

/// Nombre que ve el usuario en la pantalla de consentimiento de OpenAI.
pub const APP_NAME: &str = "FreeReels";

const ISSUER: &str = "https://auth.openai.com";
const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
const RESPONSES_URL: &str = "https://api.openai.com/v1/responses";
const MODELS_URL: &str = "https://api.openai.com/v1/models";
const RESOURCE: &str = "https://api.openai.com/v1";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
/// Nombres sugeridos para elegir un candidato a candidato.
fn system_prompt(duration: config::ReelDuration) -> String {
    let range = duration.prompt_range();
    let (min_ms, max_ms) = duration.bounds_ms();
    format!(
        "You are a short-form video editor. You receive a slice of a transcript with ABSOLUTE \
millisecond timestamps (each line starts with start–end). Return ONLY a JSON array (no prose, \
no markdown) of self-contained, engaging segments that would make good vertical clips. Target \
segments of {range} ({min_ms}–{max_ms} ms), respecting sentence boundaries: always use the \
exact start_ms from the beginning of a complete sentence/line and the exact end_ms from the end \
of a complete sentence/line; never interpolate timestamps mid-line or start mid-sentence. Times \
must be inside this slice and non-overlapping. Each item: {{\"start_ms\": number, \"end_ms\": \
number, \"title\": \"3-9 word punchy on-screen hook headline in the transcript language \
(grounded in the segment, reframe rather than repeating opening words verbatim; plain text, no \
quotes, hashtags, or emojis)\", \"reason\": \"one short sentence\"}}."
    )
}

/// Sesión persistida en el keychain. Un registro por `client_id` emitido.
///
/// `Debug` se implementa a mano: `State` y `Message` lo derivan y no queremos
/// que un `{:?}` accidental termine imprimiendo tokens en un log o en la UI.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub email: Option<String>,
    pub subject: String,
    pub client_id: String,
    pub ext_agent_host_id: String,
    pub id_token: String,
    pub access_token: String,
    pub refresh_token: String,
    pub token_type: String,
    pub expires_at_unix: u64,
    pub scopes: Vec<String>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("email", &self.email)
            .field("subject", &self.subject)
            .field("expires_at_unix", &self.expires_at_unix)
            .field("scopes", &self.scopes)
            .field("id_token", &"<redactado>")
            .field("access_token", &"<redactado>")
            .field("refresh_token", &"<redactado>")
            .finish()
    }
}

impl Session {
    pub fn label(&self) -> String {
        self.email.clone().unwrap_or_else(|| {
            let short: String = self.subject.chars().take(8).collect();
            format!("cuenta {short}")
        })
    }

    pub fn has_plan_scope(&self) -> bool {
        self.scopes.iter().any(|scope| scope == PLAN_SCOPE)
    }

    pub fn needs_refresh(&self, now_unix: u64) -> bool {
        // Renovar cinco minutos antes evita quedarse sin token a mitad de una
        // selección larga.
        self.expires_at_unix <= now_unix + 300
    }
}

/// Lo que la UI necesita mostrar (sin exponer tokens).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub label: String,
}

impl Account {
    pub fn from_session(session: &Session) -> Self {
        Self {
            label: session.label(),
        }
    }
}

// ---------------------------------------------------------------------------
// Persistencia
// ---------------------------------------------------------------------------

pub fn load_session() -> Option<Session> {
    let raw = config::get_chatgpt_session().ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_session(session: &Session) -> anyhow::Result<()> {
    let json = serde_json::to_string(session).context("no se pudo serializar la sesión")?;
    crate::log::info(format!("[chatgpt] guardando sesión ({} bytes)", json.len()));
    config::set_chatgpt_session(&json).context("no se pudo guardar la sesión en el keychain")?;
    Ok(())
}

/// `ext_agent_host_id` estable para esta instalación (`urn:uuid:<v4>`).
pub fn host_id() -> String {
    if let Ok(Some(existing)) = config::get_chatgpt_host()
        && !existing.is_empty()
    {
        return existing;
    }
    let id = format!("urn:uuid:{}", uuid_v4());
    // Si falla el keychain, igual se usa el ID en esta corrida; solo se pierde
    // la estabilidad entre reinicios.
    let _ = config::set_chatgpt_host(&id);
    id
}

// ---------------------------------------------------------------------------
// Flujo de autorización
// ---------------------------------------------------------------------------

/// Parámetros de un intento de autorización. Se generan de nuevo en cada uno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthAttempt {
    pub url: String,
    pub state: String,
    pub nonce: String,
    pub verifier: String,
    pub redirect_uri: String,
}

/// Arma la URL de autorización con registro dinámico de cliente.
pub fn build_authorize_url(
    host_id: &str,
    redirect_uri: &str,
    state: &str,
    nonce: &str,
    code_challenge: &str,
    previous: Option<&Session>,
) -> anyhow::Result<String> {
    let mut url = Url::parse(AUTHORIZE_URL).context("URL de autorización inválida")?;
    let mut query = url.query_pairs_mut();
    match previous {
        // Registro dinámico: primera vez de esta instalación.
        None => {
            query
                .append_pair("client_id", "dynamic_agent_client")
                .append_pair("agent_name_hint", APP_NAME);
        }
        // Reconexión: se reusa el client_id emitido y se identifica la cuenta
        // con su ID token previo, como pide la documentación.
        Some(session) => {
            query
                .append_pair("client_id", &session.client_id)
                .append_pair("id_token_hint", &session.id_token);
            if let Some(email) = &session.email {
                query.append_pair("login_hint", email);
            }
        }
    }
    query
        .append_pair("ext_agent_host_id", host_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", SCOPES)
        .append_pair("resource", RESOURCE)
        .append_pair("state", state)
        .append_pair("nonce", nonce)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", code_challenge);
    drop(query);
    Ok(url.to_string())
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn random_urlsafe(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    // getrandom solo falla si el SO no tiene una fuente de entropía: es un
    // entorno roto, no algo que la app pueda manejar mejor que un panic.
    getrandom::getrandom(&mut buffer).expect("sin entropía del sistema");
    URL_SAFE_NO_PAD.encode(buffer)
}

fn uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).expect("sin entropía del sistema");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Callback del loopback ya parseado.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub client_id: Option<String>,
    pub error: Option<String>,
}

pub fn parse_callback(url: &str) -> anyhow::Result<Callback> {
    let url = Url::parse(url).context("callback inválido")?;
    let mut callback = Callback::default();
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => callback.code = Some(value.into_owned()),
            "state" => callback.state = Some(value.into_owned()),
            "client_id" => callback.client_id = Some(value.into_owned()),
            "error" => callback.error = Some(value.into_owned()),
            _ => {}
        }
    }
    Ok(callback)
}

/// Inicia sesión con el navegador y devuelve la sesión ya guardada.
pub async fn sign_in() -> anyhow::Result<Session> {
    let host = host_id();
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).context("no se pudo abrir el puerto de callback")?;
    let port = listener
        .local_addr()
        .context("no se pudo leer el puerto de callback")?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");
    let verifier = random_urlsafe(32);
    let challenge = pkce_challenge(&verifier);
    let state = random_urlsafe(24);
    let nonce = random_urlsafe(24);
    let previous = load_session();
    let url = build_authorize_url(
        &host,
        &redirect_uri,
        &state,
        &nonce,
        &challenge,
        previous.as_ref(),
    )?;

    open_in_browser(&url).context("no se pudo abrir el navegador")?;

    let expected_state = state.clone();
    let callback =
        tokio::task::spawn_blocking(move || wait_for_callback(listener, &expected_state))
            .await
            .context("la espera del callback se cortó")??;
    crate::log::info("[chatgpt] callback recibido del navegador");

    if let Some(error) = callback.error {
        bail!("autorización rechazada o cancelada: {error}");
    }
    let code = callback
        .code
        .context("OpenAI no devolvió un código de autorización")?;
    // En una reconexión el callback puede omitir el client_id: se reusa el de
    // la sesión guardada. Si emite uno distinto, se rechaza para no mezclar
    // registros de cuentas.
    let client_id = callback
        .client_id
        .or_else(|| previous.as_ref().map(|session| session.client_id.clone()))
        .context("el callback no incluyó el client_id emitido (registro incompleto)")?;
    if client_id == "dynamic_agent_client" {
        bail!("OpenAI no emitió un client_id para esta instalación");
    }
    if let Some(previous) = &previous
        && previous.client_id != client_id
    {
        bail!("OpenAI devolvió un client_id distinto al registrado para esta cuenta");
    }

    crate::log::info("[chatgpt] canjeando el código por tokens…");
    let tokens = exchange_code(&client_id, &code, &verifier, &redirect_uri).await?;
    crate::log::info("[chatgpt] tokens recibidos");
    let id_token = tokens
        .id_token
        .clone()
        .context("la respuesta de tokens no incluyó id_token")?;
    let claims = decode_claims(&id_token)?;
    validate_claims(&claims, &client_id, &nonce, now_unix())?;

    let scopes: Vec<String> = tokens
        .scope
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let session = Session {
        email: claims.email.clone(),
        subject: claims.sub.clone(),
        client_id,
        ext_agent_host_id: host,
        id_token,
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        token_type: tokens.token_type,
        expires_at_unix: now_unix() + tokens.expires_in.unwrap_or(3600),
        scopes,
    };
    if !session.has_plan_scope() {
        bail!("la cuenta no autorizó el uso del plan de ChatGPT (falta {PLAN_SCOPE})");
    }
    save_session(&session)?;
    Ok(session)
}

fn wait_for_callback(listener: TcpListener, expected_state: &str) -> anyhow::Result<Callback> {
    // Sin timeout, cancelar el login en el navegador deja la UI esperando para
    // siempre. Cinco minutos alcanzan para cualquier login humano.
    listener
        .set_nonblocking(true)
        .context("no se pudo configurar el listener")?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let (mut stream, _) = loop {
        match listener.accept() {
            Ok(connection) => break connection,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    bail!("no llegó la autorización de ChatGPT (timeout de 5 minutos)");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error).context("no llegó la redirección del navegador"),
        }
    };
    stream
        .set_nonblocking(false)
        .context("no se pudo configurar el socket del callback")?;
    let mut reader = BufReader::new(stream.try_clone().context("no se pudo leer el callback")?);
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .context("callback vacío")?;
    let target = request_line
        .split_whitespace()
        .nth(1)
        .context("callback sin ruta")?;
    let callback = parse_callback(&format!("http://127.0.0.1{target}"))?;
    if callback.state.as_deref() != Some(expected_state) {
        bail!("state inválido en el callback (posible CSRF)");
    }

    let message = if callback.error.is_some() {
        "No se autorizó el acceso. Podés cerrar esta ventana y volver a FreeReels."
    } else {
        "Listo. Podés cerrar esta ventana y volver a FreeReels."
    };
    let body = format!(
        "<!doctype html><html lang=\"es\"><meta charset=\"utf-8\">\
         <title>FreeReels</title><body style=\"font-family:sans-serif;padding:40px\">\
         <h2>FreeReels</h2><p>{message}</p></body></html>"
    );
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    Ok(callback)
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    id_token: Option<String>,
    token_type: String,
    expires_in: Option<u64>,
    scope: Option<String>,
}

async fn exchange_code(
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> anyhow::Result<TokenResponse> {
    let response = http_client(30)
        .post(TOKEN_URL)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
            ("resource", RESOURCE),
        ])
        .send()
        .await
        .context("no se pudo canjear el código de autorización")?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("OpenAI rechazó el código de autorización ({status}): {body}");
    }
    serde_json::from_str(&body).context("respuesta de tokens inválida")
}

// ---------------------------------------------------------------------------
// Claims del ID token
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub iss: String,
    pub aud: serde_json::Value,
    pub exp: u64,
    pub nonce: Option<String>,
    pub email: Option<String>,
}

pub fn decode_claims(id_token: &str) -> anyhow::Result<Claims> {
    let payload = id_token
        .split('.')
        .nth(1)
        .context("el ID token no tiene payload")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .context("el payload del ID token no es base64url")?;
    serde_json::from_slice(&bytes).context("el payload del ID token no es JSON válido")
}

pub fn validate_claims(
    claims: &Claims,
    client_id: &str,
    expected_nonce: &str,
    now_unix: u64,
) -> anyhow::Result<()> {
    if claims.iss != ISSUER {
        bail!("emisor inesperado en el ID token: {}", claims.iss);
    }
    let audience_ok = match &claims.aud {
        serde_json::Value::String(value) => value == client_id,
        serde_json::Value::Array(values) => values.iter().any(|v| v.as_str() == Some(client_id)),
        _ => false,
    };
    if !audience_ok {
        bail!("la audiencia del ID token no coincide con el client_id emitido");
    }
    if claims.exp <= now_unix {
        bail!("el ID token ya venció");
    }
    if claims.nonce.as_deref() != Some(expected_nonce) {
        bail!("nonce inválido en el ID token");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Refresh
// ---------------------------------------------------------------------------

async fn refresh(session: &mut Session) -> anyhow::Result<()> {
    let response = http_client(30)
        .post(TOKEN_URL)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", session.client_id.as_str()),
            ("refresh_token", session.refresh_token.as_str()),
            ("resource", RESOURCE),
        ])
        .send()
        .await
        .context("no se pudo renovar la sesión de ChatGPT")?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("OpenAI rechazó la renovación de sesión ({status}): {body}");
    }
    let tokens: TokenResponse = serde_json::from_str(&body).context("refresh inválido")?;
    session.access_token = tokens.access_token;
    session.refresh_token = tokens.refresh_token;
    if let Some(id_token) = tokens.id_token {
        session.id_token = id_token;
    }
    session.expires_at_unix = now_unix() + tokens.expires_in.unwrap_or(3600);
    if let Some(scope) = tokens.scope {
        session.scopes = scope.split_whitespace().map(str::to_string).collect();
    }
    save_session(session)?;
    Ok(())
}

/// Token de acceso válido, renovando si está por vencer.
pub async fn access_token(session: &mut Session) -> anyhow::Result<String> {
    if session.needs_refresh(now_unix()) {
        refresh(session).await?;
    }
    Ok(session.access_token.clone())
}

// ---------------------------------------------------------------------------
// Modelos e inferencia
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Model {
    pub slug: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    models: Vec<Model>,
}

/// Elige el modelo de punta disponible en la cuenta.
///
/// Prefiere la familia **sol** (el modelo tope actual) y, dentro de ella, la
/// versión más nueva que exponga el catálogo. Si la cuenta no tiene `sol`, usa
/// el primer modelo visible en el orden del servidor.
pub fn pick_model(models: &[Model]) -> Option<String> {
    let visible: Vec<&Model> = models
        .iter()
        .filter(|model| model.visibility.as_deref() != Some("hidden"))
        .collect();
    visible
        .iter()
        .filter(|model| is_top_model(&model.slug))
        .max_by_key(|model| version(&model.slug))
        .or_else(|| visible.first())
        .map(|model| model.slug.clone())
}

/// ¿El slug pertenece a la familia sol? (`gpt-6.2-sol`, `gpt-7-sol`, ...).
fn is_top_model(slug: &str) -> bool {
    slug.split(['-', '.', '_', ':'])
        .any(|part| part.eq_ignore_ascii_case("sol"))
}

/// `(mayor, menor)` a partir del primer token numérico del slug.
fn version(slug: &str) -> (u64, u64) {
    slug.split('-')
        .find_map(|token| {
            let mut parts = token.split('.');
            let major = parts.next()?.parse::<u64>().ok()?;
            let minor = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
            Some((major, minor))
        })
        .unwrap_or((0, 0))
}

fn http_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(timeout_secs))
        .http1_only()
        .build()
        .expect("failed to build ChatGPT http client")
}

pub async fn list_models(token: &str) -> anyhow::Result<Vec<Model>> {
    let response = http_client(30)
        .get(MODELS_URL)
        .bearer_auth(token)
        .send()
        .await
        .context("no se pudo listar los modelos de ChatGPT")?
        .error_for_status()
        .context("OpenAI rechazó el listado de modelos")?;
    let body: ModelsResponse = response
        .json()
        .await
        .context("catálogo de modelos inválido")?;
    Ok(body.models)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

async fn responses_text(
    token: &str,
    model: &str,
    system: &str,
    user: &str,
) -> anyhow::Result<String> {
    let body = serde_json::json!({
        "model": model,
        "instructions": system,
        "input": [{"role": "user", "content": user}],
        "store": false,
        "stream": true
    });
    let response = http_client(120)
        .post(RESPONSES_URL)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .context("no se pudo llamar a la Responses API")?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("la Responses API devolvió {status}: {body}");
    }
    parse_sse_output(&body)
}

/// Concatena los deltas de texto del stream SSE y exige `response.completed`.
pub fn parse_sse_output(body: &str) -> anyhow::Result<String> {
    let mut text = String::new();
    let mut completed = false;
    for line in body.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let event: serde_json::Value =
            serde_json::from_str(data).with_context(|| format!("evento SSE inválido: {data}"))?;
        match event["type"].as_str() {
            Some("response.output_text.delta") => {
                text.push_str(event["delta"].as_str().unwrap_or(""));
            }
            Some("response.completed") => completed = true,
            Some("response.failed") => {
                let code = event["response"]["error"]["code"]
                    .as_str()
                    .unwrap_or("unknown_error");
                bail!("ChatGPT falló la inferencia: {code}");
            }
            Some("response.incomplete") => {
                bail!("ChatGPT marcó la respuesta como incompleta");
            }
            _ => {}
        }
    }
    if !completed {
        bail!("el stream de ChatGPT terminó sin response.completed");
    }
    Ok(text)
}

/// Pide candidatos a ChatGPT repartiendo el transcript en slices.
///
/// Una transcripción de 2 h no entra cómoda en un solo request, y además el
/// modelo solo "vería" el principio. Se manda cada slice con sus tiempos
/// absolutos y se juntan los resultados.
pub struct Suggested {
    /// Modelo que eligió el catálogo (se muestra y queda en `job.json`).
    pub model: String,
    pub candidates: Vec<Segment>,
}

pub async fn suggest_candidates(
    session: &mut Session,
    words: &[Word],
    max: usize,
    duration: config::ReelDuration,
) -> anyhow::Result<Suggested> {
    let token = access_token(session).await?;
    let models = list_models(&token).await?;
    let model = pick_model(&models).context("la cuenta no expone modelos utilizables")?;

    let system = system_prompt(duration);
    let chunks = select::chunk_transcript(words, 12_000);
    let per_chunk = ((max as f64 / chunks.len().max(1) as f64).ceil() as usize).clamp(1, 6);
    log::info(format!(
        "[chatgpt] modelo={model}, {} slice(s), hasta {per_chunk} segmentos/slice",
        chunks.len()
    ));
    let mut candidates: Vec<Segment> = Vec::new();
    let mut failures = 0usize;
    let mut last_error = None;

    for (idx, chunk) in chunks.iter().enumerate() {
        log::info(format!(
            "[chatgpt] consultando slice {}/{} ({}–{} ms)…",
            idx + 1,
            chunks.len(),
            chunk.start_ms,
            chunk.end_ms
        ));
        let user = format!(
            "Slice: {}–{} ms. Return at most {} segments ({}) from THIS slice only.\n\n{}",
            chunk.start_ms,
            chunk.end_ms,
            per_chunk,
            duration.prompt_range(),
            chunk.text
        );
        match responses_text(&token, &model, &system, &user).await {
            Ok(raw) => match select::parse_segments(&raw) {
                Ok(mut segments) => candidates.append(&mut segments),
                Err(error) => {
                    log::warn(format!(
                        "[chatgpt] slice {}/{} devolvió JSON inválido: {error:#}",
                        idx + 1,
                        chunks.len()
                    ));
                    failures += 1;
                    last_error = Some(error);
                }
            },
            Err(error) => {
                log::warn(format!(
                    "[chatgpt] slice {}/{} falló: {error:#}",
                    idx + 1,
                    chunks.len()
                ));
                failures += 1;
                last_error = Some(error);
            }
        }
    }

    let end_ms = select::transcript_end_ms(words);
    let candidates = select::snap_segments_to_words(candidates, words);
    let candidates = select::sanitize_segments(candidates, end_ms, max);
    if candidates.is_empty() {
        return Err(last_error
            .unwrap_or_else(|| anyhow::anyhow!("ChatGPT no devolvió segmentos utilizables")));
    }
    if failures > 0 {
        log::warn(format!(
            "[chatgpt] {failures}/{} slices no devolvieron candidatos válidos",
            chunks.len()
        ));
    }
    Ok(Suggested { model, candidates })
}

// ---------------------------------------------------------------------------
// Navegador del sistema
// ---------------------------------------------------------------------------

fn open_in_browser(url: &str) -> std::io::Result<()> {
    let mut command = browser_command(url);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| std::io::Error::other(error.to_string()))
}

#[cfg(target_os = "macos")]
fn browser_command(url: &str) -> std::process::Command {
    let mut command = std::process::Command::new("open");
    command.arg(url);
    command
}

#[cfg(target_os = "windows")]
fn browser_command(url: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    // `cmd /C start "" <url>` parte la URL en cada `&` no entrecomillado (bug
    // real con `client_id=...&redirect_uri=...`). `rundll32` pasa la URL entera
    // sin pasar por el parser de `cmd.exe`.
    let mut command = std::process::Command::new("rundll32.exe");
    command.args(["url.dll,FileProtocolHandler", url]);
    command.creation_flags(0x0800_0000);
    command
}

#[cfg(all(unix, not(target_os = "macos")))]
fn browser_command(url: &str) -> std::process::Command {
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_vector() {
        // RFC 7636, Apéndice B.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_carries_every_required_parameter() {
        let url = build_authorize_url(
            "urn:uuid:test",
            "http://127.0.0.1:1455/auth/callback",
            "STATE",
            "NONCE",
            "CHALLENGE",
            None,
        )
        .unwrap();
        let parsed = Url::parse(&url).unwrap();
        let query: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(query.get("client_id").unwrap(), "dynamic_agent_client");
        assert_eq!(query.get("agent_name_hint").unwrap(), APP_NAME);
        assert_eq!(query.get("ext_agent_host_id").unwrap(), "urn:uuid:test");
        assert_eq!(query.get("state").unwrap(), "STATE");
        assert_eq!(query.get("nonce").unwrap(), "NONCE");
        assert_eq!(query.get("code_challenge").unwrap(), "CHALLENGE");
        assert_eq!(query.get("code_challenge_method").unwrap(), "S256");
        assert_eq!(query.get("response_type").unwrap(), "code");
        assert_eq!(query.get("resource").unwrap(), RESOURCE);
        assert_eq!(
            query.get("redirect_uri").unwrap(),
            "http://127.0.0.1:1455/auth/callback"
        );
        assert!(query.get("scope").unwrap().contains(PLAN_SCOPE));
    }

    #[test]
    fn reauthorization_reuses_the_issued_client_and_id_token() {
        let previous = Session {
            email: Some("ana@example.com".into()),
            subject: "sub".into(),
            client_id: "oaiapp_previo".into(),
            ext_agent_host_id: "urn:uuid:x".into(),
            id_token: "id-previo".into(),
            access_token: "a".into(),
            refresh_token: "r".into(),
            token_type: "Bearer".into(),
            expires_at_unix: 0,
            scopes: vec![],
        };
        let url = build_authorize_url(
            "urn:uuid:test",
            "http://127.0.0.1:1455/auth/callback",
            "STATE",
            "NONCE",
            "CHALLENGE",
            Some(&previous),
        )
        .unwrap();
        let parsed = Url::parse(&url).unwrap();
        let query: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(query.get("client_id").unwrap(), "oaiapp_previo");
        assert_eq!(query.get("id_token_hint").unwrap(), "id-previo");
        assert_eq!(query.get("login_hint").unwrap(), "ana@example.com");
        assert!(
            !query.contains_key("agent_name_hint"),
            "solo va en el registro inicial"
        );
    }

    #[test]
    fn callback_parses_code_state_and_issued_client_id() {
        let callback = parse_callback(
            "http://127.0.0.1:1234/auth/callback?code=abc&state=s1&client_id=oaiapp_123&scope=openid",
        )
        .unwrap();
        assert_eq!(callback.code.as_deref(), Some("abc"));
        assert_eq!(callback.state.as_deref(), Some("s1"));
        assert_eq!(callback.client_id.as_deref(), Some("oaiapp_123"));
        assert!(callback.error.is_none());
    }

    #[test]
    fn callback_parses_denied_authorization() {
        let callback =
            parse_callback("http://127.0.0.1:1/auth/callback?error=access_denied&state=s1")
                .unwrap();
        assert_eq!(callback.error.as_deref(), Some("access_denied"));
        assert!(callback.code.is_none());
    }

    fn fake_jwt(claims: &serde_json::Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
        format!("{header}.{payload}.firma-no-verificada")
    }

    fn claims(nonce: &str) -> serde_json::Value {
        serde_json::json!({
            "sub": "sub_123",
            "iss": ISSUER,
            "aud": "oaiapp_123",
            "exp": now_unix() + 3600,
            "nonce": nonce,
            "email": "ana@example.com"
        })
    }

    #[test]
    fn decodes_and_validates_an_id_token() {
        let token = fake_jwt(&claims("n1"));
        let parsed = decode_claims(&token).unwrap();
        assert_eq!(parsed.email.as_deref(), Some("ana@example.com"));
        validate_claims(&parsed, "oaiapp_123", "n1", now_unix()).unwrap();
    }

    #[test]
    fn rejects_wrong_nonce_audience_issuer_or_expiry() {
        let parsed = decode_claims(&fake_jwt(&claims("n1"))).unwrap();
        assert!(validate_claims(&parsed, "oaiapp_123", "otro", now_unix()).is_err());
        assert!(validate_claims(&parsed, "otro-client", "n1", now_unix()).is_err());
        assert!(validate_claims(&parsed, "oaiapp_123", "n1", now_unix() + 7200).is_err());

        let mut wrong_issuer = claims("n1");
        wrong_issuer["iss"] = serde_json::json!("https://evil.example");
        let parsed = decode_claims(&fake_jwt(&wrong_issuer)).unwrap();
        assert!(validate_claims(&parsed, "oaiapp_123", "n1", now_unix()).is_err());
    }

    #[test]
    fn audience_may_be_an_array() {
        let mut value = claims("n1");
        value["aud"] = serde_json::json!(["oaiapp_123", "otra"]);
        let parsed = decode_claims(&fake_jwt(&value)).unwrap();
        validate_claims(&parsed, "oaiapp_123", "n1", now_unix()).unwrap();
    }

    #[test]
    fn session_knows_when_to_refresh() {
        let session = Session {
            email: None,
            subject: "sub".into(),
            client_id: "oaiapp_1".into(),
            ext_agent_host_id: "urn:uuid:x".into(),
            id_token: "i".into(),
            access_token: "a".into(),
            refresh_token: "r".into(),
            token_type: "Bearer".into(),
            expires_at_unix: 1_000,
            scopes: vec![PLAN_SCOPE.into()],
        };
        assert!(session.needs_refresh(800));
        assert!(!session.needs_refresh(600));
        assert!(session.has_plan_scope());
        assert_eq!(session.label(), "cuenta sub");
    }

    #[test]
    fn model_picker_prefers_the_sol_family_over_cheaper_models() {
        let models = vec![
            Model {
                slug: "gpt-5-mini".into(),
                display_name: None,
                visibility: Some("list".into()),
            },
            Model {
                slug: "gpt-6.1-sol".into(),
                display_name: None,
                visibility: Some("list".into()),
            },
            Model {
                slug: "gpt-6.2-sol".into(),
                display_name: None,
                visibility: Some("list".into()),
            },
            Model {
                slug: "gpt-sol-hidden".into(),
                display_name: None,
                visibility: Some("hidden".into()),
            },
        ];
        // Entre varios sol elige la versión mayor, sin depender del orden.
        assert_eq!(pick_model(&models).as_deref(), Some("gpt-6.2-sol"));
    }

    #[test]
    fn model_picker_falls_back_to_the_first_visible_model() {
        let models = vec![
            Model {
                slug: "gpt-5-mini".into(),
                display_name: None,
                visibility: Some("list".into()),
            },
            Model {
                slug: "otro".into(),
                display_name: None,
                visibility: Some("hidden".into()),
            },
        ];
        assert_eq!(pick_model(&models).as_deref(), Some("gpt-5-mini"));
        assert_eq!(pick_model(&[]), None);
    }

    #[test]
    fn sse_stream_concatenates_deltas_until_completed() {
        let body = "\
event: response.output_text.delta
data: {\"type\":\"response.output_text.delta\",\"delta\":\"[{\\\"start_ms\\\": 0\"}

event: response.output_text.delta
data:{\"type\":\"response.output_text.delta\",\"delta\":\", \\\"end_ms\\\": 1000}]\"}

event: response.completed
data: {\"type\":\"response.completed\",\"response\":{}}

";
        let text = parse_sse_output(body).unwrap();
        assert_eq!(text, "[{\"start_ms\": 0, \"end_ms\": 1000}]");
    }

    #[test]
    fn sse_stream_without_completed_is_an_error() {
        let body = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hola\"}\n";
        assert!(parse_sse_output(body).is_err());
    }

    #[test]
    fn sse_failure_surfaces_the_usage_limit_code() {
        let body = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\"}}}\n";
        let error = parse_sse_output(body).unwrap_err().to_string();
        assert!(error.contains("subscription_sharing_usage_limit_exceeded"));
    }

    #[test]
    fn uuid_v4_has_the_expected_shape() {
        let id = uuid_v4();
        assert_eq!(id.len(), 36);
        assert_eq!(
            id.split('-').map(str::len).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12]
        );
        assert_eq!(&id[14..15], "4");
        assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"));
    }

    #[test]
    fn account_never_exposes_the_tokens() {
        let session = Session {
            email: Some("ana@example.com".into()),
            subject: "sub".into(),
            client_id: "oaiapp_1".into(),
            ext_agent_host_id: "urn:uuid:x".into(),
            id_token: "secret-id".into(),
            access_token: "secret-access".into(),
            refresh_token: "secret-refresh".into(),
            token_type: "Bearer".into(),
            expires_at_unix: 0,
            scopes: vec![],
        };
        let account = Account::from_session(&session);
        assert_eq!(account.label, "ana@example.com");
        assert!(!format!("{account:?}").contains("secret"));
    }
}
