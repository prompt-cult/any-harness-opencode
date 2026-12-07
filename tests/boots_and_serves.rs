//! End-to-end breakage oracle for any-harness-opencode.
//!
//! Boots the real `any-harness-opencode` binary against a local mock upstream
//! and drives every externally visible behaviour: health, GPT passthrough
//! (byte-for-byte), Claude Anthropic translation, Chat Completions translation
//! (stream + non-stream), model discovery, the Go-endpoint identity headers
//! (User-Agent + x-opencode-session), auth injection, route guarding, and
//! clean shutdown.

use std::io::prelude::*;
use std::net::TcpListener;
use std::net::TcpStream;
use std::process;
use std::process::Child;
use std::sync::Arc;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use std::time::Instant;

const KEY: &str = "opencode-test-key-456";
const AUTH: &str = "Bearer opencode-test-key-456";

/// Bytes the mock returns for a GPT-family request at {base}/responses.
/// The proxy must pass these through verbatim.
const GPT_PASSTHROUGH_SSE: &str = concat!(
    "event: response.output_text.delta\n",
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n",
    "\n",
    "event: response.completed\n",
    "data: {\"type\":\"response.completed\"}\n",
    "\n",
);

/// Anthropic Messages SSE served at {base}/messages for Claude-family models;
/// the proxy must translate this into OAI Responses SSE.
const CLAUDE_SSE: &str = concat!(
    "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"role\":\"assistant\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_stop\",\"index\":0}\n",
    "\n",
    "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"input_tokens\":3,\"output_tokens\":2}}\n",
    "\n",
    "data: {\"type\":\"message_stop\"}\n",
    "\n",
);

/// Chat Completions SSE served at {base}/chat/completions for Chat-family
/// models when the translated request has `stream:true`.
const CHAT_SSE: &str = concat!(
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"1 2 3\"}}]}\n",
    "\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],",
    "\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5,\"total_tokens\":15}}\n",
    "\n",
    "data: [DONE]\n",
    "\n",
);

/// Reasoning-model streaming fixture (captured live from zai-glm-5-3):
/// thinking block deltas first, then a final mixed block list with the text.
const CHAT_SSE_BLOCKS: &str = concat!(
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":[",
    "{\"type\":\"thinking\",\"thinking\":[{\"type\":\"text\",\"text\":\"The user is asking\"}],\"closed\":true}]}}]}\n",
    "\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":[",
    "{\"type\":\"thinking\",\"thinking\":[{\"type\":\"text\",\"text\":\" what to reply\"}],\"closed\":true}]}}]}\n",
    "\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":[",
    "{\"type\":\"thinking\",\"thinking\":[{\"type\":\"text\",\"text\":\"…\"}],\"closed\":true},",
    "{\"type\":\"text\",\"text\":\"pong zai-glm-5-3\"}]}}]}\n",
    "\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],",
    "\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5,\"total_tokens\":15}}\n",
    "\n",
    "data: [DONE]\n",
    "\n",
);

/// Chat Completions JSON for non-streaming Chat-family requests.
const CHAT_JSON: &str = r#"{
  "id": "chatcmpl-1",
  "model": "glm-5.3-flash",
  "choices": [{"index": 0, "message": {"role": "assistant", "content": "PROXY OK"}, "finish_reason": "stop"}],
  "usage": {"prompt_tokens": 7, "completion_tokens": 3, "total_tokens": 10}
}"#;

/// Upstream /models payload; `chat-embed` is not chat-capable and must be
/// filtered out by discovery translation.
const MODELS_FIXTURE: &str = r#"{
  "object": "list",
  "data": [
    {"id": "zai-glm-5-2", "object": "model",
     "capabilities": {"completion_chat": true, "function_calling": true},
     "max_context_length": 131072},
    {"id": "chat-medium-latest", "object": "model", "capabilities": {"completion_chat": true}},
    {"id": "chat-embed", "object": "model", "capabilities": {"completion_chat": false}}
  ]
}"#;

/// Go-lane /models payload: carries `step-5` (Chat) and an embedding entry
/// that must be filtered out. The Zen fixture above omits `step-5`, so Go
/// discovery is the lane that must surface it.
const GO_MODELS_FIXTURE: &str = r#"{
  "object": "list",
  "data": [
    {"id": "zai-glm-5-2", "type": "chat", "limit": {"context": 131072}},
    {"id": "step-5", "type": "chat", "limit": {"context": 200000}},
    {"id": "bge-m3", "type": "embedding"}
  ]
}"#;

