# Quickstart

## 1. Export the API key

```sh
export OPENCODE_API_KEY=...
```

The key must be present and non-empty in the process environment. It never appears in configuration, docs, logs, or fixtures, and it is removed from the environment as soon as the proxy has read it.

## 2. Start the proxy

```sh
bin/any-harness-opencode --port 9099
```

Without `--port`, the proxy listens on an ephemeral port; pass `--server-info FILE` to write the actual `{"port":N,"pid":N}` to a file at startup.

## 3. Check health

```sh
curl http://127.0.0.1:9099/health
```

A healthy Zen lane answers:

```json
{"status":"ok","proxy":"any-harness-opencode-zen","upstream":"https://opencode.ai/inference"}
```

## 4. Register a local provider in your harness

Any local-provider-capable harness that speaks the OpenAI Responses API can point at the proxy. For Vibe:

```toml
[[providers]]
name = "opencode"
api_base = "http://127.0.0.1:9099/v1"
api_key_env_var = ""
api_style = "openai-responses"
```

No API key appears in the harness configuration — the proxy keeps `OPENCODE_API_KEY` inside the proxy process only. See [Provider configuration](provider-configuration.md) for the full details.

## 5. Confirm model discovery

```sh
curl http://127.0.0.1:9099/v1/models
```

The proxy translates the upstream model list to the `ModelsResponse` shape and returns only chat-capable models. The harness discovers the live catalog through this endpoint.

Automated runs use free models (names ending in `-free`) only. They are bounded by the account's free usage limit; once the limit is reached, the upstream returns HTTP 429 until the quota resets. See [Troubleshooting](troubleshooting.md).
