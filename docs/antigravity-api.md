# Cognition-family Providers

本文件说明 BananaTray 当前对 Antigravity / Devin 的共享实现方式。

它是专题参考文档，不是 provider 注册表的完整契约。对外稳定边界请以 `docs/providers.md` 为准。

## 当前定位

BananaTray 把 **Antigravity** 和 **Devin** 视为两个独立的 built-in provider：

- UI 中独立展示
- 各自拥有独立的 metadata、图标和可用性判断
- **Antigravity** 已完全升级至 standalone Hub + `agy` CLI 架构，独立实现于 `src/providers/antigravity/`，不再依赖 `codeium_family/`
- **Devin** 继续复用 `src/providers/codeium_family/` 的本地 source primitive，并在 `src/providers/windsurf/` 中维护自己的 seat API 与编排

## Stable Design

`codeium_family/` 负责 Devin 所需的本地 source primitive：

- 本地 language server 进程发现
- 本地接口调用
- 本地 cache fallback
- JSON / protobuf 解析

Devin 的 seat management API 位于 `src/providers/windsurf/seat_source.rs`。唯一跨 seat/cache 共享的 Devin 专属规则是纯 payload 语义：当 weekly percentage 缺失且 reset 仍在未来时，`quota_semantics.rs` 将其解释为本周期已耗尽。该 helper 不选择 source、不执行 fallback，也不合并结果。

source orchestration 目前明确分开：

- Antigravity：`hub -> cli (agy usage --json)`（跨平台支持 macOS / Linux，已移除旧版 CCPA 直连与旧版 VS Code IDE 本地回退）
- Devin：`seat -> live -> cache`

Antigravity 独立模块位于 `src/providers/antigravity/`：

- **共享配额摘要解析（`src/providers/antigravity/quota_summary.rs`）**：
  - 本地 Hub Daemon 与 `agy usage --json` 共用同一 `QuotaSummaryResponse` 解析与标签映射，确保跨源切换时 `stable_key`（带 group 前缀，如 `Gemini:gemini-weekly`、`Claude/GPT:3p-5h`、`Argon:gemini-argon-wtu-weekly`）连续不漂移；Pro 账户的 "Gemini 4 Argon" 先于 gemini 判短名，顶层 `buckets` 保留兼容兜底
- **本地 Hub Daemon（`src/providers/antigravity/hub_source.rs`）**：
  - Antigravity v2.42+（standalone hub 架构）将运行中的 `language_server` 发现信息写入 `~/.gemini/antigravity/daemon/hub_<port>.json`（含 `pid`、`httpPort` / `httpsPort`、`csrfToken`、`subclientType`）
  - 发现时限制单文件大小并校验 PID 存活（过滤 `pid == 0`、溢出 PID 与历史残留文件），优先选择 `subclientType == "hub"` 与最新 mtime 的候选，向本地 `http://127.0.0.1:<httpPort>/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary`（仅传输层失败时再尝试 `httpsPort` 自签 TLS）发送 `{"forceRefresh":true}` 与 `X-Codeium-Csrf-Token`
  - 单次请求上限 5 秒、整个 Hub 探测总预算 8 秒（与 `agy` CLI 的 20 秒预算合计不超过刷新调度器的 30 秒单飞红线）；HTTP `401 / 403` 映射为 `AuthRequired`，收到明确 HTTP 状态码后不再重打同一进程的备用端口；拿到配额后在剩余预算内 best-effort 调用同一端口的 `GetUserStatus`（上限 2 秒，实测约 4ms）补充账号邮箱与套餐名（`userTier.name` 优先，缺失时回退 `planStatus.planInfo.planName`），辅助查询失败不影响配额展示；延迟约数百毫秒、无子进程开销、跨平台且不触发 429；运行时 `source_label` 记为 `local api`。不记录 CSRF token 与错误正文
- **官方 CLI 源（`src/providers/antigravity/cli_source.rs`）**：
  - 调用有界 `agy usage --json`（18 秒超时，跨平台支持 macOS / Linux）：由官方 CLI 自行处理 `antigravity-unified` 凭证、OAuth 续期以及 Google CCPA → AICode 后端路由；检测到未登录 / 会话失效提示时返回 `SessionExpired`（建议跑一次 `agy` 登录）；合法 JSON 明确上报非 `SUCCESS` 状态或非空错误字段时返回 `FetchFailed`（不透传原始正文），避免误报 `ParseFailed`；拿到配额后 best-effort 运行 `agy login --status`（2 秒超时）提取当前登录邮箱，辅助查询失败不影响配额展示
- **统一编排与可用性（`src/providers/antigravity/mod.rs`）**：
  - `check_availability()` 检查是否存在存活本地 Hub 或 `agy` CLI 是否在 PATH 中
  - 刷新编排为 `hub -> cli` 两步；未运行/未安装类的 `Unavailable` / `CliNotFound` 仅记 `debug!` 降噪；全部失败时优先保留结构化认证错误（`CLI > 本地 Hub`），其次只要至少一路 `Timeout` 且另一路为 `Timeout` 或预期缺失则返回 `Timeout`，单路预期缺失时直接保留另一路的结构化 `ProviderError`

这意味着：

- 不要把 Devin 折叠成 Antigravity 的别名。
- 也不要把 Devin 的云端 fallback 反向塞进共享流程逻辑里。

## Refresh Path

当前 refresh 策略保持为：

