# PID management

`bin/any-harness-opencode-start` and `bin/any-harness-opencode-stop` run the proxy as a loopback daemon:

```sh
bin/any-harness-opencode-start [PORT] [UPSTREAM_BASE]
bin/any-harness-opencode-stop [PORT]
```

## Settings

| Setting | Variable | Default |
| --- | --- | --- |
| Port | `ANY_HARNESS_OPENCODE_PORT` | 9099 |
| Upstream base | `ANY_HARNESS_OPENCODE_UPSTREAM_BASE` | `https://opencode.ai/inference` |
| Ready timeout | `ANY_HARNESS_OPENCODE_READY_TIMEOUT` | 30s |
| Stop grace | `ANY_HARNESS_OPENCODE_STOP_GRACE` | 10s |

The default port is 9099 (deliberately not llama.cpp's 8080). The upstream base defaults to the OpenCode Models (Zen/Console) endpoint; pass a second argument to run another lane, for example `https://opencode.ai/inference/go` for Go (or set `ANY_HARNESS_OPENCODE_UPSTREAM_BASE`). The lane is derived from the upstream base path: a `/go` segment selects Go, anything else selects Zen.

## Runtime state

Runtime state lives under `run/` (gitignored), one set per lane:

| Lane | PID file | Logs |
| --- | --- | --- |
| Zen | `any-harness-opencode.pid` | `any-harness-opencode.{out,err}.log` |
| Go | `any-harness-opencode-go.pid` | `any-harness-opencode-go.{out,err}.log` |

The Zen and Go lanes run at the same time on different ports without colliding.

## Lifecycle

### `start`

- Requires `nc` (present on macOS) and confirms the port is free.
- Launches the launcher with stdout and stderr split across two log files.
- Polls `GET /health` until it answers 200 (bounded by the ready timeout).
- Writes the lane's PID file only once ready. If the proxy never becomes ready, it is terminated by the PID this invocation spawned and no PID file is left behind.

### `stop`

- Reads the recorded PID of the lane selected by `PORT` (when given, otherwise the Zen lane).
- Verifies its command line is `any-harness-opencode` before signalling anything.
- Sends SIGTERM, waits up to the stop grace for graceful exit, then escalates to SIGKILL on that same PID only.
- A stale PID file (PID not running, or recycled by an unrelated process) is never signalled.

## Foreground runs

For direct binary usage, `--server-info FILE` writes a single-line JSON `{"port":N,"pid":N}` at startup (the port is ephemeral unless `--port` is given). `--http-shutdown` enables the `GET /shutdown` endpoint for HTTP-driven termination.
