# any-harness-opencode

Operator guide for the local OpenCode translating proxy. It accepts OpenAI
Responses API requests on a loopback port and routes them to the upstream
OpenCode inference API, so Vibe can use OpenCode Models (Zen/Console) and Go
models through a local provider. The detailed translation contract and model
family routing live in [`README.md`](../README.md).

## Lanes

The proxy serves two upstream lanes, selected by the upstream base path:

| Lane | Upstream base | Default port | Health proxy field |
| --- | --- | --- | --- |
| Zen (OpenCode Models) | `https://opencode.ai/inference` | 9099 | `any-harness-opencode-zen` |
| Go | `https://opencode.ai/inference/go` | 9109 (example) | `any-harness-opencode-go` |

A `/go` segment in the upstream base selects the Go lane; anything else
selects Zen. Each lane runs concurrently on its own port with its own PID
file and logs.

## Build

Requires Rust 1.97+. The crate is standalone — it has no dependencies on the
Codex checkout.

```sh
cargo build --release
```

The binary lands at `target/release/any-harness-opencode`.

## Run

The launcher `bin/any-harness-opencode` is the recommended entry
point. It requires `OPENCODE_API_KEY` to be present and non-empty in the process
environment, then `exec`s the built binary (release first, debug as a fallback).
A missing or empty key exits nonzero with `OPENCODE_API_KEY not found`. The key
never appears in Vibe configuration, docs, logs, or fixtures.

```sh
bin/any-harness-opencode [--port PORT] [--server-info FILE] [--http-shutdown] [--upstream-base URL] [--upstream-timeout SECONDS]
```

Direct binary usage accepts the key via `OPENCODE_API_KEY` (env-first,
immediately removed from the process environment after reading) or via stdin.

The proxy binds `127.0.0.1` only. Every upstream request is bounded by
`--upstream-timeout` (seconds, default 300); a stalled upstream fails with a
clean `502` response instead of hanging the proxy, and error bodies never
contain keys or headers.

## Run management (daemon)

`bin/any-harness-opencode-start` and `bin/any-harness-opencode-stop` run the
proxy as a loopback daemon:

```sh
bin/any-harness-opencode-start [PORT] [UPSTREAM_BASE]
bin/any-harness-opencode-stop [PORT]
```

| Setting | Variable | Default |
| --- | --- | --- |
| Port | `ANY_HARNESS_OPENCODE_PORT` | 9099 |
| Upstream base | `ANY_HARNESS_OPENCODE_UPSTREAM_BASE` | `https://opencode.ai/inference` |
| Ready timeout | `ANY_HARNESS_OPENCODE_READY_TIMEOUT` | 30s |
| Stop grace | `ANY_HARNESS_OPENCODE_STOP_GRACE` | 10s |

Runtime state lives under `run/` (gitignored), one set per
lane:

| Lane | PID file | Logs |
| --- | --- | --- |
| Zen | `any-harness-opencode.pid` | `any-harness-opencode.{out,err}.log` |
| Go | `any-harness-opencode-go.pid` | `any-harness-opencode-go.{out,err}.log` |

Lifecycle:

- `start` requires `nc` (present on macOS), confirms the port is free,
  launches the launcher with stdout and stderr split across two log files,
  polls `GET /health` until it answers 200 (bounded by the ready timeout),
  and writes the lane's PID file only once ready. If the proxy never becomes
  ready, it is terminated and no PID file is left behind.
- `stop` reads the recorded PID of the lane selected by `PORT` (when given,
  otherwise the Zen lane), verifies its command line is
  `any-harness-opencode` before signalling anything, sends SIGTERM, waits up to
  the stop grace for graceful exit, then escalates to SIGKILL on that same PID
  only. A stale PID file (PID not running, or recycled by an unrelated
  process) is never signalled.

## Endpoints and health checks

- `GET /health` — reports lane and upstream. Example:
  `{"status":"ok","proxy":"any-harness-opencode-zen","upstream":"https://opencode.ai/inference"}`
- `GET /v1/models` — upstream model list translated to the `ModelsResponse`
  shape; only chat-capable models are returned.
