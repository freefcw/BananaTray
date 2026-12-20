# Providers

本文件描述 BananaTray 当前的 provider 模型和扩展边界。

它关注的是“有哪些 provider、provider 必须返回什么语义、如何新增一个 provider”，而不是每个 provider 的具体目录结构或内部实现文件。

## Built-in Providers

当前内置 17 个 provider，外加 YAML 自定义 provider。

| Provider | 设置 / 配置里的稳定 key | 主要数据来源 | Capability | 备注 |
|----------|--------------------------|--------------|------------|------|
| Claude | `claude` | HTTP API + CLI fallback | `Monitorable` | 多 source 编排；CLI `Extra usage` 段金额形态（`$X / $Y`）为 `Credit`/Currency，`N% used` / `N% left` 形态为 `General`/Percentage，stable_key 均为 `extra-usage`。OAuth usage 响应额外解析两个可选块（仅 OAuth 路径，CLI fallback 不提供；请求携带 `?cedar_ember=1` 才会返回 `cedar_ember`）：`iguana_necktie` → 云端赠送额度（金额单位 USD，不除以 100；`resets_at` 为到期时间，已过期或 `locked_reason` 非空时隐藏，剩余为 0 的耗尽额度仍展示）；`cedar_ember` → 限额重置次数库存（`QuotaType::Count` 整数余额，`paused` / 未开始 / 已过期的 grant 不计入，单个 grant 异常只丢该条，合计 >50 或记录 >200 条视为异常整块丢弃）。服务端以 400/403 拒绝该 query 参数时去掉它重试一次 |
| Gemini | `gemini` | HTTP API | `Monitorable` | 读取 `~/.gemini/oauth_creds.json`；token 过期时调用 `gemini` CLI 刷新，若 CLI 后凭证文件未更新则返回 `SessionExpired` 并建议刷新 CLI 登录态，不再用旧 token 继续请求 |
| Copilot | `copilot` | HTTP API | `Monitorable` | 支持 token 输入面板；保存的 `github_token` 会通过 refresh `UpdateConfig` 同步到后台运行时 |
| ClinePass | `cline-pass` | HTTP API + 本地凭据 | `Monitorable` | 展示 5 小时滚动、周、月三类百分比限制；支持 BananaTray `cline_api_key`、`CLINE_API_KEY` 和 Cline `providers.json` 凭据；本地 OAuth 只读，不由 BananaTray 刷新或写回（refresh token 轮转归 Cline 所有，VS Code 扩展与 Cline CLI 共用该文件并在使用时刷新）；OAuth 过期时提示打开 Cline（扩展或 CLI）刷新登录或改用 API Key |
| Codex | `codex` | HTTP API + CLI fallback | `Monitorable` | 读取 `$CODEX_HOME/auth.json`（未设置时为 `~/.codex/auth.json`，与 `config.toml` 同一根目录），解析 OAuth `id_token` 填充 email/plan；刷新时自动轮转 `id_token` 并注入 `ChatGPT-Account-Id` 以支持多账号，刷新结果通过 Unix `0600` 的 sibling-temp 原子替换写回；`auth.json` 损坏时保留原文件并返回解析错误，不重建空文件，避免丢失 `OPENAI_API_KEY` 等其他字段；可通过同目录 `config.toml` 的 `chatgpt_base_url` 切换自托管 ChatGPT 网关；OAuth 出现 timeout / 网络错误 / 5xx 时自动兑底到 CLI，顺序为 `codex app-server` JSON-RPC → PTY `/status`（429 限流不 fallback，因 CLI 共用同一 token 会撞同一限流）。可兑换的限流重置（`rate_limit_reset_credits`）不是额度、积分或次数：有明细时在配额卡外展示重置类型、获取时间和到期时间；usage 只有 `available_count` 时再请求 `/wham/rate-limit-reset-credits`，独立超时为 1 秒；失败或超时只留数量说明，不触发 token 刷新或 CLI fallback，不画进度条。过期明细在展示时排除，缓存跨过到期时间后同样隐藏，且不会转成未知库存；时间按目标日期对应的本地时区偏移格式化。重置不进历史采样，也不参与额度告警。RPC fallback 能带上 `rateLimitResetCredits` 明细；PTY `/status` 没有这部分。Codex credits 是积分点数而非美元余额，使用 `QuotaType::Points` 与稳定 key `credit`，不显示 `$` |
| Kimi | `kimi` | HTTP API | `Monitorable` | |
| Amp | `amp` | CLI | `Monitorable` | 解析 `amp usage` 输出。2026-08-31 起 CLI 在 `--no-color` 下仍输出 markdown 加粗（`**Label:**`），统一剥离后再解析。订阅制按代际拆策略（见 `src/providers/amp/README.md`）：现行 `Amp <Plan> Tier: agent usage $20 of $20 remaining (100%), orb usage 750h of 750h ... remaining (100%)`（Amp CLI `0.0.1789200043` / 2026-09-12 起把 `Subscription` 改成 `Tier`；`Amp <Plan> Subscription:` 仍兼容 2026-08-31 ~ 2026-09-12 的 CLI，池名 `agent` / `orb`，进度条用括号百分比，绝对值原文透传到详情行）；2026-08-17 ~ 2026-08-31 的过渡格式（纯百分比、池名 `other`）与更早的 `Subscription <Plan>:` 格式仍保留兼容，预计 2026-11-30 / 2026-11-17 删除。两个独立月度池（`agent` = agent 调用额度、`orb` = 远程实例额度）拆成独立 quota，`QuotaType::General` 百分比模式，label 用 `QuotaLabelSpec::SubscriptionUsage { plan, pool }`，`pool` 保留 CLI 原文由 selector 按 locale 渲染（如 “Agent 用量” / “Orb 用量”）。Free 档为每日百分比重置配额（`Amp Free: <N>% remaining today (resets daily)`），`QuotaType::General` 百分比模式，label 保留原文 `Amp Free`，括号内的重置说明原文透传到卡片详情行；匹配不硬依赖 `today` 措辞。信用额度仍按 `Monthly credits: $X / $Y remaining` 解析为 `QuotaType::Credit`。零余额的 `Individual credits: $0 remaining` 跳过展示。已登录且至少一行配额格式被识别（即使因 `$0` 余额被全部跳过，如订阅到期、未购买信用额度）归类为 `NoData`，不误报 `ParseFailed`；一行配额格式都认不出仍报 `ParseFailed`，避免上游格式漂移被误读为"尚未开始使用" |
| Cursor | `cursor` | HTTP API + 本地数据 | `Monitorable` | 通过 bundled `rusqlite` 直接只读本地 `state.vscdb` token，不依赖外部 `sqlite3` 可执行文件；兼容 Cursor 新版 `cursor-safe-storage:v1` token：macOS 从 `Cursor Safe Storage` Keychain 只读取密钥，在本地解密 Chromium `v10` payload，旧版明文 token 仍兼容；请求 `usage-summary` 并归一化 `membershipType` 写入 `account_tier`；配额成功后补充 `account_email`：当同库明文 `cursorAuth/cachedEmail` 且 `stripeMembershipAuthId` / `cachedScopedProfile.authId` 与当前 `sub` 一致时直接采纳（0 额外网络请求，避免来源抖动误触身份守卫）；否则按需 best-effort 调用 `POST https://api2.cursor.sh/aiserver.v1.DashboardService/GetMe`（Bearer token + Connect JSON，3 秒超时，校验 `authId == sub`），失败且本地无明确 `authId` 冲突时再回退未校验的 `cachedEmail`；优先展示 Auto（自有模型）与 API（三方模型）两池百分比，另可附带 On-Demand / Team；dashboard 为 `https://cursor.com/dashboard/usage`。`membershipType = free` 且 `apiPercentUsed = 0` 时隐藏 API 池：free 档没有 included API usage（该额度只属于 Pro/Pro+/Ultra），上游仍会返回恒为 0 的 `apiPercentUsed`，展示它只会变成噪音。free 档一旦出现非零 API 用量（如开通 on-demand）仍照常展示，隐藏真实消耗比多一条 0% 更危险；付费档的 `apiPercentUsed = 0` 也照常展示，因为那是真实用量。free 档展示 `autoPercentUsed` 而非 `totalPercentUsed`，因为 `totalPercentUsed` 把 free 并不存在的 API 池的 0 一起合计，会明显低估实际用量（真实样本 auto 11% 对应 total 5.5%）。free 档另外不使用 `breakdown.total` 作为 limit 回退——它是 `included + bonus` 且会随用量增长，不是固定上限，所以 free 缺少 percent 字段时返回无数据错误，而不是展示漂移的 used/limit。On-Demand / Team 额度上游以 API cents 返回，`used`/`limit` 各除 100 转为美元后以 `Credit` 参与状态与通知判定 |
| MiniMax | `minimax` | HTTP API | `Monitorable` | |
| Kiro | `kiro` | CLI | `Monitorable` | Credits / Bonus Credits 显示为积分（`X.XX / Y.YY`），不带 `$` 前缀；底层 `QuotaType::Points` |
| Antigravity | `antigravity` | 本地 Hub Daemon + `agy` CLI | `Monitorable` | 独立编排 `hub -> cli`（已移除旧版 CCPA 直连与旧版 VS Code IDE 缓存回退）：优先通过 `~/.gemini/antigravity/daemon/hub_*.json` 校验存活 PID 并调用本地 `RetrieveUserQuotaSummary`（`forceRefresh: true`，单次 5s / 总预算 8s，HTTP 401/403 映射为 `AuthRequired`，跨平台），拿到配额后 best-effort 调用同端口 `GetUserStatus`（上限 2s）补充邮箱与套餐等级（`userTier.name` 优先）；无运行中 Hub 或失败时回退有界 `agy usage --json`（18s 超时，跨平台自动处理 `antigravity-unified` 凭证续期与 Google CCPA → AICode 路由），成功后 best-effort 调用 `agy login --status`（2s）补充邮箱，未登录返回 `SessionExpired`（建议跑 `agy` 登录），合法 JSON 上报非 `SUCCESS` 状态时归类为 `FetchFailed`；全失败时优先保留 `cli > hub` 的结构化认证错误或统一 `Timeout`。见 `antigravity-api.md` |
| Devin | `windsurf` | seat API + 本地服务 + 本地缓存回退 | `Monitorable` | provider facade 自己编排 `seat -> live -> cache`；seat API 的日 / 周配额优先，若 seat 缺周配额才用本地缓存补周配额。`planStatus.overageBalanceMicros` 是超额用量余额，单位为美元的百万分之一（字符串或数字均可）；换算后展示为无进度条的超额用量卡（`QuotaType::Credit`，稳定 key `extra-usage`）。字段缺失、负数或非有限值时不展示；`$0` 仍展示，托盘卡片上可点隐藏（隐藏后不参与状态颜色和告警），余额回到正数时自动重新显示。本地 cache 没有这个字段，`availablePromptCredits: -1` 也不是余额。用户可见来源显示为 Devin Cloud；`windsurf` 仍是兼容稳定 key。见 `antigravity-api.md` |
| Grok | `grok` | HTTP API + 本地 OAuth | `Monitorable` | 读取 `$GROK_HOME/auth.json` 或 `~/.grok/auth.json` 的 Grok Build session，请求 `GET https://cli-chat-proxy.grok.com/v1/billing?format=credits`；展示 SuperGrok / 订阅周池已用百分比。`creditUsagePercent` 缺省时，有 on-demand 上限用其比例，否则有账单窗口按 proto3 默认 0 展示 0%（不是无数据）。token 过期前会用 refresh_token 轮转并原子写回。这不是 xAI 开发者 API 预付积分，也不是 `XAI_API_KEY` |
| ZCode | `zcode` | HTTP API + 本地凭据 | `Monitorable` | 监控 GLM Coding Plan 的多条重置窗口，按 `unit` 区分而不是数组顺序：`unit: 3, number: 5` 为 5 小时会话，其它正整数小时数单独标成滚动窗口；`unit: 6` 为周窗口（`number` 为 1 或 7 都是同一条 7 天重置）；`unit: 5` 为月窗口（旧套餐的 MCP 次数）。积分套餐的 `CREDIT_LIMIT` 与旧套餐的 `TOKENS_LIMIT` 都走已用百分比，重置时间取 `nextResetTime`（epoch 毫秒；0 表示窗口未开始，不编造重置时间，秒级时间戳视为无效）。凭据顺序为 BananaTray `zcode_api_key`、`ZAI_API_KEY` / `GLM_API_KEY`、`~/.zcode` 明文 `apiKey`；不解密 ZCode 登录态，且跳过显式非官方 `baseURL` 的中转站 key。未固定网关时先请求 `api.z.ai`，认证或网络失败再试 `open.bigmodel.cn`。配额刷新成功后，对命中的同一网关 best-effort 调用 `GET /api/biz/customer/getCustomerInfo`（3 秒超时）补充 `account_email`（优先级：`email`（跳过 `@phone.local` 占位）→ `nickName` → `customerName` → `phoneNumber`，失败不影响配额）。端内「5 小时 / 每周重置卡」不在这个配额响应里，不展示库存。见 `src/providers/zcode/README.md` |
| Kilo | `kilo` | 占位 / 安装检测 | `Placeholder` | 只保留 provider 入口与环境检测，不参与正常刷新 |
| OpenCode Go | `opencode` | HTTP API + 本地凭据 | `Monitorable` | UI 展示名为 OpenCode Go；设置 / 状态稳定 key 仍为 `opencode`。读取 `~/.local/share/opencode/auth.json` 的 `opencode-go` / `opencode` API key，请求 `GET https://opencode.ai/zen/go/v1/usage`；展示滚动 5 小时 / 周 / 月已用百分比；仅监控 Go 订阅配额，不汇总壳内其它 BYO provider |
| Vertex AI | `vertexai` | Gemini CLI 配置检测 | `Informational` | 说明 Gemini CLI 的 Vertex AI 认证路径，本身不直接抓取配额 |

