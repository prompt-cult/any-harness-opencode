# 发布方法

版本从经过测试的 `main` 上切出，并由 `.github/workflows/release.yml` 工作流产出。该工作流构建全部资产、逐项验证、创建草稿发布，然后正式发布。维护者只需提供版本号与标签；其余由工作流强制保证。

## 原则

- 标签与发布不可变。标签一经推送，不得移动、删除或复用。
- 发布版本就是 `Cargo.toml` 中的 `version` 字段。标签必须为 `v` 加上该精确版本号。
- 只有已经位于上游 `main` 上的提交才能发布。如果被标记的提交不是 `origin/main` 的祖先，工作流会拒绝执行。
- 产品版本不是从标签生成的，而是来自 `Cargo.toml`，因此版本号要与变更日志条目在同一改动中一起提升。

## 打标签之前

1. 通过拉取请求把改动落到 `main`。CI（`.github/workflows/ci.yml`）必须在合并提交上是绿的：格式（`cargo fmt --all -- --check`）、严格的 Clippy（`cargo clippy --all-targets -- -D warnings`），以及 Linux、macOS、Windows 上 debug 与 release 两种模式的测试。
2. 将 `Cargo.toml` 中的 `version` 提升为 `X.Y.Z`（例如 `0.2.1`）。
3. 添加变更日志条目。两者都提交到 `main`。
4. 可选的人工整理发布说明：提交 `release-notes/vX.Y.Z.md`。若该文件在标签处存在，工作流会把它排在生成的发布说明之前；否则发布正文由 `scripts/generate-release-notes.py` 生成（GitHub 生成的说明加“引用的 issues 与拉取请求”一节）。
5. 拉取 `main`，确保标签指向经过测试的提交。

本地预检（与 CI 一致）：

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked
```

## 打标签并推送

```sh
git checkout main
git pull origin main
git tag v0.2.1
git push origin v0.2.1
```

推送标签会启动发布工作流。其第一个任务（`resolve-tag`）会验证：

- 标签符合 `vX.Y.Z`（`v` + 三个点分隔数字）；
- 标签等于 `v$(Cargo.toml 中的 version)`；
- 被标记的提交是 `origin/main` 的祖先。

任何不匹配都会在任何构建之前失败。也可以手动运行该工作流（Actions → “Run workflow”并填入标签，例如 `v0.2.1`），检查规则相同。

## 工作流构建的内容

| 任务 | 输出 |
| --- | --- |
| `build-release`（矩阵） | `any-harness-opencode-linux-x86_64`、`...-linux-aarch64`、`...-macos-x86_64`、`...-macos-aarch64`，各带 `.sha256` |
| `windows-nsis` | `...-windows-x86_64.exe`、`...-windows-x86_64-setup.exe`（NSIS）、`...-windows-x86_64-portable.zip`，各带 `.sha256` |
| `package-skills` | 当仓库带有 `skills/` 目录时，`any-harness-opencode-skills.tar.gz` + `.sha256` |

工作流使用的构建命令：

- 二进制矩阵：`cargo build --release --locked --target <target>`（`x86_64-unknown-linux-gnu`；`aarch64-unknown-linux-gnu` 使用 `gcc-aarch64-linux-gnu` 交叉编译；`x86_64-apple-darwin` 在 arm64 macOS 运行器上交叉编译；`aarch64-apple-darwin` 原生构建）。
- 校验和：macOS 用 `shasum -a 256`，Linux 用 `sha256sum`，Windows 用 `Get-FileHash -Algorithm SHA256`。
- Windows 安装程序：`.\scripts\build-nsis.ps1 -OutputDirectory release-dist`（PowerShell；需要 NSIS，通过 `choco install nsis` 安装）。脚本从 `Cargo.toml` 读取版本，编译 `installer/any-harness-opencode.nsi`，输出 `any-harness-opencode-$version-windows-x86_64-setup.exe`。

Windows 任务还会验证便携 zip 包含发布可执行文件、运行其 `--version`、静默安装 NSIS 安装程序（`setup.exe /S`）、运行已安装的可执行文件、将其哈希与暂存可执行文件比对、静默卸载并确认移除。

## 草稿、验证、只发布一次

所有任务成功后，`create-release` 下载全部暂存资产，然后：

1. 验证标签仍然指向之前解析出的提交；
2. 用 `sha256sum -c` 逐一核对每个必需资产及其 `.sha256`；
3. 期望恰好 14 个文件（7 个资产 + 校验和）——附带 skills 归档时是 16 个；
4. 用 `gh release create vX.Y.Z --repo prompt-cult/any-harness-opencode --verify-tag --draft --notes-file ... ./*` 创建发布；
5. 用 `gh release edit vX.Y.Z --draft=false` 发布。

第 4 步之前的任何失败都会停止运行：不会有任何内容被发布。如果运行在第 4 与第 5 步之间中断，发布会停留在草稿状态；请先验证，再用 `gh release edit vX.Y.Z --draft=false` 收尾。切勿删除并重建发布或标签。

## 验证已发布的版本

发布后，下载资产（[发布资产](release-assets-CN.md)页面给出了 URL 与安装步骤）并冒烟测试：

- macOS / Linux x86_64：运行二进制，`--version`、`--help`，再按[快速开始](quickstart-CN.md)做健康检查。
- Linux aarch64：没有物理 ARM64 CI 主机；请在 Apple Silicon 上用 Lima 验证该资产：

  ```sh
  limactl start --name=any-harness-opencode-linux-aarch64 template://ubuntu-lts
  limactl cp any-harness-opencode-linux-aarch64 any-harness-opencode-linux-aarch64-v0.2.1:/tmp/any-harness-opencode
  limactl shell any-harness-opencode-linux-aarch64 bash -c "/tmp/any-harness-opencode --version && /tmp/any-harness-opencode --help"
  ```

- Windows：运行器已覆盖静默安装、运行与卸载。目前没有可供人工验证的物理 Windows 11 笔记本电脑——没有这样的机器——因此以自动化检查作为安装证据。有 Windows 11 笔记本可用时，执行离线清单：校验 `setup.exe` 的 sha256、安装、`any-harness-opencode --version`、卸载、确认移除。

## 发布之后

- 更新 Homebrew tap 公式（若项目维护 tap）：使其指向新发布资产及其 `sha256` 值（来自发布自带的 `.sha256` 文件）。通过 tap 安装确认公式正确。
- 文档站点独立部署：`.github/workflows/pages.yml` 在每次推送到 `main` 时构建 mdBook 并部署到 GitHub Pages。文档合并即可上线；发布工作流不部署文档，文档更新也不需要发布。

## 修复失败的发布

因为标签不可变，失败的发布绝不在原地修复：

1. 在 `main` 上修复缺陷；
2. 在 `Cargo.toml` 中提升补丁版本（`vX.Y.(Z+1)`）并添加变更日志条目；
3. 为新版本打标签并推送。

旧标签与任何草稿保持原样。

## skills 归档（harness skill archive）

当发布提交包含 `skills/` 目录时，工作流会把整个目录树打包为 `any-harness-opencode-skills.tar.gz` 并附 `.sha256`，随发布一起提供。归档是 `skills/` 目录的原样副本（harness 技能交付物）。不带 `skills/` 的发布包含 14 个文件；带 `skills/` 的包含 16 个。
