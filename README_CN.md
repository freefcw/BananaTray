# Banana Tray

一个基于 Rust 和 GPUI 构建的 macOS/Linux 系统托盘应用，用于监控 AI 编程助手配额使用情况。

## 功能特性

- **系统托盘集成** — 左键点击打开紧凑配额弹窗；Linux 采用双模模式：已安装扩展的 GNOME 桌面使用原生 GNOME Shell Extension 弹窗，其他环境回退到 ksni SNI 托盘加右键菜单
- **17 个内置提供商条目加 YAML 自定义提供商** — 通过 API、CLI 和本地凭据文件提供配额监控以及参考/占位条目
- **设置窗口** — 独立的桌面设置窗口，用于完整配置（不受托盘面板尺寸限制）
- **自动刷新** — 可配置的轮询间隔，支持按提供商冷却和去重
- **配额告警** — 当使用量低于 10% 或配额耗尽时发送系统通知
- **单实例** — 第二次启动时通过 IPC 聚焦已有窗口
- **登录时启动** — macOS（SMAppService）和 Linux（XDG autostart）
- **全局快捷键** — 可配置快捷键切换弹窗；macOS 默认 `cmd-shift-s`，Linux 默认 `super-shift-s`

## 提供商支持情况

`可监控` 表示当前已经实现配额刷新。`占位` 和 `信息参考` 条目会在应用中显示，但目前不会抓取配额数据。

### 已实现配额监控

| 提供商 | 数据来源 | 能力 | 备注 |
|----------|-------------|------------|-------|
| **Claude** | HTTP API (`api.anthropic.com`) + CLI 回退 | 可监控 | 完整配额刷新 |
| **Gemini** | HTTP API (`googleapis.com`) | 可监控 | 完整配额刷新 |
| **Copilot** | HTTP API (`api.github.com`) | 可监控 | 完整配额刷新 |
| **ClinePass** | Cline usage API + 本地 / API Key 凭据 | 可监控 | 5 小时滚动 / 周 / 月限制 |
| **Codex** | HTTP API (`chatgpt.com`) + CLI 回退 | 可监控 | 完整配额刷新 |
| **Kimi** | HTTP API (`kimi.com`) | 可监控 | 完整配额刷新 |
| **Amp** | CLI (`amp usage`) | 可监控 | 完整配额刷新 |
| **Cursor** | HTTP API (`cursor.com`) + 本地 SQLite 令牌 | 可监控 | 完整配额刷新 |
| **Antigravity** | 云端 quota API（macOS）+ 本地语言服务器 API + 本地缓存 | 可监控 | 完整配额刷新 |
| **Devin** | Seat API + 本地语言服务器 API + 本地缓存 | 可监控 | 完整配额刷新 |
| **MiniMax** | HTTP API (`api.minimax.io`) | 可监控 | 完整配额刷新 |
| **Kiro** | CLI (`kiro-cli chat --no-interactive /usage`) | 可监控 | 完整配额刷新 |
| **OpenCode Go** | HTTP API (`opencode.ai/zen/go/v1/usage`) + 本地 `auth.json` | 可监控 | 滚动 5 小时 / 周 / 月；设置稳定 key 仍为 `opencode` |
| **Grok** | HTTP API (`cli-chat-proxy.grok.com`) + 本地 OAuth | 可监控 | 完整配额刷新 |
| **ZCode** | GLM Coding Plan 配额 API + 本地 / API Key 凭据 | 可监控 | 5 小时、每周、以及旧套餐每月 MCP 分开重置 |
| **自定义 YAML** | HTTP / CLI | 可监控 | 取决于 YAML plan |

### 参考 / TODO 条目

| 提供商 | 当前数据来源 | 能力 | 状态 |
|----------|-------------|------------|-------|
| **Kilo** | 仅扩展检测 | 占位 | TODO：尚未实现直接配额监控 |
| **Vertex AI** | Gemini CLI 配置检测 | 信息参考 | 仅作为认证模式参考；如需直接抓取 Vertex AI 配额仍是 TODO |
| **自定义 YAML (`source: placeholder`)** | 占位可用性检查 | 占位 | 仅作参考条目；改用 HTTP 或 CLI 数据源后才会参与配额刷新 |

