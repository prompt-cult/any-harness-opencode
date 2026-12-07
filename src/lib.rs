//! `any-harness-opencode` — A translating proxy for the OpenCode inference API
//! (OpenCode Models and Go).
//!
//! Accepts OAI Responses API requests and routes them to the appropriate
//! family-specific upstream root based on model family:
//!
//! - **GPT models** (`gpt-*`, `o1*`, `o3*`, `grok-*`, `muse-*`, `subq-*`,
//!   `tinsel-*`) → passthrough to `{api}/openai/v1/responses`
//! - **Claude models** (`claude-*`, `minimax-*`, `qwen*`, with lane
//!   exceptions) → translate to the Anthropic Messages API at
//!   `{api}/anthropic/v1/messages`
//! - **Chat models** (`glm-*`, `kimi-*`, `deepseek-*`, `longcat-*`,
//!   `mimo-*`, `hy-*`, `beam-*`, `mistral-*`, `iceman-*`, `flint-*`,
//!   `nemotron-*`, `seaglass-*`, `minimax-m3.1-*`, `minimax-m4`,
//!   `step-5`) → translate to the OpenAI-compatible Chat Completions API at
//!   `{api}/openai/v1/chat/completions`
//!
//! Where `{api}` is `https://opencode.ai/inference` for OpenCode Models and
//! `https://opencode.ai/inference/go` for Go. Model discovery uses
//! `{api}/v1/models`.
//!
//! One key (`OPENCODE_API_KEY`, env-first with stdin fallback) serves both
//! lanes: the OpenCode Models base (`https://opencode.ai/inference`) and the
//! Go base (`https://opencode.ai/inference/go`). Which lane is in use is
//! decided by the resolved upstream base path: a `/go` path selects
//! [`ProxyKind::OpencodeGo`] (log prefix and health JSON), anything else
//! selects [`ProxyKind::OpencodeZen`].
//!
//! The Go endpoint requires a non-generic `User-Agent` and a stable
//! `x-opencode-session` header per conversation; this proxy is the client, so
//! it sends `any-harness-opencode/<version>` and one UUIDv4 generated at
//! startup on every upstream request (harmless for Zen).

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use clap::Parser;
use globset::GlobSet;
use globset::GlobSetBuilder;
use reqwest::Url;
use reqwest::blocking::Client;
use reqwest::header::AUTHORIZATION;
use reqwest::header::HOST;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderName;
use reqwest::header::HeaderValue;
use tiny_http::Header;
use tiny_http::Method;
use tiny_http::Request;
use tiny_http::Response;
use tiny_http::Server;
use tiny_http::StatusCode;
use uuid::Uuid;

mod anthropic_translate_request;
mod anthropic_translate_sse;
mod chat_models_translate;
mod chat_translate_request;
mod chat_translate_sse;
mod models;
mod read_api_key;
mod routing;

use read_api_key::read_auth_header;
use routing::ModelFamily;

/// Compiled-in User-Agent; the Go endpoint rejects generic SDK names.
const USER_AGENT: &str = concat!("any-harness-opencode/", env!("CARGO_PKG_VERSION"));

const DEFAULT_UPSTREAM_BASE: &str = "https://opencode.ai/inference";

/// Default per-request upstream timeout in seconds.
const DEFAULT_UPSTREAM_TIMEOUT_SECS: u64 = 300;

/// Which OpenCode endpoint flavor is being served; drives the log prefix and
/// the health JSON "proxy" field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxyKind {
    OpencodeZen,
    OpencodeGo,
}

impl ProxyKind {
    fn as_str(self) -> &'static str {
        match self {
            ProxyKind::OpencodeZen => "any-harness-opencode-zen",
            ProxyKind::OpencodeGo => "any-harness-opencode-go",
        }
    }
}