/// Anthropic Messages JSON for non-streaming Claude-family requests.
const CLAUDE_JSON: &str = r#"{
  "id": "msg_1",
  "type": "message",
  "role": "assistant",
  "model": "claude-sonnet-4",
  "content": [
    {"type": "text", "text": "hello from claude"},
    {"type": "tool_use", "id": "toolu_01", "name": "shell", "input": {"command": "ls"}}
  ],
  "stop_reason": "end_turn",
  "usage": {"input_tokens": 12, "output_tokens": 7}
}"#;

/// Anthropic Messages SSE for a streaming tool_use block with split
/// input_json_delta chunks; the proxy must translate this into OAI
/// function_call events.
const CLAUDE_TOOL_USE_SSE: &str = concat!(
    "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_2\",\"role\":\"assistant\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_09\",\"name\":\"shell\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"command\\\":\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"ls\\\"}\"}}\n",
    "\n",
    "data: {\"type\":\"content_block_stop\",\"index\":0}\n",
    "\n",
    "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"input_tokens\":4,\"output_tokens\":9}}\n",
    "\n",
    "data: {\"type\":\"message_stop\"}\n",
    "\n",
);

#[derive(Debug, Clone)]
struct RecordedRequest {
    url: String,
    authorization: Option<String>,
    user_agent: Option<String>,
    session: Option<String>,
    body: String,
}

fn recordings() -> Arc<Mutex<Vec<RecordedRequest>>> {
    Arc::new(Mutex::new(Vec::new()))
}

/// A mock OpenCode upstream. Every request must carry the expected
/// Authorization header (or x-api-key for the Anthropic route) or it gets a
/// 401 — this proves the proxy injects the piped key. Requests are recorded so
/// tests can assert on the identity headers the proxy must add.
struct MockUpstream {
    port: u16,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

fn start_mock() -> MockUpstream {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("mock bind");
    let requests = recordings();
    let thread_requests = requests.clone();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut request in tiny_http::Server::from_listener(listener, None)
            .unwrap()
            .incoming_requests()
        {
            let method = request.method().clone();
            let url = request.url().to_string();
            let mut body = String::new();
            let _ = request.as_reader().read_to_string(&mut body);

            let header_value = |name: &str| -> Option<String> {
                request
                    .headers()
                    .iter()
                    .find(|h| h.field.as_str() == name)
                    .map(|h| h.value.as_str().to_string())
            };
            let auth = header_value("authorization");
            let api_key = header_value("x-api-key");
            let user_agent = header_value("user-agent");
            let session = header_value("x-opencode-session");

            let authed = auth.as_deref() == Some(AUTH) || api_key.as_deref() == Some(KEY);
            if !authed {
                let _ = request.respond(
                    tiny_http::Response::from_string("unauthorized").with_status_code(401),
                );
                continue;
            }

            thread_requests.lock().unwrap().push(RecordedRequest {
                url: url.clone(),
                authorization: auth,
                user_agent,
                session,
                body: body.clone(),
            });

            let go_models_path = url.starts_with("/go/v1/models");
            let models_path = url.starts_with("/v1/models") || go_models_path;
            let chat_path = url.starts_with("/openai/v1/chat/completions")
                || url.starts_with("/go/openai/v1/chat/completions");
            let responses_path = url.starts_with("/openai/v1/responses")
                || url.starts_with("/go/openai/v1/responses");
            let messages_path = url.starts_with("/anthropic/v1/messages")
                || url.starts_with("/go/anthropic/v1/messages");

            let (status, content_type, payload) = if method == tiny_http::Method::Get && models_path
            {
                if go_models_path {
                    (200, "application/json", GO_MODELS_FIXTURE.to_string())
                } else {
                    (200, "application/json", MODELS_FIXTURE.to_string())
                }
            } else if method == tiny_http::Method::Post && chat_path {
                if body.contains("kimi-k2") {
                    (200, "text/event-stream", CHAT_SSE_BLOCKS.to_string())
                } else if body.contains("\"stream\":true") {
                    (200, "text/event-stream", CHAT_SSE.to_string())
                } else {
                    (200, "application/json", CHAT_JSON.to_string())
                }
            } else if method == tiny_http::Method::Post && responses_path {
                (200, "text/event-stream", GPT_PASSTHROUGH_SSE.to_string())
            } else if method == tiny_http::Method::Post && messages_path {
                if body.contains("\"stream\":true") {
                    if body.contains("claude-tool-use") {
                        (200, "text/event-stream", CLAUDE_TOOL_USE_SSE.to_string())
                    } else {
                        (200, "text/event-stream", CLAUDE_SSE.to_string())
                    }
                } else {
                    (200, "application/json", CLAUDE_JSON.to_string())
                }
            } else {
                (404, "text/plain", "unknown upstream route".to_string())
            };

            let mut resp = tiny_http::Response::from_string(payload).with_status_code(status);
            if let Ok(ct) = tiny_http::Header::from_bytes(&b"content-type"[..], content_type) {
                resp.add_header(ct);
            }
            let _ = request.respond(resp);
        }
    });
    MockUpstream { port, requests }
}

