# AGENTS.md

BananaTray — macOS/Linux system tray app for monitoring AI coding assistant quota usage. Rust (stable) + GPUI.

## RULES

### 文档同步

**核心规则**：每次任务结束前必须执行"文档影响评估"——不是机械匹配某个清单，而是做一次主动判断：

> "本次改动引入 / 修改 / 移除的信息里，有没有任何一条是**未来的维护者或用户会期望从文档里读到**的？如果有，对应文档现在是否仍然准确？"

如果答案是"有 / 不准确"，更新文档是任务的一部分，不是后续可选项。

下列文档位置是常见落点（**不是穷举，也不是判断依据**，只是提醒哪里容易被遗漏）：

- `AGENTS.md` Architecture Map — 顶层模块结构 / 责任边界
- 各子模块的 `README.md` — 该模块的公共 API、内部数据流、对外契约
- `docs/providers.md` — provider 行为契约，含错误处理 / fallback / 降级语义等用户可观察行为
- `docs/architecture.md` — 跨模块架构决策
- 新建 `src/` 下子目录时配套新建 `README.md`

判断不清时的倾向：**"是不是用户会问的问题，或接手的人会踩的坑？"** 只要答案偏是，就更新。

### 环境与构建

- **Read `AGENTS_local.md` first** — if the file exists in the project root, read it before running any commands. It contains machine-specific environment config (e.g. tool paths) and is git-ignored.
- **Lockfile before blame** — if build/test/check fails after dependency-related changes (especially patched git crates, new upstream APIs, or code that clearly expects newer dependency behavior), first run `cargo update` or targeted `cargo update -p <crate>` to refresh `Cargo.lock`, then judge whether the failure is a real source issue.

- **macOS 临时目录隔离** — 如果 `just ci-fast` 在 GNOME 翻译检查时报 `mktemp ... bananatray-i18n.XXXXXX.mo: File exists`，可用 `TMPDIR="$(mktemp -d /tmp/bananatray-verify.XXXXXX)" just ci-fast` 重跑，避免与上次失败留下的临时文件冲突，无需删除已有文件或跳过门禁。

- **拆分提交验证** — i18n 测试会扫描 `src/` 下的 Rust 文件，包含未跟踪文件；pre-commit 暂存未提交改动时不会移走未跟踪文件。新增 provider 尚未提交而对应 locale 被暂存隐藏时，会误报缺少翻译 key。使用只包含待提交快照的临时 worktree 验证和提交，避免后续改动干扰，不跳过提交钩子。

## Commands

```bash
cargo run                  # dev
cargo build --release      # release
cargo test --lib                        # tests (MUST use --lib, see below)
just test-settings-ui      # opt-in GPUI mock-window UI 回归（settings 用量/阈值），无真实配置 I/O
just test-popup-ui         # opt-in GPUI mock-window UI 回归（托盘配额卡放大前后高度与弹窗高度模型一致）
cargo clippy               # lint
cargo fmt                  # format
just ci-fast               # fast local gate, mirrors the main CI path
just release-verify        # release-oriented local verification wrapper
```

> **`cargo test --lib` is the standard test command.** 默认支持的应用构建路径始终带 `app` feature。该 feature 现在同时隔离托盘壳的运行时依赖（GPUI / fc-ui / 单实例 / 通知 / 自启动等）；`--no-default-features` 只保留给 `lib` 层局部验证，不是受支持的 app 构建契约。All GPUI glob imports (`use gpui::*`) are banned via CI check, so SIGBUS regressions are prevented. Provider secret/token previews must use the shared Unicode-safe masking helper; CI rejects direct literal byte slicing in `src/providers`.

> **History:** Before commit `2e36981` (2026-04-13), `use gpui::*` in files with `#[test]` caused rustc SIGBUS (stack overflow via syn recursive parsing). The glob import ban fully resolved this.

## Architecture Map