/// Select the proxy kind from an upstream base URL: the Go endpoint is
/// recognized by a `/go` path segment (e.g. `/inference/go`).
fn kind_for_base(base: &str) -> ProxyKind {
    let path = Url::parse(base)
        .map(|url| url.path().to_string())
        .unwrap_or_default();
    if path.contains("/go") {
        ProxyKind::OpencodeGo
    } else {
        ProxyKind::OpencodeZen
    }
}

/// Classification of an incoming request path, ignoring any query string.
///
/// Clients always append `?client_version=X` to `/v1/models`, so route matching
/// must compare the path only. Matching the raw URL (path + query) is the bug
/// that made model discovery 403.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RouteKind {
    Models,
    Responses,
    Shutdown,
    Health,
    Forbidden,
}

/// Map a raw request URL (path plus optional query) to a [`RouteKind`].
fn classify_route(raw_url: &str) -> RouteKind {
    let path = raw_url.split('?').next().unwrap_or(raw_url);
    match path {
        "/v1/models" | "/models" => RouteKind::Models,
        "/v1/responses" => RouteKind::Responses,
        "/shutdown" => RouteKind::Shutdown,
        "/health" => RouteKind::Health,
        _ => RouteKind::Forbidden,
    }
}

/// CLI arguments for the OpenCode translating proxy.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "any-harness-opencode",
    about = "Translating proxy: OAI Responses API ↔ OpenCode Zen/Go (GPT passthrough + Anthropic + Chat translation)"
)]
pub struct Args {
    /// Port to listen on. If not set, an ephemeral port is used.
    #[arg(long)]
    pub port: Option<u16>,

    /// Path to a JSON file to write startup info (single line). Includes {"port": <u16>}.
    #[arg(long, value_name = "FILE")]
    pub server_info: Option<PathBuf>,

    /// Enable HTTP shutdown endpoint at GET /shutdown.
    #[arg(long)]
    pub http_shutdown: bool,

    /// Base URL of the OpenCode inference API. Compiled-in default:
    /// https://opencode.ai/inference. A `/go` path selects the Go lane.
    /// Responses passthrough goes to `{base}/openai/v1/responses`, Anthropic
    /// translation to `{base}/anthropic/v1/messages`, Chat translation to
    /// `{base}/openai/v1/chat/completions`, model listings to
    /// `{base}/v1/models`.
    #[arg(long)]
    pub upstream_base: Option<String>,

    /// Timeout in seconds for each upstream request. A stalled upstream, or a
    /// socket that stops responding, fails with a clean 502 after this many
    /// seconds instead of hanging the proxy. Default: 300.
    #[arg(long, value_name = "SECONDS", default_value_t = DEFAULT_UPSTREAM_TIMEOUT_SECS)]
    pub upstream_timeout: u64,
}

/// Family-specific upstream roots derived from a base URL (no trailing
/// slash). OpenAI Responses and Chat Completions share the `openai` root;
/// Anthropic Messages and model discovery get their own roots.
struct UpstreamRoots {
    /// `{base}/openai/v1` — Responses and Chat Completions.
    openai: String,
    /// `{base}/anthropic/v1` — Anthropic Messages.
    anthropic: String,
    /// `{base}/v1/models` — model discovery.
    models: String,
}

impl UpstreamRoots {
    fn from_base(base: &str) -> Self {
        Self {
            openai: format!("{base}/openai/v1"),
            anthropic: format!("{base}/anthropic/v1"),
            models: format!("{base}/v1/models"),
        }
    }

    fn responses(&self) -> String {
        format!("{}/responses", self.openai)
    }

    fn chat_completions(&self) -> String {
        format!("{}/chat/completions", self.openai)
    }

    fn messages(&self) -> String {
        format!("{}/messages", self.anthropic)
    }
}

