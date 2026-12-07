# Provider configuration

## Register the proxy as a local provider

No API key appears in the harness's configuration — `OPENCODE_API_KEY` must be exported before launch, and the proxy keeps it inside the proxy process only. The complete provider block for Vibe:

```toml
[[providers]]
name = "opencode"
api_base = "http://127.0.0.1:9099/v1"
api_key_env_var = ""
api_style = "openai-responses"
```

### Local authentication

The loopback listener does **not** authenticate local clients. Any `Authorization` header or password supplied by the harness is discarded and replaced upstream with the proxy's real `OPENCODE_API_KEY`. Therefore:

- no local password works;
- any non-empty dummy password/token also works;
- never put the real `OPENCODE_API_KEY` in the harness's provider config or keychain.

If the harness's interactive setup insists on a value, use a non-secret dummy such as `local`. The upstream key still comes only from the process environment. This model is safe because the proxy binds `127.0.0.1` only; any process on the same machine can use the listener and consume the account's quota, so do not expose it to a network.

### API style

The proxy implements the OpenAI Responses API (`/v1/responses`) plus model discovery (`/v1/models`), so `api_style = "openai-responses"` is the correct style; a chat-completions style (`"openai"`) has no endpoint here.

## Model selection

The harness discovers the live model catalog through `GET /v1/models`; the `[[models]]` entries in the example config are selectable canonical names. Every `[[models]]` entry must set `max_context_length`. When it is omitted, the harness warns that the window is unknown and assumes 262144 tokens. Use the catalog's reported theoretical limit when available (for example `step-5` reports 1,000,000); when the exact figure is unavailable, set it to 80% of the model's theoretical window.

## Per-lane providers

Each lane needs its own provider entry pointing at its own loopback port. The Zen lane (default upstream base) serves the OpenCode Models catalog; the Go lane (`--upstream-base https://opencode.ai/inference/go`) serves Go's catalog, which includes `step-5`, a model the OpenCode Models lane does not carry.

| Lane | Provider `api_base` |
| --- | --- |
| Zen | `http://127.0.0.1:9099/v1` |
| Go | `http://127.0.0.1:9109/v1` (example) |

## Model access notes

- Automated runs use free models (names ending in `-free`) only. They are bounded by the account's free usage limit: once the limit is reached, the upstream returns HTTP 429 with `FreeUsageLimitError` until the quota resets. Paid-tier models exist in the catalog but are never used for automated runs.
- Not every catalog entry has a route: models outside every known family return 501 `proxy_not_implemented`.
- `step-5` is carried by the Go lane only and is selectable in the harness, but it is deliberately not used for automated validation.