### Gemini 与 Vertex AI 的互斥契约

两者都读取 `~/.gemini/settings.json` 的 `security.auth.selectedType`（单值），因此**任一时刻至多一个可用**，另一个必然处于 `config_missing`：

- `oauth-personal` / `unknown` / 其他未识别值 → Gemini 放行（对未知值宽容，默认按 OAuth 处理），Vertex AI 报 `config_missing`（`Informational` 能力，UI 仅显示说明性面板，非错误态）。
- `vertex-ai` → Vertex AI 放行；Gemini 报 `config_missing`，文案指向 Vertex AI provider（用户是有意使用 Vertex AI，不引导其改用 OAuth）。
- `api-key` → Gemini 报 `config_missing`（不支持 API key，引导改用 OAuth 登录）。

这是有意设计而非缺陷：两个 provider 描述的是同一 CLI 的两种互斥认证模式。

## Custom Providers

自定义 provider 通过 YAML 声明，不需要新增 Rust 代码。

- 规范目录、Schema 和示例见 `custom-provider.md` 与 `docs/examples/`。
- 当前运行时只支持 `schema_version: 2`。旧版顶层 `source` / `parser` YAML 会在加载时自动迁移并写回；无法安全转换的文件会被跳过。
- 所有 step 都是 `source.type: placeholder` 的自定义 provider 会被标记为 `Placeholder`，仅保留展示入口和可用性检查，不参与正常刷新。
- 设置页 NewAPI 与自定义脚本向导都会生成普通 YAML；应用内保存 / 删除会显式触发 reload。
- BananaTray 生成的自定义 provider YAML 使用私密临时文件原子替换，Unix 上权限为 `0600`；脚本向导先提交不可变版本化脚本，再以 YAML 作为最终提交点。
- HTTP `headers` 在 YAML 加载阶段校验 name/value，非法请求头不会延迟到 refresh 时静默失败。
- 公共 HTTP 层只允许 `https`（回环地址除外），只跟随相同 origin（scheme / host / port）的 GET 重定向（自定义密钥头如 `X-Api-Key` 不会像 `Authorization` 那样被自动剥离），非 GET 请求不跟随重定向，响应正文有上限（见 `providers::common::MAX_EXTERNAL_PAYLOAD_BYTES`）。
- Provider HTTP 错误正文和 custom login 响应不得进入日志、`ProviderFailure.raw_detail` 或用户界面；公共 HTTP 层只传播状态码，登录诊断只记录操作阶段。
- `file_json_match` 的值不匹配时只暴露稳定位置 `path:json_path`；YAML 中的 `expected` 与文件内 `actual` 不得进入日志、`ProviderFailure` 或用户界面。
- 手工编辑 YAML 后通常需重启应用。