struct ProxyConfig {
    /// Which endpoint flavor is being served; drives the log prefix and the
    /// health JSON "proxy" field.
    kind: ProxyKind,
    /// Base URL (no trailing slash), e.g. "https://opencode.ai/inference"
    upstream_base: String,
    /// Family-specific upstream roots derived from `upstream_base`.
    roots: UpstreamRoots,
    /// Pre-parsed host header value for upstream requests
    host_header: HeaderValue,
    /// Glob exclusions applied to discovered model IDs.
    exclude: GlobSet,
    /// Per-model metadata overrides applied during discovery translation.
    model_overrides: HashMap<String, chat_models_translate::ModelTranslateOverride>,
    /// User-Agent header sent on every upstream request.
    user_agent: HeaderValue,
    /// Stable per-conversation session header generated once at startup.
    session_header: HeaderValue,
}

/// Entry point.
pub fn run_main(args: Args) -> Result<()> {
    // The key is read once at startup (env first, stdin fallback). The env
    // variable is removed from the process environment immediately after
    // reading; missing/empty input is a hard startup error.
    let auth_header = read_auth_header()?;

    // KIND is derived from the upstream base: CLI flag first, then the
    // compiled-in default.
    let kind = args
        .upstream_base
        .as_deref()
        .map(kind_for_base)
        .unwrap_or(ProxyKind::OpencodeZen);

    let upstream_base = args
        .upstream_base
        .clone()
        .unwrap_or_else(|| DEFAULT_UPSTREAM_BASE.to_string());
    let upstream_base = upstream_base.trim_end_matches('/').to_string();
    let parsed = Url::parse(&upstream_base).context("parsing upstream base URL")?;
    let host = match (parsed.host_str(), parsed.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.to_string(),
        _ => return Err(anyhow!("upstream base URL must include a host")),
    };
    let host_header =
        HeaderValue::from_str(&host).context("constructing Host header from upstream URL")?;

    let roots = UpstreamRoots::from_base(&upstream_base);
    let config = Arc::new(ProxyConfig {
        kind,
        upstream_base,
        roots,
        host_header,
        exclude: GlobSetBuilder::new()
            .build()
            .context("building empty globset")?,
        model_overrides: HashMap::new(),
        user_agent: HeaderValue::from_static(USER_AGENT),
        session_header: HeaderValue::from_str(&Uuid::new_v4().to_string())
            .context("constructing session header")?,
    });

    let (listener, bound_addr) = bind_listener(args.port)?;
    if let Some(path) = args.server_info.as_ref() {
        write_server_info(path, bound_addr.port())?;
    }
    let server = Server::from_listener(listener, None)
        .map_err(|err| anyhow!("creating HTTP server: {err}"))?;
    let client = Arc::new(
        Client::builder()
            .timeout(Duration::from_secs(args.upstream_timeout))
            .build()
            .context("building reqwest client")?,
    );

    eprintln!(
        "{} listening on {bound_addr} → {}",
        config.kind.as_str(),
        config.upstream_base
    );

    let http_shutdown = args.http_shutdown;
    for request in server.incoming_requests() {
        let client = client.clone();
        let config = config.clone();
        std::thread::spawn(move || {
            let method = request.method().clone();
            let route = classify_route(request.url());

            if http_shutdown && method == Method::Get && route == RouteKind::Shutdown {
                let _ = request.respond(Response::new_empty(StatusCode(200)));
                std::process::exit(0);
            }

            if method == Method::Get && route == RouteKind::Health {
                let body = serde_json::json!({
                    "status": "ok",
                    "proxy": config.kind.as_str(),
                    "upstream": config.upstream_base,
                });
                let data = serde_json::to_vec(&body).unwrap_or_default();
                let resp = Response::from_data(data)
                    .with_status_code(StatusCode(200))
                    .with_header(
                        Header::from_bytes(b"content-type", b"application/json")
                            .unwrap_or_else(|_| unreachable!()),
                    );
                let _ = request.respond(resp);
                return;
            }

            if let Err(e) = handle_request(&client, auth_header, &config, request) {
                eprintln!("{} error: {e}", config.kind.as_str());
            }
        });
    }

    Err(anyhow!("server stopped unexpectedly"))
}