/// A mock upstream that accepts TCP connections and never responds —
/// simulating a hung upstream / stalled socket.
struct StalledUpstream {
    port: u16,
}

fn start_stalled_upstream() -> StalledUpstream {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("stalled bind");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            // Hold every connection open without reading or answering.
            held.push(stream);
        }
    });
    StalledUpstream { port }
}

struct Proxy {
    child: Option<Child>,
    port: u16,
    tmp: std::path::PathBuf,
    info_path: std::path::PathBuf,
    /// Absent unless stderr capture was requested.
    stderr_path: std::path::PathBuf,
}

/// Boot the real proxy binary with the key on stdin and an ephemeral port,
/// wait up to 30s for /health. `base_suffix` (e.g. "/go") is appended to
/// the mock upstream base to exercise a specific lane. When
/// `capture_stderr` is set, proxy stderr is captured into a file in the
/// temp dir (exposed via [`Proxy::stderr_path`]); otherwise it is discarded.
fn spawn_proxy_with_args(
    upstream_port: u16,
    base_suffix: &str,
    capture_stderr: bool,
    extra_args: &[String],
) -> Proxy {
    let tmp = std::env::temp_dir().join(format!(
        "opencode-e2e-{}-{}-{}",
        process::id(),
        upstream_port,
        base_suffix.trim_start_matches('/')
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let info = tmp.join("server.json");

    let stderr_path = tmp.join("proxy.err");
    let stderr_cfg = if capture_stderr {
        process::Stdio::from(std::fs::File::create(&stderr_path).unwrap())
    } else {
        process::Stdio::null()
    };

    let mut cmd = process::Command::new(env!("CARGO_BIN_EXE_any-harness-opencode"));
    cmd.args([
        "--http-shutdown",
        "--server-info",
        info.to_str().unwrap(),
        "--upstream-base",
        &format!("http://127.0.0.1:{upstream_port}{base_suffix}"),
    ]);
    for arg in extra_args {
        cmd.arg(arg);
    }
    let mut child = cmd
        .env_remove("OPENCODE_API_KEY")
        .stdin(process::Stdio::piped())
        .stdout(process::Stdio::null())
        .stderr(stderr_cfg)
        .spawn()
        .expect("spawn proxy");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(KEY.as_bytes())
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(30);
    let port = loop {
        if let Ok(text) = std::fs::read_to_string(&info) {
            let port = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v["port"].as_u64())
                .map(|p| p as u16)
                .unwrap_or(0);
            if port != 0 {
                break port;
            }
        }
        if Instant::now() >= deadline {
            panic!("proxy did not publish server-info within 30s");
        }
        thread::sleep(Duration::from_millis(100));
    };

    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match http(&format!("http://127.0.0.1:{port}/health"), "GET", None, "") {
            Ok((200, _)) => break,
            _ if Instant::now() >= deadline => panic!("proxy never became healthy"),
            _ => thread::sleep(Duration::from_millis(100)),
        }
    }
    let stderr_path = if capture_stderr {
        stderr_path
    } else {
        std::path::PathBuf::new()
    };
    Proxy {
        child: Some(child),
        port,
        info_path: info,
        tmp,
        stderr_path,
    }
}

fn spawn_proxy(upstream_port: u16, base_suffix: &str, capture_stderr: bool) -> Proxy {
    spawn_proxy_with_args(upstream_port, base_suffix, capture_stderr, &[])
}

fn spawn_proxy_with_timeout(upstream_port: u16, timeout_secs: u64) -> Proxy {
    let extra = ["--upstream-timeout".to_string(), format!("{timeout_secs}")];
    spawn_proxy_with_args(upstream_port, "", false, &extra)
}

