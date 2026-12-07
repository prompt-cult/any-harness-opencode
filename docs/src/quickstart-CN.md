# 快速开始

## 1. 导出 API 密钥

```sh
export OPENCODE_API_KEY=...
```

密钥必须在进程环境中存在且非空。它永远不会出现在配置、文档、日志或 fixtures 中，并且代理读取后会立即将其从环境中移除。

## 2. 启动代理

```sh
bin/any-harness-opencode --port 9099
```

不带 `--port` 时，代理监听临时端口；传入 `--server-info FILE` 可在启动时将实际的 `{"port":N,"pid":N}` 写入文件。

## 3. 检查健康状态

```sh
curl http://127.0.0.1:9099/health
```

健康的 Zen 通道返回：

```json
{"status":"ok","proxy":"any-harness-opencode-zen","upstream":"https://opencode.ai/inference"}
```

## 4. 在 harness 中注册本地提供商

任何支持本地提供商、可以讲 OpenAI Responses API 的 harness 都可以指向代理。对于 Vibe：

```toml
[[providers]]
name = "opencode"
api_base = "http://127.0.0.1:9099/v1"
api_key_env_var = ""
api_style = "openai-responses"
```

harness 配置中不出现任何 API 密钥——代理只在自身进程内保留 `OPENCODE_API_KEY`。完整细节请参见[提供商配置](provider-configuration-CN.md)。

## 5. 确认模型发现

```sh
curl http://127.0.0.1:9099/v1/models
```

代理将上游模型列表翻译为 `ModelsResponse` 结构，并且只返回支持聊天的模型。harness 通过该端点发现实时目录。

自动化运行只使用免费模型（名称以 `-free` 结尾）。这些模型受账户免费额度限制；额度用尽后，上游会返回 HTTP 429，直到配额重置。参见[故障排查](troubleshooting-CN.md)。