fn bind_listener(port: Option<u16>) -> Result<(TcpListener, SocketAddr)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port.unwrap_or(0)));
    let listener = TcpListener::bind(addr).with_context(|| format!("failed to bind {addr}"))?;
    let bound = listener.local_addr().context("failed to read local_addr")?;
    Ok((listener, bound))
}

fn write_server_info(path: &Path, port: u16) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let info = serde_json::json!({
        "port": port,
        "pid": std::process::id(),
    });
    fs::write(path, serde_json::to_vec(&info)?)?;
    Ok(())
}

fn handle_request(
    client: &Client,
    auth_header: &'static str,
    config: &ProxyConfig,
    req: Request,
) -> Result<()> {
    let method = req.method().clone();
    let url = req.url().to_string();
    let route = classify_route(&url);
    eprintln!("{}: {method} {url} -> {route:?}", config.kind.as_str());

    // GET /v1/models — translate the upstream model list into the
    // `ModelsResponse` shape for dynamic discovery by the main app.
    if method == Method::Get && route == RouteKind::Models {
        return handle_models_request(client, auth_header, config, req);
    }

    // POST /v1/responses — route by model family.
    if method == Method::Post && route == RouteKind::Responses {
        return handle_responses_request(client, auth_header, config, req);
    }

    eprintln!("{}: 403 forbidden for {method} {url}", config.kind.as_str());
    if let Err(e) = req.respond(Response::new_empty(StatusCode(403))) {
        eprintln!("{}: failed to respond 403: {e}", config.kind.as_str());
    }
    Ok(())
}

/// POST /v1/responses: classify the model family and dispatch to passthrough
/// or translation.
fn handle_responses_request(
    client: &Client,
    auth_header: &'static str,
    config: &ProxyConfig,
    mut req: Request,
) -> Result<()> {
    // Extract forwarding headers before consuming the request body.
    let fwd_headers = build_upstream_headers(auth_header, config, &req);

    // Read request body (consumes the reader — must happen after header
    // extraction).
    let mut body_bytes = Vec::new();
    req.as_reader().read_to_end(&mut body_bytes)?;

    let body: serde_json::Value =
        serde_json::from_slice(&body_bytes).context("parsing request JSON")?;
    let model = body["model"].as_str().unwrap_or("").to_string();
    let is_stream = body["stream"].as_bool().unwrap_or(false);

    let family = routing::classify_model(&model, config.kind);
    eprintln!(
        "{}: model={model} family={family:?} stream={is_stream}",
        config.kind.as_str()
    );

    match family {
        ModelFamily::Gpt => handle_gpt_passthrough(client, config, req, fwd_headers, &body_bytes),
        ModelFamily::Claude => {
            handle_claude_translate(client, auth_header, config, req, &body, &model, is_stream)
        }
        ModelFamily::Chat => handle_chat_translate(
            client,
            auth_header,
            config,
            ChatRequest {
                req,
                body,
                model,
                is_stream,
                verbose_req: None,
            },
        ),
        ModelFamily::Unknown => {
            let err_body = serde_json::json!({
                "error": {
                    "message": format!("{}: no route for model '{model}'", config.kind.as_str()),
                    "type": "proxy_not_implemented",
                }
            });
            let data = serde_json::to_vec(&err_body).unwrap_or_default();
            let resp = Response::from_data(data)
                .with_status_code(StatusCode(501))
                .with_header(
                    Header::from_bytes(b"content-type", b"application/json")
                        .unwrap_or_else(|_| unreachable!()),
                );
            let _ = req.respond(resp);
            Ok(())
        }
    }
}