fn boot_proxy_with_base(upstream_port: u16, base_suffix: &str) -> Proxy {
    spawn_proxy(upstream_port, base_suffix, false)
}

fn boot_proxy(upstream_port: u16) -> Proxy {
    boot_proxy_with_base(upstream_port, "")
}

fn boot_proxy_capture_stderr(upstream_port: u16) -> Proxy {
    spawn_proxy(upstream_port, "", true)
}

impl Drop for Proxy {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// Minimal std-only HTTP client. Requests `Connection: close` and reads to
/// EOF so streaming bodies work without any extra dependency. `extra_headers`
/// is appended verbatim (each entry must already end with `\r\n`).
fn http(
    url: &str,
    method: &str,
    body: Option<&str>,
    extra_headers: &str,
) -> Result<(u16, String), String> {
    let rest = url.strip_prefix("http://").unwrap_or(url);
    let (host_port, path) = match rest.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{p}")),
        None => (rest.to_string(), "/".to_string()),
    };
    let mut stream = TcpStream::connect(&host_port).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(30))).ok();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n");
    req.push_str(extra_headers);
    match body {
        Some(b) => {
            req.push_str(&format!(
                "content-type: application/json\r\ncontent-length: {}\r\n\r\n",
                b.len()
            ));
            stream.write_all(req.as_bytes()).ok();
            stream.write_all(b.as_bytes()).ok();
        }
        None => {
            req.push_str("\r\n");
            stream.write_all(req.as_bytes()).ok();
        }
    }
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("read: {e}"))?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let status: u16 = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "no status line".to_string())?;
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    Ok((status, body))
}

#[test]
fn server_info_reports_port_and_pid() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let text = std::fs::read_to_string(&proxy.info_path).expect("server-info file must exist");
    let info: serde_json::Value = serde_json::from_str(&text).expect("server-info must parse");
    assert_eq!(info["port"], proxy.port);
    assert!(info["pid"].as_u64().expect("pid is a number") > 0);
}

#[test]
fn health_reports_upstream_and_kind() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/health", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200);
    assert!(body.contains("\"status\":\"ok\""), "body: {body}");
    assert!(
        body.contains("\"proxy\":\"any-harness-opencode-zen\""),
        "body: {body}"
    );
    assert!(
        body.contains(&format!("http://127.0.0.1:{}", mock.port)),
        "body: {body}"
    );
}

#[test]
fn gpt_passthrough_streams_verbatim() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let body = r#"{"model":"gpt-5.6-luna","stream":true,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(body),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    // Passthrough: the mock's exact SSE bytes must emerge unchanged.
    assert!(
        body.contains("event: response.output_text.delta"),
        "body: {body}"
    );
    assert!(body.contains("\"delta\":\"hi\""), "body: {body}");
    assert!(body.contains("event: response.completed"), "body: {body}");
}

#[test]
fn claude_translate_streams_to_oai_sse() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let body = r#"{"model":"claude-sonnet-4","stream":true,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(body),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("event: response.created"), "body: {body}");
    assert!(
        body.contains("event: response.output_text.delta"),
        "body: {body}"
    );
    assert!(
        body.contains("\"delta\":\"hello\""),
        "translated text missing: {body}"
    );
    assert!(body.contains("event: response.completed"), "body: {body}");
}

#[test]
fn nonstream_chat_translates_responses_api() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let req = r#"{"model":"glm-5.3-flash","stream":false,"input":[{"type":"message","role":"user","content":"say OK"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("\"status\":\"completed\""), "body: {body}");
    assert!(body.contains("PROXY OK"), "body: {body}");
    assert!(
        body.contains("\"input_tokens\":7"),
        "usage translation lost: {body}"
    );
    assert!(
        body.contains("\"output_tokens\":3"),
        "usage translation lost: {body}"
    );

    let recorded = mock.requests.lock().unwrap().clone();
    let chat_req = recorded
        .iter()
        .find(|r| r.url.starts_with("/openai/v1/chat/completions"))
        .expect("chat upstream request recorded");
    assert_eq!(chat_req.authorization.as_deref(), Some(AUTH));
    assert_eq!(
        chat_req.user_agent.as_deref(),
        Some(concat!("any-harness-opencode/", env!("CARGO_PKG_VERSION")))
    );
    let session = chat_req.session.as_deref().expect("session header sent");
    let uuid = uuid::Uuid::parse_str(session).expect("session is a UUID");
    assert_eq!(uuid.get_version_num(), 4, "session must be UUIDv4");
    // The translated body must have reached the mock as Chat Completions.
    assert!(chat_req.body.contains("\"model\":\"glm-5.3-flash\""));
    assert!(chat_req.body.contains("\"messages\""));
}

