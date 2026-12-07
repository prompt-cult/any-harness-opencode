# 提供商配置

## 将代理注册为本地提供商

harness 的配置中不出现任何 API 密钥——`OPENCODE_API_KEY` 必须在启动前导出，并且代理只在自身进程内保留它。Vibe 的完整提供商块：

```toml
[[providers]]
name = "opencode"
api_base = "http://127.0.0.1:9099/v1"
api_key_env_var = ""
api_style = "openai-responses"
```

### 本地认证

回环监听器**不**认证本地客户端。harness 提供的任何 `Authorization` 头或密码都会被丢弃，并在上游替换为代理真实的 `OPENCODE_API_KEY`。因此：

- 任何本地密码都不起作用；
- 任何非空的伪密码/令牌也都能通过；
- 切勿把真实的 `OPENCODE_API_KEY` 放进 harness 的提供商配置或钥匙串。

如果 harness 的交互式设置坚持要求一个值，请使用非机密伪值，例如 `local`。上游密钥仍然只来自进程环境。这种模型是安全的，因为代理只绑定 `127.0.0.1`；同一台机器上的任何进程都可以使用监听器并消耗账户配额，因此不要将其暴露给网络。

### API 风格

代理实现了 OpenAI Responses API（`/v1/responses`）以及模型发现（`/v1/models`），因此 `api_style = "openai-responses"` 是正确风格；chat-completions 风格（`"openai"`）在这里没有对应端点。

## 模型选择

harness 通过 `GET /v1/models` 发现实时模型目录；示例配置中的 `[[models]]` 条目是可选的规范名称。每条 `[[models]]` 条目都必须设置 `max_context_length`。省略时，harness 会警告窗口未知并假定为 262144 个 token。可用时使用目录报告的理论上限（例如 `step-5` 报告 1,000,000）；无法获得确切数值时，设置为模型理论窗口的 80%。

## 按通道配置提供商

每条通道都需要自己的提供商条目，指向各自的回环端口。Zen 通道（默认上游 base）服务 OpenCode Models 目录；Go 通道（`--upstream-base https://opencode.ai/inference/go`）服务 Go 的目录，其中包含 `step-5`——这是 OpenCode Models 通道不提供的模型。

| 通道 | 提供商 `api_base` |
| --- | --- |
| Zen | `http://127.0.0.1:9099/v1` |
| Go | `http://127.0.0.1:9109/v1`（示例） |

## 模型使用说明

- 自动化运行只使用免费模型（名称以 `-free` 结尾）。它们受账户免费额度限制：额度用尽后，上游返回 HTTP 429 与 `FreeUsageLimitError`，直到配额重置。目录中存在付费层级模型，但绝不用于自动化运行。
- 并非目录中的每个条目都有路由：不属于任何已知家族的模型返回 501 `proxy_not_implemented`。
- `step-5` 仅由 Go 通道提供，可在 harness 中选择，但刻意不用于自动化验证。