## Stable Provider Contract

每个 provider 都遵守同一组稳定边界：

- 提供身份与展示元数据
- 通过 `ProviderCapabilities` 提供能力层级（是否属于真正可监控 provider）和可选设置页交互能力
- 提供可用性检查
- 对 `Monitorable` provider 提供刷新能力（`AiProvider::refresh(ctx)` 默认返回 `NoData`，`Monitorable` provider 需要按需覆盖；`Placeholder` / `Informational` provider 无需覆盖）

### Provider Identity

当前有两层 provider 标识，不能混用：

- **设置 / 状态稳定 key**：内置 provider 使用 `ProviderKind::id_key()`，并通过 `ProviderId::BuiltIn(kind)` 进入 settings、refresh、sidebar、quota visibility 等状态；例如 `codex`、`windsurf`、`vertexai`。Devin 的稳定 key 仍是 `windsurf`，不要迁移为 `devin`。
- **Descriptor ID**：`AiProvider::descriptor().id` 用于 provider 注册去重和 source 描述，内置 provider 可能包含来源后缀，如 `codex:api`、`amp:cli`、`windsurf:api`。不要把它当成内置 provider 的 settings key。
- **自定义 provider ID**：YAML 的 `id` 会作为 `ProviderId::Custom(String)` 持久化，既是 descriptor ID，也是自定义 provider 的 settings/sidebar/order key。它必须全局唯一，且不得等于任何内置 `ProviderKind::id_key()`（如 `claude`、`codex`、`gemini`）；loader 和 manager 注册边界都会拒绝这些保留 ID。

