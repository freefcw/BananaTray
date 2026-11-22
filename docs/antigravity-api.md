# Cognition-family Providers

本文件说明 BananaTray 当前对 Antigravity / Devin 的共享实现方式。

它是专题参考文档，不是 provider 注册表的完整契约。对外稳定边界请以 `docs/providers.md` 为准。

## 当前定位

BananaTray 把 **Antigravity** 和 **Devin** 视为两个独立的 built-in provider：

- UI 中独立展示
- 各自拥有独立的 metadata、图标和可用性判断
- 共享一套底层 Cognition-family 实现

共享的本地 source primitive 位于 `src/providers/codeium_family/`，具体 provider facade 分别位于 `src/providers/antigravity/` 和 `src/providers/windsurf/`。

## Stable Design

共享层只处理长期稳定的本地共性：

- 本地 language server 进程发现
- 本地接口调用
- 本地 cache fallback
- JSON / protobuf 解析

Devin 的 seat management API 不再放在共享层，而是收回到 provider 自己的模块 `src/providers/windsurf/seat_source.rs`。`codeium_family` 只暴露本地 source primitive，Devin facade 自己决定何时插入 seat API。

唯一跨 seat/cache 共享的 Devin 专属规则是纯 payload 语义：当 weekly percentage 缺失且 reset 仍在未来时，`quota_semantics.rs` 将其解释为本周期已耗尽。该 helper 不选择 source、不执行 fallback，也不合并结果。

provider facade 负责两类东西：

- 产品身份与静态差异
- source orchestration

静态差异继续通过 spec 表达，包括：

- provider kind 与展示元数据
- `ide_name`
- cache DB 相对系统配置目录路径
- auth status key 候选
- 进程识别 marker
- provider-specific unavailable message

source orchestration 目前明确分开：

- Antigravity：`cloud -> live -> cache`（macOS；Linux 无云端源，为 `live -> cache`）
- Devin：`seat -> live -> cache`

Antigravity 的云端源位于 `src/providers/antigravity/cloud_source.rs`，不属于 `codeium_family` 共享层：

- 读取 agy CLI 存在 macOS Keychain 的凭证（`go-keyring-base64:` 前缀 + base64 JSON）
- access_token 约 1 小时过期，过期是常态；过期时先跑一次非交互 `agy models` 触发 CLI 用自持 refresh_token 续期并重读 Keychain，续期后仍无有效 token 才返回 `SessionExpired`（建议跑一次 `agy` 登录）并继续尝试本地源。BananaTray 不持有 refresh_token，也不直接写 Keychain；`security` 查询和 `agy models` 分别限制为 5 秒和 15 秒，避免阻塞刷新 worker
- 调用 `daily-cloudcode-pa.googleapis.com`：正常路径先通过 `loadCodeAssist` 读取账户对应的 `cloudaicompanionProject`，再把 `project` 传给 quota summary API；project discovery 失败时仍用空请求体尝试 summary，避免辅助步骤阻断原本可用的账号。该端点限流激进，summary 撞 429 后本地冷却 30 分钟，冷却期内直接跳过云端源
- Google 后端按 User-Agent 门控 `retrieveUserQuotaSummary` 返回的 quota 组：裸 `antigravity` 或 `antigravity/cli/<低版本>` 只返回 "Claude and GPT models" 组，`antigravity/cli/>=1.3.x` 才返回全部组；门控命中时响应仍是 200，只是静默少组。因此请求发送 `User-Agent: antigravity/cli/<version> (aidev_client)`，版本号从本机 `agy --version` 探测（5 秒有界，进程内缓存）；探测失败或本机版本低于门控下限时按已知可用版本 `1.5.1` 声明，如实发送旧版本会命中同样的组门控。该观察行为不是 Google 公布的稳定协议保证
- 远端响应使用顶层 `groups`；每组（如 "Gemini Models" / "Claude and GPT models"）共享 `weekly` + `5h` 两个 bucket，剩余额度来自 bucket 顶层的 `remainingFraction`。Pro 账户还有第三组 "Gemini 4 Argon"（仅 weekly bucket `gemini-argon-wtu-weekly`），组短名须先判 argon 再判 gemini，否则会和 Gemini Models 组出同名卡片标签。顶层 `buckets` 字段保留为旧形状兜底；stable_key 带 group 前缀，避免两组同名 window 互相覆盖显示状态。不要把本地 language server RPC 的 `response.groups` 包装直接套到该远端响应上
- 云端源可用性只看 Keychain token 是否存在；Keychain 首次读取可能触发系统授权弹窗，属预期行为

这意味着：

- 不要把 Devin 折叠成 Antigravity 的别名。
- 也不要把 Devin 的云端 fallback 反向塞进共享流程逻辑里。

## Refresh Path

当前 refresh 策略保持为：

1. Antigravity：优先尝试云端 quota API（macOS，读 agy Keychain token；请求带版本化 `User-Agent: antigravity/cli/<version>`，429 冷却期内跳过），失败时尝试 live source，最后回退本地 cache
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
cargo run -- debug-codeium-family antigravity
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