#[test]
fn stream_chat_emits_full_sse_sequence() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let req = r#"{"model":"glm-5.3-flash","stream":true,"input":[{"type":"message","role":"user","content":"count"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("event: response.created"), "body: {body}");
    assert!(body.contains("event: response.in_progress"), "body: {body}");
    assert!(
        body.contains("event: response.output_item.added"),
        "body: {body}"
    );
    assert!(
        body.contains("event: response.output_text.delta"),
        "body: {body}"
    );
    assert!(body.contains("\"delta\":\"1 2 3\""), "delta lost: {body}");
    assert!(
        body.contains("event: response.output_item.done"),
        "body: {body}"
    );
    assert!(body.contains("event: response.completed"), "body: {body}");
    assert!(!body.contains("\"status\":\"incomplete\""), "body: {body}");
    assert!(body.contains("\"status\":\"completed\""), "body: {body}");
}

#[test]
fn stream_reasoning_blocks_surface_text_through_proxied_sse() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    // kimi-k2 routes to the Chat family; the block-list SSE shape was
    // captured live from Mistral's zai-glm-5-3.
    let req = r#"{"model":"kimi-k2","stream":true,"input":[{"type":"message","role":"user","content":"ping"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(
        body.contains("event: response.reasoning_text.delta"),
        "reasoning deltas missing: {body}"
    );
    assert!(
        body.contains("\"delta\":\"The user is asking\""),
        "body: {body}"
    );
    assert!(
        body.contains("event: response.output_text.delta"),
        "body: {body}"
    );
    assert!(
        body.contains("\"delta\":\"pong zai-glm-5-3\""),
        "block text not surfaced: {body}"
    );
    assert!(
        body.contains("event: response.output_item.done"),
        "body: {body}"
    );
    assert!(
        body.contains("\"type\":\"reasoning\""),
        "reasoning item missing: {body}"
    );
    assert!(body.contains("event: response.completed"), "body: {body}");
    assert!(body.contains("\"status\":\"completed\""), "body: {body}");
}

#[test]
fn proxy_identity_headers_override_client_versions() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let req = r#"{"model":"glm-5.3-flash","stream":false,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "user-agent: hostile-generic-sdk/9\r\nx-opencode-session: client-forged-session\r\n",
    )
    .unwrap();
    assert_eq!(status, 200);

    let recorded = mock.requests.lock().unwrap().clone();
    let chat_req = recorded
        .iter()
        .find(|r| r.url.starts_with("/openai/v1/chat/completions"))
        .expect("chat upstream request recorded");
    assert_eq!(
        chat_req.user_agent.as_deref(),
        Some(concat!("any-harness-opencode/", env!("CARGO_PKG_VERSION"))),
        "client UA must be overridden: {chat_req:?}"
    );
    let session = chat_req.session.as_deref().expect("session header sent");
    uuid::Uuid::parse_str(session).expect("proxy session must be a UUID, not the forged value");
}

#[test]
fn session_header_is_stable_across_requests() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let req = r#"{"model":"glm-5.3-flash","stream":false,"input":[{"type":"message","role":"user","content":"a"}]}"#;
    let (status, _) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "",
    )
    .unwrap();
    assert_eq!(status, 200);
    let (status, _) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "",
    )
    .unwrap();
    assert_eq!(status, 200);

    let recorded = mock.requests.lock().unwrap().clone();
    let sessions: Vec<Option<String>> = recorded
        .iter()
        .filter(|r| r.url.starts_with("/openai/v1/chat/completions"))
        .map(|r| r.session.clone())
        .collect();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0], sessions[1], "session id must be stable");
}