- `POST /v1/responses` — routed by model family (passthrough or translation).
  Upstream failures — including the bounded timeout — return `502` with a
  JSON error body.
- `GET /shutdown` — terminates the process (only with `--http-shutdown`).
- Anything else — `403`.
- `--server-info FILE` — writes a single-line JSON `{"port":N,"pid":N}` at
  startup (the port is ephemeral unless `--port` is given).

## Vibe configuration

Register the proxy as a local Vibe provider. No API key appears in Vibe's
configuration — `OPENCODE_API_KEY` must be exported before launch, and the proxy
keeps it inside the proxy process only. See
[`any-harness-opencode.toml.example`](../any-harness-opencode.toml.example)
for the complete block:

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
discovery (`/v1/models`), so `api_style = "openai-responses"` is correct; a
chat-completions style (`"openai"`) has no endpoint here. Vibe discovers the
live model catalog through `GET /v1/models`; the `[[models]]` entries in the
example are selectable canonical names. Each lane needs its own provider entry
pointing at its own loopback port.

Every `[[models]]` entry must set `max_context_length`. When it is omitted,
Vibe warns that the window is unknown and assumes 262144 tokens. Use the
catalog's reported theoretical limit when available (e.g. `step-5` reports
1,000,000); when the exact figure is unavailable, set it to 80% of the
model's theoretical window.

## Model access notes

- Automated runs use free models (names ending in `-free`) only. They are
  bounded by the account's free usage limit: once the limit is reached, the
  upstream returns HTTP 429 with `FreeUsageLimitError` (observed on the Zen
  lane for `subq-savant-1.4-free`, `iceman-free`, `flint-40b-free`, and
  `deepseek-v4.1-flash-free`) until the quota resets. Paid-tier models exist
  in the catalog but are never used for automated runs.
- The final validation smoke — exactly `tell me a joke` against the free Go
  model `subq-savant-1.4-free` — succeeded on the Go lane with HTTP 200.
  Free quotas are account-wide and time-varying, so an automated run may hit
  HTTP 429 if the free limit is already exhausted; wait for the quota to
  reset and re-run rather than switching to a paid model.
- Not every catalog entry has a route: `hy4-flash-free` returned 501
  `proxy_not_implemented` during validation. Models outside every known
  family return 501.
- `step-5` is carried by the Go lane only (the Zen catalog does not list it)
  and is selectable in Vibe, but it is deliberately not used for automated
  validation.

## Troubleshooting

| Symptom | Cause | Fix |
| --- | --- | --- |
| `OPENCODE_API_KEY not found` on startup | Key missing or empty in the process environment | Export `OPENCODE_API_KEY` before launch |
| `port ... is already in use; nothing started` | Another process holds the port | Stop the occupant or choose another port |
| `stale pid file ... removing` | Previous run exited without cleanup | Automatic — start proceeds |
| `failed to become ready within Ns` | Proxy exited early (missing key, unreachable upstream) | Check the lane's `*.err.log`; confirm `OPENCODE_API_KEY` and upstream connectivity |
| `refusing to signal pid ...` | PID file recycled by an unrelated process | Automatic safety — the recorded PID is not signalled; remove the stale PID file manually if it persists |
| HTTP 429 `FreeUsageLimitError` | Account free quota exhausted | Wait for the free quota to reset and re-run; never switch to a paid model |
| HTTP 501 `proxy_not_implemented` | Model has no routing family | Use a routed model; check the live model list |
| HTTP 502 | Stalled upstream or timeout bound exceeded | Check upstream connectivity; raise `--upstream-timeout` for legitimately slow generation |
| HTTP 403 | Wrong route or method | The proxy exposes only `/health`, `/v1/models`, `/v1/responses`, and (with `--http-shutdown`) `/shutdown` |
| `'nc' is required` | `start` needs netcat for port checks and readiness | Install netcat, or launch the binary directly |
| `any-harness-opencode binary not built` | Launcher found no release or debug binary | Run `cargo build --release` in the repository root |
