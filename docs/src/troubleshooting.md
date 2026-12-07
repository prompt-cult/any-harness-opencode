# Troubleshooting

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

## More

- **Client-supplied auth is discarded.** The loopback listener does not authenticate; any `Authorization` header or password from the harness is replaced upstream with the proxy's real key. No local password works, any non-empty dummy works, and the real `OPENCODE_API_KEY` must never go into the harness's provider config or keychain.
- **Ports.** The proxy binds `127.0.0.1` only. Do not expose it to a network: any process on the same machine can use the listener and consume the account's quota.
- **Model routing.** The family classification mirrors the live catalogs. `minimax-m3` and `qwen3.8-max` route by lane: Chat Completions on Zen, Anthropic Messages on Go. Models outside every family return 501.
- **Free quotas are account-wide and time-varying.** A validation run may hit HTTP 429 if the free limit is already exhausted; wait for the quota to reset and re-run rather than switching to a paid model.