## 技术栈

- **语言**: Rust（稳定工具链）
- **UI 框架**: [GPUI](https://crates.io/crates/fc-gpui)（`fc-gpui` v0.12，crate 名仍为 `gpui`）+ [`fc-ui`](https://crates.io/crates/fc-ui) v0.9 组件库（crate 名为 `fc_ui`）
- **异步运行时**: smol v2（后台刷新协调器）
- **HTTP 客户端**: ureq v3
- **日志**: fern + log（文件 + 标准输出，含 panic 钩子）
- **序列化**: serde + serde_json
- **PTY**: portable-pty（用于交互式 CLI 探测与回退）
- **通知**: UNUserNotificationCenter（macOS）/ notify-rust（Linux）
- **单实例**: interprocess（本地套接字）
- **自启动**: smappservice-rs（macOS）/ XDG 桌面文件（Linux）
- **D-Bus**: zbus v6（默认 runtime）用于 GNOME Shell Extension 进程间通信（仅 Linux）
- **GNOME Shell Extension**: GJS（GNOME JavaScript）— 原生顶部栏弹窗，通过 D-Bus 代理与主应用通信

## 快速开始

```bash
# 运行开发构建
cargo run

# 构建发布版本
cargo build --release

# 运行测试（标准命令）
cargo test --lib

# 可选：仅本地验证无 GPUI 的 lib 层
cargo test --lib --no-default-features

# 快速 Lint（无 GPUI 的 lib 层，匹配 PR CI 门禁）
cargo clippy --lib --no-default-features -- -D warnings

# 完整应用 Lint（匹配 App CI 门禁）
cargo clippy --lib -- -D warnings

# 格式化
cargo fmt
```

功能契约：

- 默认构建启用 `app` 功能，是 `cargo run` / `cargo build` 支持的应用程序构建路径。
- `--no-default-features` **不是**受支持的应用程序构建模式。仅保留用于无 GPUI 的 `lib` 检查/测试。
- `bananatray` 二进制目标明确需要 `app` 功能。
- CI 对 PR 和分支推送使用快速 lib clippy 和无 GPUI 测试作为门禁；App CI 还会针对 Rust、依赖和主题相关 PR，以及手动触发和每日定时任务，运行完整 app clippy、标准 app-feature 测试和 app 编译检查。

## macOS Bundle 与 DMG

### App Bundle

```bash
# 构建并组装 macOS .app 包
bash scripts/bundle.sh

# 在有 Apple Developer 签名身份时使用
export CODESIGN_IDENTITY='Apple Development: you@example.com (TEAMID)'
bash scripts/bundle.sh --skip-build
```

### DMG 创建

```bash
# 构建 .app 并创建 DMG（推荐）
bash scripts/bundle.sh --dmg

# 使用现有 .app 创建 DMG
bash scripts/bundle.sh --dmg --skip-build

# 使用现有 .app 创建 DMG，但不签名 DMG 文件本身
bash scripts/bundle-dmg.sh --skip-build --no-sign

# 安装 create-dmg 以获得更好的 DMG 样式
brew install create-dmg
```

**DMG 特性**：
- `bundle.sh --dmg` 提供本地一步打包；已组装 `.app` 的发布流程可直接调用 `bundle-dmg.sh`
- 自定义窗口大小和图标布局
- Applications 符号链接，支持拖拽安装
- 内置默认背景图片
- 可选自定义背景（`resources/macos/dmg-background.png`）
- 可选许可证显示（`LICENSE`）
- 代码签名支持（使用 `CODESIGN_IDENTITY`）
- 自动依赖检查与回退

**注意事项**：

- 如果未设置 `CODESIGN_IDENTITY`，脚本会回退到临时签名（`-`）用于本地测试。
- `bundle-dmg.sh --no-sign` 只跳过外层 DMG 签名，不会移除现有 `.app` 的签名。
- 打包脚本会拒绝未知参数和缺少值的参数，不再静默忽略。
- 在使用 Apple Developer 证书之前，请确认 macOS 将其识别为有效的签名身份：

```bash
security find-identity -v -p codesigning
```

- 如果预期身份未出现，请在 Keychain Access 中检查证书链和私钥。常见原因是 Apple WWDR 中间证书过期或缺少私钥。

## 发布

GitHub Release 由 tag 触发，并有意停在 draft release，等待维护者最终确认：

```bash
git tag v0.1.0
git push origin v0.1.0
```

`Release` workflow 会构建 Linux 和 macOS 包、上传校验文件，并保持未发布状态。请在 GitHub 检查草稿后手动发布。完整清单见 [docs/release.md](docs/release.md)。

## 配置

设置以 JSON 格式持久化存储：

- **macOS**: `~/Library/Application Support/BananaTray/settings.json`
- **Linux**: `$XDG_CONFIG_HOME/bananatray/settings.json`（默认 `~/.config/bananatray/settings.json`）

为额外的 Gemini 账号使用浏览器登录前，请将 Google **桌面应用** OAuth 客户端 JSON 保存为与 `settings.json` 同目录的 `gemini-oauth-client.json`，并将权限设为 `0600`。默认 Gemini CLI 账号和已包含完整客户端凭证的 CPA 账号无需此文件。详见 [Gemini 浏览器登录](docs/providers.md#gemini-浏览器登录)。

## 日志

运行时日志使用 `fern`，双输出（标准输出 + 文件）：

- **macOS**: `~/Library/Logs/bananatray/bananatray.log`
- **Linux**: `$XDG_STATE_HOME/bananatray/bananatray.log`（默认 `~/.local/state/bananatray/bananatray.log`）
- **覆盖**: 设置 `BANANATRAY_LOG_DIR=/path/to/dir` 可将日志写入自定义目录
- **日志级别**: 由 `RUST_LOG` 控制（默认：`info`）
- **轮转**: 按大小轮转，磁盘有硬上限（默认约 25 MiB）；通过 settings.json 的 `logging.{max_bytes,max_files}` 配置。详见 `docs/logging.md`。
- **格式**: `timestamp [LEVEL] target     message`

## 架构

高层模块边界：

- `application/` — Action-Reducer-Effect 管道及选择器
- `models/` — 核心数据类型和持久化设置（无 GPUI 依赖）
- `runtime/` — 共享前台状态、Effect 执行和上下文能力
- `bootstrap/` — 应用组合根和具体 shell 编排
- `ui/` — GPUI 视图和组件
- `refresh/` — 后台调度和刷新执行
- `providers/` — 内置/自定义提供商和 `ProviderManager`
- `dbus/` — D-Bus 服务，用于 GNOME Shell Extension（仅 Linux）；zbus 接口 + 信号桥接
- `platform/` / `tray/` — 操作系统集成和托盘生命周期
- `gnome-shell-extension/`（项目根目录）— GNOME Shell Extension（GJS）：PanelMenu.Button + D-Bus 代理 + 配额弹窗

关键设计决策：

1. **Action-Reducer-Effect** — UI 和后台事件变成 `AppAction`，Reducer 产生 `AppEffect`，由 `runtime/` 执行 Effect。
2. **GPUI 隔离** — 核心状态和领域逻辑保持在无 GPUI 的模块中；应用外壳位于 `feature = "app"` 之后。
3. **提供商可扩展性** — 提供商通过 `AiProvider` trait 公开身份、能力等级、可用性、刷新语义和可选的设置功能。
4. **后台刷新** — 刷新在 UI 线程之外运行，将稳定的结果语义报告回前台。

有关当前架构详情，请参阅 [docs/architecture.md](docs/architecture.md) 和 `src/` 下的模块 `README.md` 文件。