内置注册会把 manifest 声明的 kind 显式传给 `ProviderManager`，并与实现的 `descriptor().metadata.kind` 校验。两者错配属于编程错误，构造 registry 时立即 panic，不能把实现静默挂到错误的持久化身份。`ProviderManagerHandle::default()` 只创建内置、纯内存 registry；磁盘自定义 provider 必须由生产组合根显式调用 `ProviderManager::load_default()` 后传入。

修改设置、排序、刷新请求或 D-Bus / selector 状态时，优先传递 `ProviderId`，不要在调用点手拼字符串。

实现层面的关键约束：

- provider 返回结构化事实，不直接拼 UI 文案。
- 错误统一返回 `ProviderError` 语义，而不是裸字符串。
- `AiProvider` 只承载 descriptor、availability 和 refresh 核心契约；settings/token UI 能力属于 `ProviderCapabilities`。`AiProvider` 与 `ProviderManager::refresh_by_id` 对 refresh/runtime 层返回 `ProviderResult<T>`；Kimi、MiniMax、Copilot 的领域 parser 也已采用该边界，格式错误的 payload 映射为 `ParseFailed`，缺少可展示配额映射为 `NoData`。其他底层或遗留 helper 仍可用 `anyhow` 保存技术上下文，但不能穿过 provider 边界。
- selector / UI 才负责把稳定语义格式化成当前语言。