#[test]
fn models_with_query_translate_to_codex_shape() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    // The query is not optional: the models client always appends it, and
    // exact-match routing that ignores the query historically 403'd here.
    let (status, body) = http(
        &format!(
            "http://127.0.0.1:{}/v1/models?client_version=0.121.0",
            proxy.port
        ),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(
        body.contains("\"models\":[{"),
        "missing ModelsResponse array: {body}"
    );
    assert!(body.contains("\"slug\":\"zai-glm-5-2\""), "body: {body}");
    assert!(body.contains("\"context_window\":131072"), "body: {body}");
    // Non-chat models must be filtered out of the list.
    assert!(!body.contains("chat-embed"), "embed model leaked: {body}");
    // No config-file exclusions exist in this proxy, so chat models remain.
    assert!(body.contains("chat-medium-latest"), "body: {body}");

    let recorded = mock.requests.lock().unwrap().clone();
    let models_req = recorded
        .iter()
        .find(|r| r.url.contains("/v1/models"))
        .expect("models upstream request recorded");
    assert_eq!(models_req.authorization.as_deref(), Some(AUTH));
    assert!(models_req.user_agent.is_some());
    assert!(models_req.session.is_some());
}

#[test]
fn unknown_route_is_403() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/nope", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 403);
}

#[test]
fn shutdown_endpoint_terminates_process() {
    let mock = start_mock();
    let mut proxy = boot_proxy(mock.port);
    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/shutdown", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200);
    let mut child = proxy.child.take().expect("child");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(code) => {
                assert!(code.success(), "exit status: {code:?}");
                break;
            }
            None => {
                if Instant::now() >= deadline {
                    panic!("proxy did not exit after /shutdown within 30s");
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    drop(proxy);
}

#[test]
fn go_lane_routes_to_go_roots_and_injects_identity_headers() {
    let mock = start_mock();
    let proxy = boot_proxy_with_base(mock.port, "/go");

    let (status, body) = http(
        &format!("http://127.0.0.1:{}/health", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200);
    assert!(
        body.contains("\"proxy\":\"any-harness-opencode-go\""),
        "body: {body}"
    );

    // Chat routing must hit the Go chat-completions root, with the proxy's
    // identity headers overriding forged client values.
    let req = r#"{"model":"glm-5.3-flash","stream":false,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "user-agent: hostile-generic-sdk/9\r\nx-opencode-session: client-forged-session\r\n",
    )
    .unwrap();
    assert_eq!(status, 200);

    let recorded = mock.requests.lock().unwrap().clone();
    let chat_req = recorded
        .iter()
        .find(|r| r.url.starts_with("/go/openai/v1/chat/completions"))
        .expect("go chat upstream request recorded");
    assert_eq!(chat_req.authorization.as_deref(), Some(AUTH));
    assert_eq!(
        chat_req.user_agent.as_deref(),
        Some(concat!("any-harness-opencode/", env!("CARGO_PKG_VERSION"))),
        "client UA must be overridden: {chat_req:?}"
    );
    let session = chat_req.session.as_deref().expect("session header sent");
    assert_eq!(
        uuid::Uuid::parse_str(session)
            .expect("session is a UUID")
            .get_version_num(),
        4,
        "proxy session must be a UUID, not the forged value"
    );
    assert!(chat_req.body.contains("\"model\":\"glm-5.3-flash\""));

    // Model discovery must hit the Go models root.
    let (status, body) = http(
        &format!(
            "http://127.0.0.1:{}/v1/models?client_version=0.121.0",
            proxy.port
        ),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    let recorded = mock.requests.lock().unwrap().clone();
    assert!(
        recorded.iter().any(|r| r.url.starts_with("/go/v1/models")),
        "go models upstream request recorded: {recorded:?}"
    );
}

#[test]
fn step_5_routes_to_chat_completions_on_both_lanes() {
    // Step 5 is carried in the Go provider/model list; verify routing lands on
    // the Chat Completions root of each lane without invoking the model.
    for suffix in ["", "/go"] {
        let mock = start_mock();
        let proxy = boot_proxy_with_base(mock.port, suffix);
        let req = r#"{"model":"step-5","stream":false,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
        let (status, _body) = http(
            &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
            "POST",
            Some(req),
            "",
        )
        .unwrap();
        assert_eq!(status, 200);

        let recorded = mock.requests.lock().unwrap().clone();
        let expected_prefix = if suffix.is_empty() {
            "/openai/v1/chat/completions"
        } else {
            "/go/openai/v1/chat/completions"
        };
        assert!(
            recorded.iter().any(|r| r.url.starts_with(expected_prefix)),
            "step-5 upstream request missing {expected_prefix}: {recorded:?}"
        );
    }
}

#[test]
fn client_authorization_never_reaches_upstream() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);

    // The mock answers 401 whenever Authorization does not match the piped
    // key, so a leaked forged header would surface here as a 401.
    let req = r#"{"model":"glm-5.3-flash","stream":false,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "authorization: Bearer forged-client-key\r\n",
    )
    .unwrap();
    assert_eq!(status, 200);

    let (status, _body) = http(
        &format!(
            "http://127.0.0.1:{}/v1/models?client_version=0.121.0",
            proxy.port
        ),
        "GET",
        None,
        "authorization: Bearer forged-client-key\r\n",
    )
    .unwrap();
    assert_eq!(status, 200);

    let recorded = mock.requests.lock().unwrap().clone();
    assert!(
        !recorded.is_empty(),
        "upstream requests must have been recorded"
    );
    for r in recorded.iter() {
        assert_ne!(
            r.authorization.as_deref(),
            Some("Bearer forged-client-key"),
            "forged client Authorization reached upstream: {r:?}"
        );
    }
}

