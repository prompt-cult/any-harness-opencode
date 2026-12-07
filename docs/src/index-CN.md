# any-harness-opencode

将 OpenCode 推理 API（OpenCode Models——Zen/Console 通道——以及 Go）桥接到任何支持本地提供商的 harness，协议为 OpenAI Responses API。

OpenCode 是一个推理 API：它通过 HTTP 端点暴露模型，而不是本地二进制。本工具在您的机器上运行一个小型翻译代理，在回环端口上接受标准的 OpenAI Responses API 请求，并根据模型家族将其路由到正确的上游端点。任何可以向兼容 OpenAI 的本地 `api_base` 通信的 harness（例如 Mistral Vibe）都可以因此使用 OpenCode 模型。

[English](index.html)

## 通道（Lanes）

代理服务两条上游通道，由上游 base 路径选择：

| 通道 | 上游 base | 默认端口 | 健康检查 proxy 字段 |
| --- | --- | --- | --- |
| Zen（OpenCode Models） | `https://opencode.ai/inference` | 9099 | `any-harness-opencode-zen` |
| Go | `https://opencode.ai/inference/go` | 9109（示例） | `any-harness-opencode-go` |

上游 base 中的 `/go` 段选择 Go 通道；其他情况选择 Zen。每条通道在自己的端口上并发运行，并拥有各自的 PID 文件与日志。

## 模型家族路由

| 家族 | 模型前缀 | 上游路由 |
| --- | --- | --- |
| GPT 直通 | `gpt-*`、`o1*`、`o3*`、`grok-*`、`muse-*`、`subq-*`、`tinsel-*` | `{api}/openai/v1/responses`（原样转发） |
| Claude 翻译 | `claude-*`、`minimax-*`、`qwen*`（参见例外） | `{api}/anthropic/v1/messages`（Anthropic） |
| Chat 翻译 | `glm-*`、`kimi-*`、`deepseek-*`、`longcat-*`、`mimo-*`、`hy-*`、`beam-*`、`mistral-*`、`iceman-*`、`flint-*`、`nemotron-*`、`seaglass-*`、`minimax-m3.1-*`、`minimax-m4`、`step-5` | `{api}/openai/v1/chat/completions` |

其中 `{api}` 对于 OpenCode Models 是 `https://opencode.ai/inference`，对于 Go 是 `https://opencode.ai/inference/go`。模型发现使用 `{api}/v1/models`。

分类与实时目录一致：`minimax-m3` 与 `qwen3.8-max` 在 Zen 通道上通过 Chat Completions 服务，在 Go 通道上通过 Anthropic Messages 服务，因此这两个模型按通道路由。不属于任何家族的模型返回 `501`。

## 本地优先设计

代理仅绑定 `127.0.0.1`。客户端提供的认证、会话与 `User-Agent` 值永远不会被转发；代理本身就是客户端，并且始终使用自己的 `any-harness-opencode/<version>` user agent 与每次启动唯一的会话头。

## 开始使用

- [安装](installation-CN.md)
- [快速开始](quickstart-CN.md)
- [提供商配置](provider-configuration-CN.md)
- [PID 管理](pid-management-CN.md)
- [故障排查](troubleshooting-CN.md)
- [发布资产](release-assets-CN.md)