/// GET /v1/models: fetch `{upstream}/models` and translate the raw list
/// into the `ModelsResponse` shape so the client can deserialize it.
///
/// Only chat-capable models are returned, minus any ID matching the exclusion
/// globs. On any upstream error the original error response is relayed
/// unchanged so the app can log the real cause.
fn handle_models_request(
    client: &Client,
    auth_header: &'static str,
    config: &ProxyConfig,
    req: Request,
) -> Result<()> {
    let upstream_url = config.roots.models.clone();
    eprintln!("{}: fetching upstream {upstream_url}", config.kind.as_str());

    let mut headers = HeaderMap::new();
    apply_identity_headers(&mut headers, auth_header, config);

    let upstream_resp = match client.get(&upstream_url).headers(headers).send() {
        Ok(resp) => resp,
        Err(err) => return relay_upstream_error(req, &err, config.kind),
    };

    eprintln!(
        "{}: upstream responded {}",
        config.kind.as_str(),
        upstream_resp.status()
    );

    // Relay non-200 responses verbatim so the app can log the real cause.
    if upstream_resp.status().as_u16() != 200 {
        return relay_response(req, upstream_resp, config.kind);
    }

    let raw = upstream_resp
        .bytes()
        .context("reading upstream models response")?;
    let translated = chat_models_translate::translate_chat_models(
        &raw,
        &config.exclude,
        &config.model_overrides,
    )
    .context("translating upstream /models to ModelsResponse")?;
    let kept = translated.response.models.len();
    let data = serde_json::to_vec(&translated.response).context("serializing ModelsResponse")?;

    eprintln!(
        "{}: loaded {} models, {} after exclusions",
        config.kind.as_str(),
        translated.chat_loaded,
        kept
    );

    let resp = Response::from_data(data)
        .with_status_code(StatusCode(200))
        .with_header(
            Header::from_bytes(b"content-type", b"application/json")
                .unwrap_or_else(|_| unreachable!()),
        );
    if let Err(e) = req.respond(resp) {
        eprintln!("{}: failed to respond models: {e}", config.kind.as_str());
    }
    Ok(())
}

/// GPT: passthrough to `{upstream}/responses` with the original body bytes.
fn handle_gpt_passthrough(
    client: &Client,
    config: &ProxyConfig,
    req: Request,
    headers: HeaderMap,
    body_bytes: &[u8],
) -> Result<()> {
    let upstream_url = config.roots.responses();

    let upstream_resp = match client
        .post(&upstream_url)
        .headers(headers)
        .body(body_bytes.to_vec())
        .send()
    {
        Ok(resp) => resp,
        Err(err) => return relay_upstream_error(req, &err, config.kind),
    };

    relay_response(req, upstream_resp, config.kind)
}

/// Claude: translate OAI Responses → Anthropic Messages, then translate back.
fn handle_claude_translate(
    client: &Client,
    auth_header: &'static str,
    config: &ProxyConfig,
    req: Request,
    body: &serde_json::Value,
    model: &str,
    is_stream: bool,
) -> Result<()> {
    let upstream_url = config.roots.messages();
    let anthropic_body = anthropic_translate_request::oai_to_anthropic(body);

    // Claude uses x-api-key rather than Bearer for the Anthropic format.
    // Extract just the key from "Bearer <key>".
    let api_key = auth_header.strip_prefix("Bearer ").unwrap_or(auth_header);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_str(api_key).unwrap_or_else(|_| HeaderValue::from_static("")),
    );
    headers.insert(
        HeaderName::from_static("content-type"),
        HeaderValue::from_static("application/json"),
    );
    headers.insert(
        HeaderName::from_static("anthropic-version"),
        HeaderValue::from_static("2023-06-01"),
    );
    headers.insert(HOST, config.host_header.clone());
    apply_identity_headers(&mut headers, auth_header, config);
    if is_stream {
        headers.insert(
            HeaderName::from_static("accept"),
            HeaderValue::from_static("text/event-stream"),
        );
    }

    let upstream_resp = match client
        .post(&upstream_url)
        .headers(headers)
        .json(&anthropic_body)
        .send()
    {
        Ok(resp) => resp,
        Err(err) => return relay_upstream_error(req, &err, config.kind),
    };

    if upstream_resp.status().as_u16() != 200 {
        return relay_response(req, upstream_resp, config.kind);
    }

    if !is_stream {
        // Non-streaming: translate the single JSON response.
        let ant_body: serde_json::Value =
            upstream_resp.json().context("reading Claude response")?;
        let oai_resp = anthropic_translate_request::anthropic_response_to_oai(&ant_body, model);
        let data = serde_json::to_vec(&oai_resp).unwrap_or_default();
        let resp = Response::from_data(data)
            .with_status_code(StatusCode(200))
            .with_header(
                Header::from_bytes(b"content-type", b"application/json")
                    .unwrap_or_else(|_| unreachable!()),
            );
        let _ = req.respond(resp);
        return Ok(());
    }

    // Streaming: translate Anthropic SSE → OAI Responses SSE.
    let translator = anthropic_translate_sse::AnthropicToOaiStream::new(
        model.to_string(),
        upstream_resp,
        config.kind.as_str(),
    );
    let resp = Response::new(
        StatusCode(200),
        vec![
            Header::from_bytes(b"content-type", b"text/event-stream")
                .unwrap_or_else(|_| unreachable!()),
            Header::from_bytes(b"cache-control", b"no-cache").unwrap_or_else(|_| unreachable!()),
            Header::from_bytes(b"x-accel-buffering", b"no").unwrap_or_else(|_| unreachable!()),
        ],
        translator,
        None,
        None,
    );
    let _ = req.respond(resp);
    Ok(())
}

