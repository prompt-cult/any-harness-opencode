# 故障排查

| 症状 | 原因 | 修复 |
| --- | --- | --- |
| 启动时 `OPENCODE_API_KEY not found` | 进程环境中密钥缺失或为空 | 启动前导出 `OPENCODE_API_KEY` |
| `port ... is already in use; nothing started` | 其他进程占用了端口 | 停止占用者或另选端口 |
| `stale pid file ... removing` | 上次运行未清理就退出 | 自动处理——start 继续 |
| `failed to become ready within Ns` | 代理提前退出（密钥缺失、上游不可达） | 检查该通道的 `*.err.log`；确认 `OPENCODE_API_KEY` 与上游连通性 |
| `refusing to signal pid ...` | PID 文件被无关进程复用 | 自动安全保护——不触发记录的 PID；若持续存在可手动删除过期 PID 文件 |
| HTTP 429 `FreeUsageLimitError` | 账户免费额度用尽 | 等待免费配额重置后重跑；绝不改用付费模型 |
| HTTP 501 `proxy_not_implemented` | 模型没有路由家族 | 使用有路由的模型；查看实时模型列表 |
| HTTP 502 | 上游停滞或超过超时上限 | 检查上游连通性；对合理情况下较慢的生成提高 `--upstream-timeout` |
| HTTP 403 | 路由或方法错误 | 代理只暴露 `/health`、`/v1/models`、`/v1/responses`，以及（启用 `--http-shutdown` 时）`/shutdown` |
| `'nc' is required` | `start` 需要 netcat 做端口检查与就绪探测 | 安装 netcat，或直接启动二进制 |
| `any-harness-opencode binary not built` | 启动器未找到 release 或 debug 二进制 | 在仓库根目录运行 `cargo build --release` |

## 其他

- **客户端提供的认证会被丢弃。** 回环监听器不认证；来自 harness 的任何 `Authorization` 头或密码都会在上游替换为代理真实的密钥。任何本地密码都不起作用，任何非空伪值都能通过，真实的 `OPENCODE_API_KEY` 绝不能放进 harness 的提供商配置或钥匙串。
- **端口。** 代理只绑定 `127.0.0.1`。不要将其暴露给网络：同一台机器上的任何进程都可以使用监听器并消耗账户配额。
- **模型路由。** 家族分类与实时目录一致。`minimax-m3` 与 `qwen3.8-max` 按通道路由：Zen 走 Chat Completions，Go 走 Anthropic Messages。不属于任何家族的模型返回 501。
- **免费额度是账户级且随时间变化的。** 如果免费限额已用尽，验证运行可能遇到 HTTP 429；请等待配额重置后重跑，而不是改用付费模型。
