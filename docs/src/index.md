# any-harness-opencode

Bridges the OpenCode inference API (OpenCode Models — the Zen/Console lane — and Go) to any local-provider-capable harness via the OpenAI Responses API.

OpenCode is an inference API: it exposes models through HTTP endpoints, not as a local binary. This tool runs a small translating proxy on your machine that accepts standard OpenAI Responses API requests on a loopback port and routes them to the correct family-specific upstream endpoint by model family. Any harness that can talk to a local provider at an OpenAI-compatible `api_base` — for example Mistral Vibe — can then use OpenCode models.

[简体中文](index-CN.html)

## Lanes

The proxy serves two upstream lanes, selected by the upstream base path:

| Lane | Upstream base | Default port | Health proxy field |
| --- | --- | --- | --- |
| Zen (OpenCode Models) | `https://opencode.ai/inference` | 9099 | `any-harness-opencode-zen` |
| Go | `https://opencode.ai/inference/go` | 9109 (example) | `any-harness-opencode-go` |

A `/go` segment in the upstream base selects the Go lane; anything else selects Zen. Each lane runs concurrently on its own port with its own PID file and logs.

## Model family routing

| Family | Model prefixes | Upstream route |
| --- | --- | --- |
| GPT passthrough | `gpt-*`, `o1*`, `o3*`, `grok-*`, `muse-*`, `subq-*`, `tinsel-*` | `{api}/openai/v1/responses` (verbatim) |
| Claude translation | `claude-*`, `minimax-*`, `qwen*` (see exceptions) | `{api}/anthropic/v1/messages` (Anthropic) |
| Chat translation | `glm-*`, `kimi-*`, `deepseek-*`, `longcat-*`, `mimo-*`, `hy-*`, `beam-*`, `mistral-*`, `iceman-*`, `flint-*`, `nemotron-*`, `seaglass-*`, `minimax-m3.1-*`, `minimax-m4`, `step-5` | `{api}/openai/v1/chat/completions` |

Where `{api}` is `https://opencode.ai/inference` for OpenCode Models and `https://opencode.ai/inference/go` for Go. Model discovery uses `{api}/v1/models`.

The classification mirrors the live catalogs: `minimax-m3` and `qwen3.8-max` are served via Chat Completions on the Zen lane but via Anthropic Messages on the Go lane, so those two models route by lane. Models outside every family return `501`.

## Local by design

The proxy binds `127.0.0.1` only. Client-supplied auth, session, and `User-Agent` values are never forwarded; the proxy is the client and always presents its own `any-harness-opencode/<version>` user agent and a per-startup session header.

## Get started

- [Installation](installation.md)
- [Quickstart](quickstart.md)
- [Provider configuration](provider-configuration.md)
- [PID management](pid-management.md)
- [Troubleshooting](troubleshooting.md)
- [Release assets](release-assets.md)