/// A parsed Chat-family request routed to Chat Completions translation.
struct ChatRequest {
    req: Request,
    body: serde_json::Value,
    model: String,
    is_stream: bool,
    verbose_req: Option<u64>,
}

/// Chat: translate OAI Responses → Chat Completions, then translate back.
fn handle_chat_translate(
    client: &Client,
    auth_header: &'static str,
    config: &ProxyConfig,
    chat_req: ChatRequest,
) -> Result<()> {
    let ChatRequest {
        req,
        body,
        model,
        is_stream,
        verbose_req,
    } = chat_req;
    let fwd_headers = build_upstream_headers(auth_header, config, &req);
    let chat_body = chat_translate_request::oai_to_chat(&body);
    let upstream_url = config.roots.chat_completions();

    let upstream_resp = match client
        .post(&upstream_url)
        .headers(fwd_headers)
        .json(&chat_body)
        .send()
    {
        Ok(resp) => resp,
        Err(err) => return relay_upstream_error(req, &err, config.kind),
    };

    if upstream_resp.status().as_u16() != 200 {
        return relay_response(req, upstream_resp, config.kind);
    }

    if !is_stream {
        let chat_json: serde_json::Value = upstream_resp.json().context("reading chat response")?;
        if verbose_req.is_some() {
            let upstream_model = chat_json["model"].as_str().unwrap_or("");
            eprintln!(
                "{}: req#{} upstream_model={upstream_model}",
                config.kind.as_str(),
                verbose_req.unwrap_or(0)
            );
        }
        let oai_resp = chat_translate_request::chat_response_to_oai(&chat_json, &model);
        let data = serde_json::to_vec(&oai_resp).unwrap_or_default();
        let resp = Response::from_data(data)
            .with_status_code(StatusCode(200))
            .with_header(
                Header::from_bytes(b"content-type", b"application/json")
                    .unwrap_or_else(|_| unreachable!()),
            );
        if let Err(e) = req.respond(resp) {
            eprintln!("{}: failed to respond chat: {e}", config.kind.as_str());
        }
        return Ok(());
    }

    // Streaming: translate Chat Completions SSE → OAI Responses SSE.
    let translator = chat_translate_sse::ChatToOaiStream::new(
        model,
        Box::new(upstream_resp),
        verbose_req,
        config.kind.as_str(),
    );
    let resp = Response::new(
        StatusCode(200),
        vec![
            Header::from_bytes(b"content-type", b"text/event-stream")
                .unwrap_or_else(|_| unreachable!()),
            Header::from_bytes(b"cache-control", b"no-cache").unwrap_or_else(|_| unreachable!()),
            Header::from_bytes(b"x-accel-buffering", b"no").unwrap_or_else(|_| unreachable!()),
        ],
        translator,
        None,
        None,
    );
    if let Err(e) = req.respond(resp) {
        eprintln!("{}: failed to respond stream: {e}", config.kind.as_str());
    }
    Ok(())
}