## 账号实例与授权来源

模型：`Provider（怎么拉数据） × Token 来源（怎么拿 token）`。一个内置 Provider 的默认条目是隐式本机登录态；`settings.provider.accounts[]` 里登记的每条 `ProviderAccount` 是独立的监控条目（卡片 / 历史 / 告警 / 通知都按实例走）。

> **设置入口**：打开「设置 → 服务商 → 对应服务商 → 设置」，在「账号」卡片点「添加监控账号」，也可以从左侧 `+` 面板添加。对于 OAuth 类服务商（Codex / Claude / Gemini / Grok），可以直接点击「在浏览器中登录」完成应用内 OAuth PKCE 授权（等待期间支持一键「复制授权链接」贴入无痕窗或其他浏览器 Profile 登录不同账号），也可以粘贴或导入 CPA（CLIProxyAPI）兼容 OAuth JSON（支持直接粘贴内容或含引号/`file://` 的 `.json` 路径）；对于 API Key 类服务商，填写密钥后点「保存并刷新」。新账号单独启用、读取额度，无需重启，也不改变本机默认条目。OAuth 浏览器登录期间离开表单或关闭窗口会立即取消监听并释放本地回环回调端口；已提交的账号写入在后台进行，期间离开表单不会取消操作，失败时改用系统通知提示。
>
> 额外账号可以改名；OAuth 账号支持重新在浏览器中登录或导入新 CPA JSON 替换托管凭证，密钥来源可替换密钥（留空则保留）。授权方式创建后固定，要监控另一个身份请添加新账号。「从侧栏移除」仅隐藏和停用，保留设置和历史，可从 `+` 面板恢复；「删除监控账号」会清除本地记录、托管凭证文件（`auth/{provider}-{slug}.json` 或 `credentials.json` 对应条目）和历史，不退出外部 CLI，也不撤销远端会话。