#[test]
fn wrong_method_on_known_route_is_403() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);

    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/v1/models", proxy.port),
        "POST",
        Some("{}"),
        "",
    )
    .unwrap();
    assert_eq!(status, 403);

    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 403);

    let (status, _body) = http(
        &format!("http://127.0.0.1:{}/health", proxy.port),
        "POST",
        Some("{}"),
        "",
    )
    .unwrap();
    assert_eq!(status, 403);
}

#[test]
fn proxy_outputs_never_leak_the_api_key() {
    let mock = start_mock();
    let proxy = boot_proxy_capture_stderr(mock.port);

    // Health output.
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/health", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200);
    assert!(!body.contains(KEY), "key leaked into health body: {body}");
    assert!(
        !body.contains(AUTH),
        "auth header leaked into health body: {body}"
    );

    // Server-info file.
    let info = std::fs::read_to_string(&proxy.info_path).unwrap();
    assert!(!info.contains(KEY), "key leaked into server-info: {info}");
    assert!(
        !info.contains(AUTH),
        "auth header leaked into server-info: {info}"
    );

    // Error body for an unrouted model.
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(r#"{"model":"gemini-pro","input":[]}"#),
        "",
    )
    .unwrap();
    assert_eq!(status, 501);
    assert!(!body.contains(KEY), "key leaked into 501 body: {body}");
    assert!(
        !body.contains(AUTH),
        "auth header leaked into 501 body: {body}"
    );

    // Logs (stderr capture).
    let stderr = std::fs::read_to_string(&proxy.stderr_path).unwrap();
    assert!(
        !stderr.contains(KEY),
        "key leaked into proxy stderr: {stderr}"
    );
    assert!(
        !stderr.contains(AUTH),
        "auth header leaked into proxy stderr: {stderr}"
    );
}