/// Inject the auth, host, and proxy-identity headers (User-Agent and
/// x-opencode-session) required on every upstream request. Client-supplied
/// values of the identity headers are never forwarded — this proxy is the
/// client.
fn apply_identity_headers(
    headers: &mut HeaderMap,
    auth_header: &'static str,
    config: &ProxyConfig,
) {
    let mut auth_value = HeaderValue::from_static(auth_header);
    auth_value.set_sensitive(true);
    headers.insert(AUTHORIZATION, auth_value);
    headers.insert(HOST, config.host_header.clone());
    headers.insert(
        HeaderName::from_static("user-agent"),
        config.user_agent.clone(),
    );
    headers.insert(
        HeaderName::from_static("x-opencode-session"),
        config.session_header.clone(),
    );
}

/// Forwarding headers for translated bodies (chat/completions): all client
/// headers except auth/host and hop-by-hop / body-describing headers that
/// reqwest recalculates for the translated JSON body, plus the identity
/// headers.
fn build_upstream_headers(
    auth_header: &'static str,
    config: &ProxyConfig,
    req: &Request,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for header in req.headers() {
        let name_lower = header.field.as_str().to_ascii_lowercase();
        // Strip auth (replaced below), host (replaced below), and body /
        // transport headers that reqwest recomputes for the translated
        // body sent via `.json()`. Forwarding a stale `content-length` or
        // `content-type` would mismatch the new body and cause truncation
        // or 400s upstream. The identity headers are also stripped — the
        // proxy's own values are injected below.
        if matches!(
            name_lower.as_str(),
            "authorization"
                | "host"
                | "content-length"
                | "content-type"
                | "transfer-encoding"
                | "connection"
                | "user-agent"
                | "x-opencode-session"
        ) {
            continue;
        }
        let Ok(header_name) = HeaderName::from_bytes(name_lower.as_bytes()) else {
            continue;
        };
        if let Ok(value) = HeaderValue::from_bytes(header.value.as_bytes()) {
            headers.append(header_name, value);
        }
    }
    apply_identity_headers(&mut headers, auth_header, config);
    headers
}

/// Relay a reqwest response back through tiny_http (passthrough).
///
/// This reads the entire upstream body into memory before forwarding. That is
/// acceptable for the bounded `/v1/models` list response and upstream error
/// bodies. A 200 GPT-family passthrough streams instead via the caller.
fn relay_response(
    req: Request,
    upstream_resp: reqwest::blocking::Response,
    kind: ProxyKind,
) -> Result<()> {
    let status = upstream_resp.status();
    let mut response_headers = Vec::new();
    for (name, value) in upstream_resp.headers().iter() {
        if matches!(
            name.as_str(),
            "content-length" | "transfer-encoding" | "connection" | "trailer" | "upgrade"
        ) {
            continue;
        }
        if let Ok(h) = Header::from_bytes(name.as_str().as_bytes(), value.as_bytes()) {
            response_headers.push(h);
        }
    }

    let content_length = upstream_resp.content_length().and_then(|len| {
        if len <= usize::MAX as u64 {
            Some(len as usize)
        } else {
            None
        }
    });

    let response = Response::new(
        StatusCode(status.as_u16()),
        response_headers,
        Box::new(upstream_resp) as Box<dyn Read + Send>,
        content_length,
        None,
    );
    if let Err(e) = req.respond(response) {
        eprintln!("{}: failed to relay response: {e}", kind.as_str());
    }
    Ok(())
}

