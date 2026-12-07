# any-harness-opencode

A standalone translating proxy for the OpenCode inference API (OpenCode
Models — the Zen/Console lane — and Go). It accepts OAI Responses API requests
and routes them to the correct family-specific upstream endpoint by model
family:

| Family | Model prefixes | Upstream route |
| --- | --- | --- |
| GPT passthrough | `gpt-*`, `o1*`, `o3*`, `grok-*`, `muse-*`, `subq-*`, `tinsel-*` | `{api}/openai/v1/responses` (verbatim) |
| Claude translation | `claude-*`, `minimax-*`, `qwen*` (see exceptions below) | `{api}/anthropic/v1/messages` (Anthropic) |
| Chat translation | `glm-*`, `kimi-*`, `deepseek-*`, `longcat-*`, `mimo-*`, `hy-*`, `beam-*`, `mistral-*`, `iceman-*`, `flint-*`, `nemotron-*`, `seaglass-*`, `minimax-m3.1-*`, `minimax-m4`, `step-5` | `{api}/openai/v1/chat/completions` |

Where `{api}` is `https://opencode.ai/inference` for OpenCode Models and
`https://opencode.ai/inference/go` for Go. Model discovery uses
`{api}/v1/models`.

The upstream base defaults to `https://opencode.ai/inference`; a `/go` path
segment in the base selects the Go endpoint flavor (log prefix and health
JSON). The Go endpoint requires a non-generic `User-Agent` and a stable
`x-opencode-session` header per conversation, so the proxy always sends
`any-harness-opencode/<version>` and one UUIDv4 generated at startup on every
upstream request. Client-supplied auth, session, and `User-Agent` values are
never forwarded; the proxy is the client.

The model family classification mirrors the live catalogs: the OpenCode
Models lane serves `minimax-m3` and `qwen3.8-max` via Chat Completions while
the Go lane serves them via Anthropic Messages, so those two models route by
lane. Models outside every family return `501`.

## Build

```sh
cargo build --release
```

Requires Rust 1.97+. The crate is standalone: it has no dependencies on the
Codex checkout or any Codex crate.

## Run

The launcher `bin/any-harness-opencode` is the recommended entry point. It
requires `OPENCODE_API_KEY` to be present and non-empty in the process
environment, then `exec`s the built binary. A missing or empty key exits
nonzero with `OPENCODE_API_KEY not found`.

```sh
bin/any-harness-opencode [--port PORT] [--server-info FILE] [--http-shutdown] [--upstream-base URL] [--upstream-timeout SECONDS]
```

Direct binary usage accepts the key via `OPENCODE_API_KEY` (env-first,
immediately removed from the process environment after reading) or via stdin:

```sh
OPENCODE_API_KEY=... target/release/any-harness-opencode
cat keyfile | target/release/any-harness-opencode
```

Every upstream request is bounded by `--upstream-timeout` (seconds, default
300). A stalled upstream, or a socket that stops responding, fails with a
clean `502` error response after that bound instead of hanging the proxy; the
error body never contains keys or headers.

Secrets never appear in configuration, docs, logs, or fixtures.

## Run management

`bin/any-harness-opencode-start` and `bin/any-harness-opencode-stop` run the
proxy as a loopback daemon:

```sh
bin/any-harness-opencode-start [PORT] [UPSTREAM_BASE]
bin/any-harness-opencode-stop [PORT]
```

