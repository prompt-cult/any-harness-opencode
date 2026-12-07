# Release assets

Every release attaches prebuilt binaries and a Windows installer, each with a matching `.sha256` checksum. No Rust toolchain or API key is needed to use a release asset.

## Assets

| Asset | Platform | Notes |
| --- | --- | --- |
| `any-harness-opencode-linux-x86_64` | Linux, x86_64 | Executable |
| `any-harness-opencode-linux-aarch64` | Linux, arm64 | Executable |
| `any-harness-opencode-macos-x86_64` | macOS, Intel | Executable |
| `any-harness-opencode-macos-aarch64` | macOS, Apple Silicon | Executable |
| `any-harness-opencode-windows-x86_64.exe` | Windows x86_64 | Executable |
| `any-harness-opencode-windows-x86_64-setup.exe` | Windows x86_64 | NSIS installer |
| `any-harness-opencode-windows-x86_64-portable.zip` | Windows x86_64 | Portable zip containing the executable |

Download from the [latest release](https://github.com/prompt-cult/any-harness-opencode/releases/latest).

## Verify and install on macOS/Linux

```sh
ASSET=any-harness-opencode-macos-aarch64
curl -fsSLO "https://github.com/prompt-cult/any-harness-opencode/releases/latest/download/${ASSET}"
curl -fsSLO "https://github.com/prompt-cult/any-harness-opencode/releases/latest/download/${ASSET}.sha256"
shasum -a 256 --check --ignore-missing "${ASSET}.sha256"
install -d "$HOME/.local/bin"
install -m 0755 "$ASSET" "$HOME/.local/bin/any-harness-opencode"
```

On Linux, `sha256sum --check --ignore-missing` is equivalent to the `shasum` command. Ensure `$HOME/.local/bin` is on `PATH`.

## Verify and install on Windows

- Download `any-harness-opencode-windows-x86_64.exe` (or the portable zip) and its `.sha256`; verify with `Get-FileHash -Algorithm SHA256` (PowerShell) or `certutil -hashfile`.
- The **NSIS installer** (`-setup.exe`) installs to `%ProgramFiles%\any-harness-opencode`, adds it to `PATH`, and registers an uninstaller. Silent install: `any-harness-opencode-windows-x86_64-setup.exe /S`.
- The **portable zip** contains `any-harness-opencode.exe`; no installation is required.

## Verify the binary

```sh
any-harness-opencode --version
any-harness-opencode --help
```

Next, follow [Quickstart](quickstart.md). For daemon-style operation, see [PID management](pid-management.md).
