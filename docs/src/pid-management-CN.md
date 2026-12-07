# PID 管理

`bin/any-harness-opencode-start` 与 `bin/any-harness-opencode-stop` 将代理作为回环守护进程运行：

```sh
bin/any-harness-opencode-start [PORT] [UPSTREAM_BASE]
bin/any-harness-opencode-stop [PORT]
```

## 设置

| 设置 | 变量 | 默认值 |
| --- | --- | --- |
| 端口 | `ANY_HARNESS_OPENCODE_PORT` | 9099 |
| 上游 base | `ANY_HARNESS_OPENCODE_UPSTREAM_BASE` | `https://opencode.ai/inference` |
| 就绪超时 | `ANY_HARNESS_OPENCODE_READY_TIMEOUT` | 30s |
| 停止宽限期 | `ANY_HARNESS_OPENCODE_STOP_GRACE` | 10s |

默认端口是 9099（刻意不使用 llama.cpp 的 8080）。上游 base 默认为 OpenCode Models（Zen/Console）端点；传入第二个参数可运行另一条通道，例如 Go 的 `https://opencode.ai/inference/go`（或设置 `ANY_HARNESS_OPENCODE_UPSTREAM_BASE`）。通道由上游 base 路径派生：包含 `/go` 段选择 Go，其他情况选择 Zen。

## 运行时状态

运行时状态位于 `run/` 目录（已 gitignore），每条通道一套：

| 通道 | PID 文件 | 日志 |
| --- | --- | --- |
| Zen | `any-harness-opencode.pid` | `any-harness-opencode.{out,err}.log` |
| Go | `any-harness-opencode-go.pid` | `any-harness-opencode-go.{out,err}.log` |

Zen 与 Go 通道可同时在各自端口上运行，互不冲突。

## 生命周期

### `start`

- 需要 `nc`（macOS 自带）并确认端口空闲。
- 通过启动器启动，stdout 与 stderr 分别写入两个日志文件。
- 轮询 `GET /health` 直到返回 200（受就绪超时限制）。
- 仅在就绪后写入该通道的 PID 文件。如果代理始终未能就绪，它会被本次调用产生的 PID 终止，且不留下 PID 文件。

### `stop`

- 读取 `PORT` 选中的通道（未指定时默认为 Zen 通道）记录的 PID。
- 信号发送前先验证其命令行确实是 `any-harness-opencode`。
- 发送 SIGTERM，等待至多停止宽限期，然后仅对同一个 PID 升级为 SIGKILL。
- 过期 PID 文件（PID 未运行，或被无关进程复用）永远不会被信号触发。

## 前台运行

直接使用二进制时，`--server-info FILE` 会在启动时写入单行 JSON `{"port":N,"pid":N}`（未指定 `--port` 时端口是临时的）。`--http-shutdown` 启用 `GET /shutdown` 端点，用于通过 HTTP 终止。
