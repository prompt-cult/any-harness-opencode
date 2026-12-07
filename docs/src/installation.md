# Installation

The crate is standalone: it has no dependencies on the Codex checkout or any Codex crate. It requires Rust 1.97+ to build. The release assets page covers prebuilt binaries for macOS, Linux, and Windows.

## Build from source

```sh
cargo build --release
```

The binary lands at `target/release/any-harness-opencode`.

The launcher `bin/any-harness-opencode` is the recommended entry point. It requires `OPENCODE_API_KEY` to be present and non-empty in the process environment, then `exec`s the built binary (release first, debug as a fallback). A missing or empty key exits nonzero with `OPENCODE_API_KEY not found`.

```sh
bin/any-harness-opencode [--port PORT] [--server-info FILE] [--http-shutdown] [--upstream-base URL] [--upstream-timeout SECONDS]
```

Direct binary usage accepts the key via `OPENCODE_API_KEY` (env-first, immediately removed from the process environment after reading) or via stdin:

```sh
OPENCODE_API_KEY=... target/release/any-harness-opencode
cat keyfile | target/release/any-harness-opencode
```

## Verify the installation

```sh
target/release/any-harness-opencode --version
target/release/any-harness-opencode --help
```

Next, follow [Quickstart](quickstart.md) or [Provider configuration](provider-configuration.md). For daemon-style operation with PID files and logs, see [PID management](pid-management.md).