- `ProviderId::Account(ProviderKind, slug)`：实例 id_key 为 `{kind}@{slug}`（如 `codex@work`）；slug 只允许 `[A-Za-z0-9._-]`，校验失败的条目在 `normalize_accounts` 加载时被丢弃。
- `AuthSource`（持久化，在账号记录上）：`OAuth` = BananaTray 托管的 OAuth 凭证，以 CPA（CLIProxyAPI）兼容单账号 JSON 存在 `<app_config_dir>/auth/{provider}-{slug}.json`（Unix `0600`、原子写入），**由 BananaTray 独立维护 access/refresh token 续期与轮转，不触碰外部 CLI 配置目录**；`Key` = BananaTray 托管密钥，值存 `credentials.json` 的 `entries["{id_key}"].token`，不落 `settings.json`；`{id_key}#token` 仅用于注入刷新快照。旧版已下线的 `config_dir` 条目在加载 `settings.json` 时宽容丢弃并记日志警告，不阻断启动。
- `ResolvedAuth`（运行时，挂在 `ProviderExecutionContext.auth`）：`LocalDefault`（默认探测链，行为与历史实现等价）/ `OAuthFile(path)` / `Token(value)` / `MissingToken`（声明了 Key 但存储缺失——**命名账号禁止回落本机探测链**，否则默认账号数据会混进别的账号）。provider 侧统一入口：`ctx.oauth_file()` / `ctx.managed_token()` / `ctx.managed_token_or(local)` / `ctx.require_token(what)` / `ctx.is_missing_token()` / `ctx.is_local_default()`。
- 每个 provider 用 `ProviderCapabilities::extra_auth_methods()` 声明它接受哪些非默认来源，未声明的配置在 `refresh_by_id` 被拒绝。
- 已接线：`codex` / `claude` / `gemini` / `grok` 支持 `OAuth`（应用内浏览器 PKCE 登录 + CPA JSON 导入，刷新走托管 JSON 文件，不回落本机 CLI / 配置目录）；`copilot` / `kimi` / `minimax` / `zcode` / `windsurf` 支持 `Key`（Devin Key 账号只走 seat API，本机 live/cache 属于当前桌面登录，不外借）。
- 账号实例不带默认账号的 `settings_capability`（token 面板读写的是默认账号的 credential key），用户可见名是 `display_label()`：`{display_name} · {label|slug}`。
- **身份守卫**：每个条目在首次成功刷新时把观测到的 `account_email` 绑定为身份基线；之后观测到不同身份视为"登录已切换"——该样本**不写历史、不触发配额告警**，并发送一次切换通知（持续切换不重复打扰），身份恢复后自动解除并恢复写入。拿不到远端身份信号的来源（纯密钥型）不参与守卫。守卫基线只在内存中维护：重新登录回原绑定的账号会自动解除；要**接受新身份继续记录**（或 provider 侧邮箱表示变化造成误报）时，重启应用后按首次观测重新绑定是唯一重置手段。
- 账号实例删除会连带清掉 `auth/{provider}-{slug}.json` 或 `credentials.json` 中对应实例的凭证并落盘；启动时也会按 `provider.accounts` 修剪 `credentials.json` 中已不存在的密钥以及 `auth/` 目录中的孤儿 OAuth JSON 文件（覆盖手改 `settings.json` 删除账号的路径）。

### Gemini 浏览器登录

在 Google Cloud 中下载你有权使用的 **桌面应用** OAuth 客户端 JSON，重命名为 `gemini-oauth-client.json`，将权限设为 `0600`。将文件保存在 BananaTray 配置目录的根目录，与 `settings.json` 放在一起。请勿放入会自动清理的 `auth/` 目录或提交到仓库。

- macOS 使用 `~/Library/Application Support/BananaTray/gemini-oauth-client.json`。
- Linux 使用 `$XDG_CONFIG_HOME/bananatray/gemini-oauth-client.json`，默认在 `~/.config/bananatray/` 下。

