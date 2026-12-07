# 安装

本 crate 是独立的：不依赖 Codex 检出或任何 Codex crate。构建需要 Rust 1.97+。预编译二进制（macOS、Linux、Windows）请参见发布资产页面。

## 从源码构建

```sh
cargo build --release
```

二进制位于 `target/release/any-harness-opencode`。

启动器 `bin/any-harness-opencode` 是推荐的入口点。它要求进程环境中存在非空的 `OPENCODE_API_KEY`，然后 `exec` 已构建的二进制（优先 release，debug 作为回退）。密钥缺失或为空时以非零状态退出并输出 `OPENCODE_API_KEY not found`。

```sh
bin/any-harness-opencode [--port PORT] [--server-info FILE] [--http-shutdown] [--upstream-base URL] [--upstream-timeout SECONDS]
```

直接使用二进制时，可通过 `OPENCODE_API_KEY` 提供密钥（环境变量优先，读取后立即从进程环境移除）或通过 stdin 提供：

```sh
OPENCODE_API_KEY=... target/release/any-harness-opencode
cat keyfile | target/release/any-harness-opencode
```

## 验证安装

```sh
target/release/any-harness-opencode --version
target/release/any-harness-opencode --help
```

下一步请阅读[快速开始](quickstart-CN.md)或[提供商配置](provider-configuration-CN.md)。如需带 PID 文件与日志的守护进程模式，请参见[PID 管理](pid-management-CN.md)。