The proxy binds `127.0.0.1` only. The default port is 9099 (deliberately not
llama.cpp's 8080); override it with the first argument or the
`ANY_HARNESS_OPENCODE_PORT` environment variable. The upstream base defaults
to the OpenCode Models (Zen/Console) endpoint `https://opencode.ai/inference`;
pass a second argument to run another lane, for example
`https://opencode.ai/inference/go` for Go (or set
`ANY_HARNESS_OPENCODE_UPSTREAM_BASE`). The lane is derived from the
upstream base path: a `/go` segment selects Go, anything else selects Zen.
Each lane keeps its own PID file and logs under `run/` (which
is gitignored), so the Zen and Go lanes run at the same time on different
ports without colliding:

| Lane | Upstream base | PID file | Logs |
| --- | --- | --- | --- |
| Zen (default) | `https://opencode.ai/inference` | `any-harness-opencode.pid` | `any-harness-opencode.{out,err}.log` |
| Go | `https://opencode.ai/inference/go` | `any-harness-opencode-go.pid` | `any-harness-opencode-go.{out,err}.log` |

- `start` confirms the port is free, launches the launcher with stdout and
  stderr split across two log files, polls `GET /health` until it answers 200
  (bounded by `ANY_HARNESS_OPENCODE_READY_TIMEOUT`, default 30s), and writes
  the lane's PID file only once ready. If the proxy never becomes ready, it
  is terminated by the PID this invocation spawned and no PID file is left
  behind.
- `stop` reads the recorded PID of the lane selected by `PORT` (when given,
  otherwise the Zen lane), verifies its command line is
  `any-harness-opencode` before signalling anything, sends SIGTERM, waits up to
  `ANY_HARNESS_OPENCODE_STOP_GRACE` (default 10s) for graceful exit, then
  escalates to SIGKILL on that same PID only. A stale PID file (PID not
  running, or recycled by an unrelated process) is never signalled.

### Endpoints

- `GET /health` — `{"status":"ok","proxy":"any-harness-opencode-zen","upstream":"..."}`
- `GET /v1/models` — upstream model list translated to the `ModelsResponse`
  shape; only chat-capable models are returned.
- `POST /v1/responses` — routed by model family (passthrough or translation).
  Upstream failures — including the bounded timeout — return `502` with a
  JSON error body; the proxy never hangs on a stalled upstream.
- `GET /shutdown` — terminates the process (only with `--http-shutdown`).
- Anything else — `403`.
- `--server-info FILE` — writes a single-line JSON `{"port":N,"pid":N}` at
  startup (the port is ephemeral unless `--port` is given).

## Vibe configuration

Register the proxy as a local Vibe provider. No API key appears in Vibe's
configuration: `OPENCODE_API_KEY` must be exported before launch, and the proxy
keeps it inside the proxy process only. See
[`any-harness-opencode.toml.example`](any-harness-opencode.toml.example) for the complete
block:

```toml
[[providers]]
name = "opencode"
api_base = "http://127.0.0.1:9099/v1"
api_key_env_var = ""
api_style = "openai-responses"
```

### Local authentication

The loopback listener does **not** authenticate local clients. Any
`Authorization` header or password supplied by the harness is discarded and
replaced upstream with the proxy's real `OPENCODE_API_KEY`. Therefore:

- no local password works;
- any non-empty dummy password/token also works;
- never put the real `OPENCODE_API_KEY` in Vibe's provider config or keychain.

If Vibe's interactive setup insists on a value, use a non-secret dummy such as
`local`. The upstream key still comes only from the process environment. This
model is safe because the proxy binds `127.0.0.1` only; any process on the same machine
can use the listener and consume the account's quota, so do not expose it to a
network.

The proxy implements the OpenAI Responses API (`/v1/responses`) plus model
discovery (`/v1/models`), so `api_style = "openai-responses"` is the correct
style; a chat-completions style (`"openai"`) has no endpoint here. Vibe
discovers the live model catalog through `GET /v1/models`; the
`[[models]]` entries in the example are selectable canonical names. The Zen
lane (default upstream base) serves the OpenCode Models catalog; the Go lane
(`--upstream-base https://opencode.ai/inference/go`) serves Go's catalog,
which includes `step-5`, a model the OpenCode Models lane does not carry.
Each lane needs its own provider entry pointing at its own loopback port; see
[`any-harness-opencode.toml.example`](any-harness-opencode.toml.example) for both blocks.

Automated runs use free Zen models (names ending in `-free`) only. They are
listed by discovery and bounded by the account's free usage limit: in a
non-OpenCode client they return HTTP 429 with `FreeUsageLimitError` once the
limit is reached, until it resets. Paid-tier models exist in the catalog but
are never used for automated runs.

## Provenance

Ported from the historical OpenCode proxy implementation in the Codex proxy
checkout `codex-proxy` at commit
`d0ea77c10dd2252de9665c0fc75d79a3ffce4f3e`:

- `src/routing.rs`, `src/chat_translate_request.rs`, `src/chat_translate_sse.rs`,
  `src/chat_models_translate.rs`, `src/anthropic_translate_request.rs`,
  `src/anthropic_translate_sse.rs`, `src/read_api_key.rs` — ported with
  translation semantics and unit tests preserved.
- `src/models.rs` — minimal model-metadata types ported from
  `codex-rs/proxy-protocol/src/models.rs` (same commit).
- `prompt.md` — base instructions for discovered models, vendored unchanged.
- `tests/boots_and_serves.rs` + `tests/fixtures/chat_models.json` — end-to-end
  oracle, adapted to the standalone crate.

Removed relative to the source: the `codex-process-hardening`/`ctor` startup
hook, the `codex-proxy-protocol` dependency (protocol types, config files,
secret-push channel, protocol server-info fields), the `codex-utils-home-dir`
dependency, and Codex-specific CLI wording. The secret-push protocol
(`POST /protocol/v1/secrets`, boot tokens, pending-state 503s) is not part of
this proxy: the key is read once at startup.