应用每次登录时读取 `installed.client_id` 和 `installed.client_secret`。缺少文件、格式错误或字段为空时，应用会在打开浏览器前提示修正配置。保存文件后直接重试即可。默认 Gemini CLI 账号不受此设置影响。

登录成功后，客户端凭证随账号保存在私有 CPA 文件中。刷新优先使用账号自带的完整凭证。导入文件缺少凭证时，请提供签发该令牌的同一客户端配置。已有字段与本机配置不符时，应用会停止本次续期，避免混用。更换客户端后需要重新登录才能切换已有账号。

## Provider Capability

`ProviderCapabilities::provider_capability()` 用来声明 provider 的产品语义层级，而不只是“能不能调用 `refresh(ctx)`”。

当前稳定层级：

- `Monitorable`
  - 真实可监控 provider。
  - 会进入启动 / 周期 / 手动 / Debug 刷新链路。
  - 设置页会显示刷新按钮、quota visibility 配置、“用量提醒”步长覆盖（步进器：跟随全局 / 0 = 关闭；按钮从 0 起可选 1–10 逐整数及 15–100 的 5 倍数档位；配置文件可保存并显示 0–100 任意整数，旧非整档值按原值显示，点按 `−`/`+` 时按步进规则对齐到相邻档位）和“额度状态与提醒阈值”覆盖（跟随全局 / 按单位自定义 warning / critical / notify 剩余值阈值）；阈值配置对 `SettingsCapability::None` 的可监控 provider 同样可见，`Informational` / `Placeholder` 不显示。
  - 状态色与告警按各单位的**绝对剩余值**判定（Credit → 货币、Points / 纯余额 → 原生额度、其余 → 百分比），不再换算成百分比。推论：总额本身小于默认 warning 阈值的小额池会长期显示 Yellow 且永远到不了 Green——例如 Kiro 免费档的 50 credits（Amount 默认 warning 100），或 \$5–\$10 的信用余额（Currency 默认 warning \$10）。这是阈值模型的预期语义（小额池本来就该被关注），不是故障；可在设置中按单位或按单个 Provider 调整阈值。
  - `ProviderManager::refresh_by_id(id, provider_credentials)` 在进入 `check_availability(ctx) → refresh(ctx)` 前会检查 `supports_refresh()`，非 `Monitorable` 直接返回 `NoData`。
- `Informational`
  - 说明型入口，用于解释认证路径、provider 关系或外部配置前提。
  - 不参与正常刷新。
  - UI 显示说明型空状态，不提供 retry / refresh 动作。
- `Placeholder`
  - 可被发现但当前无法直接监控的 provider。
  - 不参与正常刷新。
  - UI 保留 provider 入口，但不伪装成“可刷新只是刚好失败”。

## Settings Capability

Provider 可以声明自己的设置能力，UI 会按能力自动渲染对应交互。

当前稳定形态：

- `None`
  - 自动管理型 provider，没有额外交互设置。
- `TokenInput(...)`
  - 使用通用 token 输入面板。`resolve_token_input_state` 可探测外部凭证来源，但只能在后台执行；渲染只消费脱敏的内存快照。新面板 / 外部状态尚未就绪时，本地 override 可即时显示，否则明确显示正在查询，不能当成没有 Token；查询异常与确认没有 Token 也分开。进入面板、切换、保存 override、registry 更新触发查询，当前可见面板每 5 秒低频复查且不与在途查询或编辑重叠。结果按 Provider / 请求编号接受，旧结果不会应用；关闭面板后不回填。
- `NewApiEditable { base_url }`
  - 面向通过 NewAPI 表单创建的自定义 provider，允许在设置页继续编辑。
  - `base_url` 取自 YAML 的 `base_url`，设置卡片用它显示当前站点地址（可点击打开）。
- `ScriptEditable { interpreter }`
  - 面向通过自定义脚本向导创建的 `{slug}:script` provider，允许继续编辑脚本、解释器、测试和删除配置树 `scripts/` 目录内的 companion script 文件。
  - `interpreter` 取自 plan 首个 CLI 步骤的 `command`，设置卡片用它显示当前解释器。