/// Relay a transport-level upstream failure as a bounded 502 JSON error
/// response. Only a coarse, credential-free reason is included, so a timeout
/// (or any other network failure) surfaces as a normal upstream error path
/// without leaking keys or headers.
fn relay_upstream_error(req: Request, err: &reqwest::Error, kind: ProxyKind) -> Result<()> {
    let reason = if err.is_timeout() {
        "upstream request timed out"
    } else {
        "upstream request failed"
    };
    eprintln!("{}: {reason}", kind.as_str());
    let err_body = serde_json::json!({
        "error": {
            "message": format!("{}: {reason}", kind.as_str()),
            "type": "proxy_upstream_error",
        }
    });
    let data = serde_json::to_vec(&err_body).unwrap_or_default();
    let resp = Response::from_data(data)
        .with_status_code(StatusCode(502))
        .with_header(
            Header::from_bytes(b"content-type", b"application/json")
                .unwrap_or_else(|_| unreachable!()),
        );
    let _ = req.respond(resp);
    Ok(())
}

#[cfg(test)]
mod route_tests {
    use super::ProxyKind;
    use super::RouteKind;
    use super::UpstreamRoots;
    use super::bind_listener;
    use super::classify_route;
    use super::kind_for_base;
    use pretty_assertions::assert_eq;

    #[test]
    fn models_route_ignores_query_string() {
        assert_eq!(
            classify_route("/v1/models?client_version=0.121.0"),
            RouteKind::Models
        );
        assert_eq!(classify_route("/v1/models"), RouteKind::Models);
        assert_eq!(classify_route("/models"), RouteKind::Models);
    }

    #[test]
    fn other_routes_classify() {
        assert_eq!(classify_route("/v1/responses"), RouteKind::Responses);
        assert_eq!(classify_route("/health"), RouteKind::Health);
        assert_eq!(classify_route("/shutdown"), RouteKind::Shutdown);
        assert_eq!(classify_route("/nope"), RouteKind::Forbidden);
        assert_eq!(classify_route("/v1/unknown?x=1"), RouteKind::Forbidden);
    }

    #[test]
    fn base_path_selects_kind() {
        assert_eq!(
            kind_for_base("https://opencode.ai/inference"),
            ProxyKind::OpencodeZen
        );
        assert_eq!(
            kind_for_base("https://opencode.ai/inference/go"),
            ProxyKind::OpencodeGo
        );
        assert_eq!(
            kind_for_base("http://127.0.0.1:8080"),
            ProxyKind::OpencodeZen
        );
        assert_eq!(
            kind_for_base("http://127.0.0.1:8080/go"),
            ProxyKind::OpencodeGo
        );
    }

    #[test]
    fn listener_binds_loopback_only() {
        let (listener, addr) = bind_listener(None).expect("bind ephemeral loopback");
        assert_eq!(
            addr.ip(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, 1))
        );
        let bound = listener.local_addr().expect("local_addr");
        assert!(
            bound.ip().is_loopback(),
            "bound address must be loopback: {bound}"
        );
    }

    #[test]
    fn family_roots_derive_from_base() {
        let zen = UpstreamRoots::from_base("https://opencode.ai/inference");
        assert_eq!(
            zen.responses(),
            "https://opencode.ai/inference/openai/v1/responses"
        );
        assert_eq!(
            zen.chat_completions(),
            "https://opencode.ai/inference/openai/v1/chat/completions"
        );
        assert_eq!(
            zen.messages(),
            "https://opencode.ai/inference/anthropic/v1/messages"
        );
        assert_eq!(zen.models, "https://opencode.ai/inference/v1/models");

        let go = UpstreamRoots::from_base("https://opencode.ai/inference/go");
        assert_eq!(
            go.responses(),
            "https://opencode.ai/inference/go/openai/v1/responses"
        );
        assert_eq!(
            go.chat_completions(),
            "https://opencode.ai/inference/go/openai/v1/chat/completions"
        );
        assert_eq!(
            go.messages(),
            "https://opencode.ai/inference/go/anthropic/v1/messages"
        );
        assert_eq!(go.models, "https://opencode.ai/inference/go/v1/models");
    }
}