```
src/
  builtin_provider_manifest.rs — 内置 Provider 单一编译期清单，生成 ProviderKind 与 register_all
  main.rs                 — 只调用 `bananatray::run_app()` 的薄 binary（requires `app` feature）
  lib.rs                  — Crate root；持有唯一 app 模块图 / 启动入口，`runtime` / `tray` / `ui` / `theme` 和 app-only 平台适配器由 `app` feature 门控
  bootstrap.rs + bootstrap/    — Shell composition root, startup wiring, background bridge/event-source setup
                           workers/             — Refresh/custom-provider I/O/script-test/token-display foreground bridges and Linux D-Bus snapshot emission
                           event_sources/       — App shutdown, tray, global hotkey, and secondary-instance event registration
  application/           — Action-Reducer-Effect pipeline, pure app-domain logic, NewAPI 状态操作
                           selectors/           — GPUI-free ViewModel / D-Bus DTO / issue-report selectors
                           reducer/             — reducer domain slices; top-level reducer.rs only dispatches actions
  models/                — Core data types and settings domain models (GPUI-free)
                           settings/            — User preferences with nested sub-structures
  ui/                    — GPUI views, settings window, reusable widgets, concrete view factories and popup lifecycle entry points
                           views/               — Tray popup views (app_view, nav, panels, global_actions)
                           widgets/             — Reusable UI components, organized into sub-modules:
                             primitives/        — Atomic visual building blocks (icon, toggle, tooltip)
                             controls/          — Interactive controls (action_button, icon_button, segmented_control, stepper, cadence_dropdown, dropdown, history_retention_dropdown, hotkey_field)
                             display/           — Data display components (quota_bar, quota_ring, info_row, card, provider_icon)
                           settings_window/providers/ — Settings Providers tab sidebar/detail/picker/NewAPI/script provider form/token panels
                             detail/          — Provider detail panel shell, section renderers, quota visibility, editable-provider actions
  runtime/               — Effect executor, shared AppState, context capability abstraction, NewAPI 文件 I/O 适配
                           effects/             — GPUI-free CommonEffect executors by domain
  providers/             — AiProvider trait, built-in/custom providers, ProviderManager
  oauth/                 — GPUI-free OAuth 2.0 PKCE browser login, token refresh, and CPA-compatible JSON credential store (`auth/*.json`, 0600)
  refresh/               — Background refresh coordinator and scheduling
  history/               — Quota history: adopted samples, retention, chart series, SQLite
  dbus/                  — D-Bus service for GNOME Shell Extension (Linux only, `app` feature); zbus iface + signal bridge
  tray/                  — Tray popup lifecycle controller, command policy, activation state machine, observers, positioning, Linux popup behavior, icon management
  platform/              — OS integration; `paths` / `system` / log readers stay lib-safe, `assets` / `single_instance` / `notification` / `auto_launch` are app-only
                           gnome_detect.rs      — GNOME desktop + extension detection (Linux only)
  icons/                 — SVG assets
  utils/                 — Shared text/time/log helpers
  i18n.rs                — Locale detection and i18n configuration
  settings_store.rs      — Settings JSON persistence
  credentials_store.rs   — Key-source account secrets (credentials.json, 0600)
  timing.rs              — App-only cross-layer lifecycle timing policy for shutdown, persistence, and window opening
  theme/                 — GPUI theme tokens and window-appearance integration (`app` feature only)
gnome-shell-extension/   — GNOME Shell Extension (GJS); PanelMenu.Button + D-Bus proxy + quota popup
```

This map is intentionally high-level. File-level structure and public APIs live in each module's `README.md` and in `docs/architecture.md`.

## Key Constraints

1. **GPUI isolation** — GPUI proc macros crash `cargo test`. Pure logic lives in GPUI-free modules (`application/state.rs`, `models/`). The app shell and its runtime-only dependencies are behind `cfg(feature = "app")`; `--no-default-features` only exists for `lib`-layer checks/tests.
2. **Pure logic modules must NOT import `gpui`** — this is the testability boundary.
3. **`#![recursion_limit = "512"]`** is required in `main.rs` and `lib.rs` (GPUI macro expansion).
4. **Provider identity boundary** — built-in provider settings/state keys come from `ProviderKind::id_key()` via `ProviderId::BuiltIn` (e.g. `codex`, `windsurf`). `ProviderDescriptor.id` is a registration/dedup/source descriptor and may include suffixes such as `codex:api`; do not persist built-in settings under descriptor IDs. Custom providers persist their YAML `id` through `ProviderId::Custom`.
5. **Shell boundary** — `runtime` is the foreground kernel (reducer + effect execution + capability traits). Concrete shell orchestration belongs in `bootstrap` (settings window, tray icon, D-Bus handle, app/window dispatch facade). Do not reintroduce runtime-owned `SettingsView`, `DBusServiceHandle`, full-context dispatch, or generic shell manager/bridge services.

## Code Conventions

- `cargo fmt` + `cargo clippy`
- Comments in Chinese for domain-specific logic
- Providers return `ProviderError` variants (not raw strings)
- Primary log targets: `"app"`, `"tray"`, `"refresh"`, `"providers"`, `"settings"`, `"dbus"`, `"history"`; focused helper targets such as `"http"` / `"notification"` / `"single_instance"` may appear for subsystem diagnostics. `history` must not log sample detail or credentials.
- When a setting affects background refresh credentials, synchronize through `RefreshRequest::UpdateConfig`; providers read app-managed credentials from `ProviderExecutionContext`, and foreground settings UI state is not the refresh runtime state.

## Reference Docs

Detailed guides live in `docs/`:
- [docs/providers.md](docs/providers.md) — Provider table, AiProvider trait, step-by-step guide for adding a new provider
- [docs/architecture.md](docs/architecture.md) — AppState decomposition, refresh architecture, env vars, settings paths, testing coverage