后两个变体携带当前配置值，是为了让设置卡片能说明"这张卡管的是哪份配置"，而不是只给两个按钮。
取值在 `CustomProvider::settings_capability()` 内完成（无 I/O，读已加载的 YAML 定义），
经 `ProviderStatus.settings_capability` 流到 selector 快照，UI 不再自己回读 provider store。

重要边界：

- `provider.credentials` 只保存 BananaTray 自己托管的 token override。
- 某些 provider 的真实认证来源仍可能是外部配置文件、环境变量或 CLI 登录态。
- token / secret 预览脱敏必须复用 `providers::common::secret::mask_secret_preview`，不要在 provider 内直接用字节索引切片；CI / pre-commit 会检查 `src/providers` 中重新出现的危险固定切片写法。
- 设置页展示状态和后台刷新不是同一条调用栈：保存 token 后 reducer 会发送 `UpdateConfig`，后台 `RefreshCoordinator` 保存最新配置；执行单个 provider 刷新时，`ProviderManager::refresh_by_id` 会通过 `ProviderExecutionContext` 显式传入当前 `ProviderSettings` credentials。需要 app-managed override 的 provider 不应保存内部凭证快照，而应从 refresh context 读取。

## Error And Presentation Boundary

为避免 provider 越做越像 UI 层，当前约定保持为：

- provider 层负责：
  - 发现认证状态
  - 发起请求 / 调用 CLI
  - 解析响应
  - 在 facade 边界返回 `RefreshData` 或 `ProviderError`
- `ProviderError::to_failure()` / `error_kind()` 负责把 provider 错误映射为稳定失败语义和刷新状态分类
- selector 层负责把失败语义转换成最终展示文本
- 用量历史不由 provider 写入。reducer 采纳 `Success`、`Unavailable` 或 `Failed` 之后才采样；`Skipped*`、脚本 Run Test、Informational / Placeholder 不进历史库。失败会保存并标出，折线只用成功且能数值化的点。
- quota 标题和详情也走稳定语义：
  - 标题使用 `QuotaLabelSpec`（如 `Daily`、`Weekly`、`MonthlyCredits`、`Credits`）
  - 第四行详情使用 `QuotaDetailSpec`
- 百分比制配额通过 `QuotaInfo::from_used_percent()`、`from_remaining_percent()`、`from_remaining_fraction()` 或对应 `with_key_*` 构造器创建；provider parser 只负责读取原始字段，不应重新内联 `limit = 100`、`100.0 - remaining` 或 `fraction * 100.0`。

这样做的直接结果是：

- 切换语言不需要重新刷新 provider
- 离线 / 缓存状态也能被重新格式化展示
- provider 内部不会堆积越来越多的产品文案分支

## Adding A New Built-in Provider

新增内置 provider 时，优先遵循以下顺序：

1. 在 `src/builtin_provider_manifest.rs` 中添加新的 built-in provider 条目；`ProviderKind`、`id_key()` / `from_id_key()` 和内置注册都会从这份清单生成。
2. 选择最接近的 provider blueprint，而不是先发明新抽象。
3. 实现 provider 本体并返回稳定的元数据 / 刷新语义 / 错误语义。
4. 明确声明 `provider_capability()`；如果不是可监控 provider，不要继续伪装成“普通 refresh 失败”。
5. 如需设置页交互，声明合适的 `SettingsCapability`。
6. 在 `selectors/format.rs::display_source_label` 补上新 `source_label` 的分支和 `provider.source_label.*` 文案——漏了不会编译失败，设置页副标题会静默回落成「自定义」。默认来源由 `every_builtin_source_label_has_its_own_translation` 检查；刷新过程中切换出的来源由对应 provider 的 `dynamic_source_labels_have_their_own_translation` 检查，新增动态来源时把它加入该测试的清单。
7. 补上 icon、测试与文档。内置注册由 manifest 自动生成，不要再维护第二份注册表。

推荐同时查看：

- `provider-blueprints.md`
- `antigravity-api.md`（仅当你修改 Cognition-family provider）

## What This Doc Intentionally Avoids

以下内容不再作为这里的长期维护内容：

- 每个 provider 的实现文件路径
- 逐 provider 的内部模块树
- 某个 provider 当前恰好使用的临时 helper 细节

这些信息变化很快，更适合放在代码、模块 `README.md` 或专题文档里。