1. Antigravity：优先尝试本地 Hub Daemon（5s/请求，8s 总预算），未运行或失败时回退官方 `agy usage --json`（20s）；全失败时优先保留结构化认证错误或 `Timeout`
2. Devin：优先尝试 seat API，失败时再尝试 live source，最后回退本地 cache
3. Devin 优先使用 seat API 返回的 daily / weekly quota；若 seat API 缺 weekly quota，则由 `windsurf/mod.rs` 继续用本地 cache 补 weekly quota。seat/cache 任一路径遇到“weekly percentage 缺失 + reset 在未来”时，都通过同一纯函数解释为 0% remaining。seat API 另把 `planStatus.overageBalanceMicros` 除以 1_000_000 展示为超额用量余额卡；cache 路径没有该字段，合并时保留 seat 上的这张卡
4. 所有来源都失败时，云端 `SessionExpired` / `AuthRequired` 优先保留结构化 reason 与 advice；其它组合返回包含三路诊断的 `FetchFailed`

本地 cache 回退之前会做两道陈旧检查：

- **mtime 闸**：`cache_source::read_refresh_data` 会遍历 cache DB 候选路径，选择第一份
  新鲜 cache。单个 DB 的新鲜度取 `state.vscdb`、`state.vscdb-wal`、
  `state.vscdb-journal` 三者中**最新的 mtime**作为 cache 实际活跃时间，超过
  `spec.cache_max_age_secs`（Antigravity / Devin 当前都是 3 小时）即视为该候选
  整体快照不可信，并继续尝试后续候选；所有存在的候选都陈旧时才返回 `Unavailable`。
  之所以要看 sidecar：VS Code/Electron 系 SQLite 走 WAL 模式，新写入先到 `-wal`，
  主 DB 文件 mtime 在 checkpoint 之前可能远落后；只看主文件会把"还在活跃写入"的
  cache 误判为 stale。
  mtime 在未来时（时钟漂移 / NTP 微调 / 文件被恢复），`FUTURE_MTIME_TOLERANCE_SECS`
  （当前 60s）以内按 fresh 处理避免断流；超过则视为异常返回 `Unavailable`，
  拒绝使用可能过期的缓存。
- **reset 闸**：单条 quota 的 `reset_at_unix` 已过 → 说明缓存为上一重置周期的旧数据，该条配额被过滤（不误报 100% 剩余）；若全部配额均已过期，则整体视为缓存失效返回 Unavailable / `no_data()`。

`cache_source::is_available()` 与 `read_refresh_data()` 共用同一道 mtime 闸，避免本地
quota cache source 在 `check` 说"可用"但 `refresh` 立刻失败。Devin 的
provider-level `check_availability(ctx)` 还会单独接受"存在 cache DB"这个更弱条件，因为
seat API 只需要从 DB 中读取 apiKey，不应该被陈旧 quota 快照阻断。

因此用户可见行为是：缓存"还新但部分配额到期"→ 自动归零；缓存"整体太老"→
直接 unavailable，由上层显示为无数据，而不是误报。Stale 错误信息会带上具体路径、
age、阈值与"打开 IDE 一次以刷新本地缓存"的行动建议。

这里的关键不是“两个 provider 完全相同”，而是“它们共享同一套本地 source primitive，但各自保留自己的 orchestration 边界”。

## Stable Difference Dimensions

当前真正稳定、值得文档化的差异维度只有这些：

- provider 身份与展示名
- 本地 cache DB 配置目录相对路径
- auth status key 候选
- 进程参数 / 路径 marker
- dashboard URL
- 本地 cache 最大可信年龄（`cache_max_age_secs`）

本地 cache DB 路径会按平台解析：macOS 使用
`~/Library/Application Support/<provider>/...`，Linux 使用
`$XDG_CONFIG_HOME/<provider>/...`（通常是 `~/.config/<provider>/...`）。
language server 进程发现同样同时覆盖 macOS 的 `language_server_macos*`
和 Linux 的 `language_server_linux_*`。

如果未来还有差异，应优先继续加到 spec，而不是复制整套 provider 实现。

## Runtime Validation

当你修改 Codeium-family 实现后，建议在本机做一次运行时校验：

```bash
cargo run -- debug-codeium-family all
cargo run -- debug-codeium-family devin
cargo run -- debug-codeium-family windsurf  # legacy alias
```

这个命令适合检查：

- cache DB 候选路径是否存在
- 关键 key 是否存在
- 进程 marker 是否仍能识别
- 端口 / csrf token 是否还能提取
- endpoint 提示是否合理

## Known Limits

- 本地服务的参数格式和 marker 可能随上游版本变化。
- 本地 cache key 名称可能因产品版本变化而漂移。
- 本地 HTTPS endpoint 可能使用自签证书。
- Devin seat API 依赖本地 auth status 中的 `apiKey`，当前优先读取 `windsurfAuthStatus`，并兼容未来可能出现的 `devinAuthStatus`；请求体里的版本号使用本机安装版本的最佳努力探测，探测不到时不发送版本字段。
- cache fallback 只能反映本地已缓存的数据，不保证和实时服务完全一致；单条额度的 reset 时间已过时，不会据此推断“100% 剩余”，而是视为不可用。Devin seat API 省略 `weeklyQuotaRemainingPercent`、但仍给出未来的 `weeklyQuotaResetAtUnix` 时，表示当前周额度已耗尽，应用会继续展示 Weekly 为 0% 剩余；没有有效 reset 时间时不作此推断。超额用量余额只来自 seat API 的 `overageBalanceMicros`，本地 cache 补周配额时带不上这张卡。

## Maintenance Rule

如果你只是新增一个普通 provider，不需要读这份文档。

只有在以下场景才需要同步更新这里：

- 修改 `codeium_family` 共享层边界
- 修改 Antigravity / Devin 的差异建模方式
- 修改 provider facade 的 source orchestration 顺序
- 修改运行时校验命令或关键诊断入口