#[test]
fn binary_exits_nonzero_without_a_key() {
    let tmp = std::env::temp_dir().join(format!("opencode-nokey-{}", process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let run = |extra_env: &[(&str, &str)], name: &str| -> String {
        let err_path = tmp.join(format!("{name}.err"));
        let mut cmd = process::Command::new(env!("CARGO_BIN_EXE_any-harness-opencode"));
        cmd.arg("--port").arg("0");
        cmd.env_remove("OPENCODE_API_KEY");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.stdin(process::Stdio::null())
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::from(
                std::fs::File::create(&err_path).unwrap(),
            ));
        let status = cmd.status().expect("spawn binary");
        assert!(!status.success(), "{name}: expected nonzero exit");
        std::fs::read_to_string(&err_path).unwrap()
    };

    let err = run(&[], "no-env-no-stdin");
    assert!(err.contains("must be provided"), "stderr: {err}");

    let err = run(&[("OPENCODE_API_KEY", "")], "empty-env");
    assert!(err.contains("must be provided"), "stderr: {err}");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn claude_nonstream_translates_to_oai_json() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let body = r#"{"model":"claude-sonnet-4","stream":false,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(body),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("\"status\":\"completed\""), "body: {body}");
    assert!(body.contains("hello from claude"), "body: {body}");
    assert!(body.contains("\"type\":\"function_call\""), "body: {body}");
    assert!(body.contains("\"name\":\"shell\""), "body: {body}");
    assert!(
        body.contains("\"arguments\":\"{\\\"command\\\":\\\"ls\\\"}\""),
        "tool call args missing: {body}"
    );
    assert!(body.contains("\"input_tokens\":12"), "body: {body}");
    assert!(body.contains("\"output_tokens\":7"), "body: {body}");
}

#[test]
fn claude_stream_tool_use_translates_to_function_call_events() {
    let mock = start_mock();
    let proxy = boot_proxy(mock.port);
    let body = r#"{"model":"claude-tool-use","stream":true,"input":[{"type":"message","role":"user","content":"ls"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(body),
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(body.contains("event: response.created"), "body: {body}");
    assert!(
        body.contains("event: response.output_item.added"),
        "body: {body}"
    );
    assert!(body.contains("\"type\":\"function_call\""), "body: {body}");
    assert!(body.contains("\"name\":\"shell\""), "body: {body}");
    assert!(
        body.contains("event: response.function_call_arguments.delta"),
        "body: {body}"
    );
    assert!(
        body.contains("\"delta\":\"{\\\"command\\\":\""),
        "first json delta missing: {body}"
    );
    assert!(
        body.contains("event: response.function_call_arguments.done"),
        "body: {body}"
    );
    assert!(
        body.contains("event: response.output_item.done"),
        "body: {body}"
    );
    assert!(body.contains("event: response.completed"), "body: {body}");
    assert!(body.contains("\"status\":\"completed\""), "body: {body}");
    assert!(
        body.contains("\"arguments\":\"{\\\"command\\\":\\\"ls\\\"}\""),
        "accumulated args missing: {body}"
    );
}

#[test]
fn go_models_list_includes_step_5() {
    let mock = start_mock();
    let proxy = boot_proxy_with_base(mock.port, "/go");
    let (status, body) = http(
        &format!(
            "http://127.0.0.1:{}/v1/models?client_version=0.121.0",
            proxy.port
        ),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200, "body: {body}");
    assert!(
        body.contains("\"slug\":\"step-5\""),
        "Go model list must surface step-5: {body}"
    );
    assert!(body.contains("\"slug\":\"zai-glm-5-2\""), "body: {body}");
    assert!(!body.contains("bge-m3"), "embedding leaked: {body}");

    let recorded = mock.requests.lock().unwrap().clone();
    assert!(
        recorded.iter().any(|r| r.url.starts_with("/go/v1/models")),
        "go models upstream request recorded: {recorded:?}"
    );
}

#[test]
fn stalled_upstream_times_out_with_clean_error() {
    let stale = start_stalled_upstream();
    let proxy = spawn_proxy_with_timeout(stale.port, 2);

    let started = Instant::now();
    let req = r#"{"model":"gpt-5.6-luna","stream":true,"input":[{"type":"message","role":"user","content":"hi"}]}"#;
    let (status, body) = http(
        &format!("http://127.0.0.1:{}/v1/responses", proxy.port),
        "POST",
        Some(req),
        "",
    )
    .expect("proxy must answer, not hang");
    let elapsed = started.elapsed();

    assert_eq!(status, 502, "expected clean 502, got {status}: {body}");
    assert!(
        body.contains("upstream request timed out"),
        "error body must name the timeout: {body}"
    );
    assert!(!body.contains(KEY), "key leaked into error body: {body}");
    assert!(
        !body.contains(AUTH),
        "auth header leaked into error body: {body}"
    );
    assert!(
        elapsed < Duration::from_secs(15),
        "proxy took too long to bound the stall: {elapsed:?}"
    );

    // The proxy must still be alive after the timeout.
    let (status, _) = http(
        &format!("http://127.0.0.1:{}/health", proxy.port),
        "GET",
        None,
        "",
    )
    .unwrap();
    assert_eq!(status, 200);
}

#[test]
fn launcher_missing_key_and_secret_safety() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/scripts/test_launcher.sh"
    );
    let status = process::Command::new("sh")
        .arg(script)
        .env("PROXY_BIN", env!("CARGO_BIN_EXE_any-harness-opencode"))
        .status()
        .expect("run launcher test script");
    assert!(status.success(), "launcher test script failed");
}

#[test]
fn daemon_pid_logs_health_loopback_never_leak_key() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/scripts/test_daemon_safety.sh"
    );
    let status = process::Command::new("sh")
        .arg(script)
        .env("PROXY_BIN", env!("CARGO_BIN_EXE_any-harness-opencode"))
        .status()
        .expect("run daemon safety test script");
    assert!(status.success(), "daemon safety test script failed");
}

#[test]
fn dual_lane_daemons_run_independently() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/scripts/test_dual_lanes.sh"
    );
    let status = process::Command::new("sh")
        .arg(script)
        .env("PROXY_BIN", env!("CARGO_BIN_EXE_any-harness-opencode"))
        .status()
        .expect("run dual lane test script");
    assert!(status.success(), "dual lane test script failed");
}
