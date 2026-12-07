# 发布资产

每个版本都会附带预编译二进制与 Windows 安装程序，并各自带有对应的 `.sha256` 校验和。使用发布资产不需要 Rust 工具链或 API 密钥。

## 资产

| 资产 | 平台 | 说明 |
| --- | --- | --- |
| `any-harness-opencode-linux-x86_64` | Linux，x86_64 | 可执行文件 |
| `any-harness-opencode-linux-aarch64` | Linux，arm64 | 可执行文件 |
| `any-harness-opencode-macos-x86_64` | macOS，Intel | 可执行文件 |
| `any-harness-opencode-macos-aarch64` | macOS，Apple Silicon | 可执行文件 |
| `any-harness-opencode-windows-x86_64.exe` | Windows x86_64 | 可执行文件 |
| `any-harness-opencode-windows-x86_64-setup.exe` | Windows x86_64 | NSIS 安装程序 |
| `any-harness-opencode-windows-x86_64-portable.zip` | Windows x86_64 | 包含可执行文件的便携 zip |

从[最新版本](https://github.com/prompt-cult/any-harness-opencode/releases/latest)下载。

## 在 macOS/Linux 上验证并安装

```sh
ASSET=any-harness-opencode-macos-aarch64
curl -fsSLO "https://github.com/prompt-cult/any-harness-opencode/releases/latest/download/${ASSET}"
curl -fsSLO "https://github.com/prompt-cult/any-harness-opencode/releases/latest/download/${ASSET}.sha256"
shasum -a 256 --check --ignore-missing "${ASSET}.sha256"
install -d "$HOME/.local/bin"
install -m 0755 "$ASSET" "$HOME/.local/bin/any-harness-opencode"
```

在 Linux 上，`sha256sum --check --ignore-missing` 与 `shasum` 命令等价。确保 `$HOME/.local/bin` 在 `PATH` 中。

## 在 Windows 上验证并安装

- 下载 `any-harness-opencode-windows-x86_64.exe`（或便携 zip）及其 `.sha256`；使用 `Get-FileHash -Algorithm SHA256`（PowerShell）或 `certutil -hashfile` 验证。
- **NSIS 安装程序**（`-setup.exe`）安装到 `%ProgramFiles%\any-harness-opencode`，加入 `PATH`，并注册卸载程序。静默安装：`any-harness-opencode-windows-x86_64-setup.exe /S`。
- **便携 zip** 包含 `any-harness-opencode.exe`；无需安装。

## 验证二进制

```sh
any-harness-opencode --version
any-harness-opencode --help
```

下一步请阅读[快速开始](quickstart-CN.md)。守护进程模式请参见[PID 管理](pid-management-CN.md)。
