# src/application/

Action-Reducer-Effect 架构层，实现类 Elm/Redux 的单向数据流。**核心逻辑不依赖 GPUI**，全部可测试。

## 模块结构

### `state.rs` — 纯逻辑应用状态

包含所有 GPUI-free 的状态定义和计算逻辑：

- **`AppSession`** — 顶层会话状态，组合各子状态
  - `overview_expanded` — Overview 面板中展开显示全部配额的 provider id_key 集合。默认折叠，只活在本次进程内（不写 settings.json）；放在 session 而非 `AppView`，因为 macOS 每次关闭弹窗都会销毁 view。`is_overview_expanded()` / `toggle_overview_expanded()`
- **`ProviderStore`** — Provider 数据存储，提供 `find_by_id()` / `sync_custom_providers()` / `enabled_providers()` 等查询方法
  - `enabled_providers(&self, settings)` — 按设置顺序迭代所有已启用的 Provider，集中了 "custom_ids → ordered → filter enabled → find_by_id" 的公共遍历模式，供 `overview_view_state`、`AppSession::overview_card_rows`、`DBusQuotaSnapshot::from_session` 等多处复用。Overview 的窗口高度和窗口内容都必须走这里，否则两边对"谁被启用"的口径一旦分叉，就会出现死空白或提前滚动
- **`NavigationState`** — 导航状态（当前 tab、动画 generation）
- **`SettingsUiState`** — 设置窗口的临时 UI 状态（含刷新间隔 / 全局历史保留 / Provider 历史保留 / Provider 额度样式覆盖四个 dropdown 的开合态及 `close_dropdowns()` 统一收口方法、`provider_detail_tab`（可监控服务商详情的「配置 | 用量与历史」子页签，session 真源）、token 编辑目标、modal 状态机、脚本测试异步状态、全局热键错误及候选值回填）
- **`SettingsModalState`** — 设置页右侧面板的互斥模态状态机。把"添加 Provider 选择列表 / 账号新增与编辑 / 账号删除确认 / NewAPI 新增 / NewAPI 编辑回填 / 脚本 Provider 新增 / 脚本 Provider 编辑 / 移除二次确认 / 删除二次确认"这些原本散落的 bool/Option 字段折叠成单一 enum：
  - `Idle`、`AddingProvider`、`AccountForm { .. }`、`ConfirmingDeleteAccount { .. }`、`AddingNewApi`、`EditingNewApi(NewApiEditData)`、`AddingScriptProvider`、`EditingScriptProvider(ScriptProviderEditData)`、`ConfirmingRemoveProvider`、`ConfirmingDeleteNewApi`、`ConfirmingDeleteScriptProvider`
  - helper：`is_newapi_form()` / `is_script_provider_form()` / `is_adding_provider()` / `is_account_modal()` / `is_confirming_remove_provider()` / `is_confirming_delete_newapi()` / `is_confirming_delete_script_provider()` / `newapi_edit_data()` / `script_provider_edit_data()` / `form_identity()`
  - 互斥关系上升到类型层，reducer 不再需要 `set A = true; set B = false;` 的手工同步
- **`GlobalHotkeyError`** — 全局热键保存失败原因（空值 / 格式错误 / 缺少修饰键 / 预检冲突 / 注册失败）
- **`DebugUiState`** — Debug Tab 状态（选中的调试 Provider、下拉展开态、调试刷新与日志级别恢复）
- **`SettingsTab`** — 设置窗口 Tab 枚举
- **`HeaderStatusKind`** — 头部状态徽章类型（Synced/Syncing/Stale/Offline）
- **`provider_panel_flags()`** — 面板可见性规则（单一真理来源）
- **`compute_popup_height()`** — Provider 面板的弹窗高度计算（配额卡片 + 账户信息 / dashboard 行）。Overview 面板不走这里：它的高度取决于 session 内的展开记忆，由 `AppSession::popup_height()` 分派到 `overview_card_rows()` + `models::compute_popup_height_for_overview()`，展开/收起卡片时窗口在 `MAX_HEIGHT` 内跟随调整高度，超出部分走内容区滚动。`AppSession::popup_height()` 对已禁用的 active provider 直接返回 `MIN_HEIGHT`（确保启用引导卡不被迷你/合并卡最小高度压扁）；`Refreshing` 仅在当前样式可见配额总高度低于 `CARD_HEIGHT` 时按大卡位预留，避免多配额合并/迷你卡刷新时先缩窗再弹回。`overview_provider_renders_quotas()` 是 selector 与高度计算共用的状态契约：只有当前真正渲染配额内容的 Connected / 缓存 Error 卡片才按展开行数计高，Refreshing / Disconnected / informational 卡片始终按单行状态卡计高
- **`compute_header_status()`** — Provider 页头部状态文本计算；Dashboard 由 `AppSession::header_status_text()` 在已启用、可刷新的 Provider 中取最新成功刷新时间，避免单个失败 Provider 阻塞整体更新时间

测试目录：`state_tests/`（按域拆分，共享 fixture 在 `common.rs`）

### `action.rs` — 动作定义

- **`AppAction`** — 所有用户交互和系统事件的枚举（导航、设置变更、Provider 操作、调试等）
  - `SubmitNewApi(NewApiConfig)` 以领域配置对象承载完整表单提交；新增 NewAPI 字段只需扩展 `NewApiConfig`，不再同步修改 action 字段列表
  - `SaveGlobalHotkey(String)` 将 General Tab 捕获到的候选热键提交给 runtime 做预检、重绑和持久化
  - `*Finished` action（如 `NewApiSaveFinished` / `ScriptProviderDeleteFinished`）承接 runtime I/O 结果，reducer 统一决定状态回滚、通知、render 和 reload；两类保存完成 action 均携带 `request_id`，只有仍属于当前提交上下文的迟到失败才可恢复旧表单，避免覆盖用户已切换到的新表单或选中项
- **`SettingChange`** — 设置变更子枚举
- **`DebugNotificationKind`** — 调试通知类型

### `reducer.rs` / `reducer/` — 纯函数状态变换

- **`reduce_at(session, action, ReductionTime) → Vec<AppEffect>`** — 核心 reducer；顶层使用单个穷尽 match 直接解构 action 并调用对应领域函数，不再通过家族 dispatcher 的 `_ => unreachable!` 二次分派。新增 `AppAction` 变体时，编译器会要求补齐唯一分派入口
- **顶层 `reducer.rs` 只做单层穷尽 action 分发**，具体状态变换按领域拆到子 reducer：
  - `reducer/settings.rs` — 导航 / 设置窗口通用 UI 状态 / `SettingChange` / 全局热键 / 弹窗可见性；`SetGlobalQuotaThresholds` / `SetProviderQuotaThresholds` 先对 effective rules 变化做快照比对，仅当 Provider 当前有效额度单位的 `notify` 阈值实际变化时调用 `rebaseline_alerts`（只重建告警状态，不动步长累计），并发出 Render + Persist + PublishQuotaSnapshot（不发通知、不触发刷新）
  - `reducer/provider_sidebar.rs` — Provider 开关、设置页 Provider 选择、`SetProviderDetailTab`、token 编辑、sidebar 增删和排序；侧栏点选 / 打开指定 Provider 设置 / 添加到侧栏 / 移除后选中下一项都会把 `provider_detail_tab` 写回 `Settings`
  - `reducer/refresh.rs` — 手动刷新、刷新事件、Provider 热重载，以及热重载后的悬空引用清理
  - `reducer/newapi.rs` — NewAPI 新增 / 编辑 / 删除表单流与对应 effect 发射
  - `reducer/script_provider.rs` — 自定义脚本 Provider 新增 / 编辑 / 测试 / 删除表单流与对应 effect 发射
  - `reducer/debug.rs` — Debug Tab 操作、调试刷新、日志和调试通知
  - `reducer/shared.rs` — 跨子 reducer 共享的纯 helper，如 `build_config_sync_request()`、刷新能力判断、动态图标同步
  - `reducer/token_input.rs` — 可见 Token 面板的查询状态与请求编号；顶层在 action 分发后统一同步上下文，切换入口立即发查询、关闭 / 离开面板（含切到「用量与历史」子页签）使旧请求失效，保存凭证和 registry 更新重开查询；同轮重复 action 不产生重复查询。后台结果通过 `TokenInputStateResolved` 回填。查询只在设置窗打开、Providers 大 Tab、配置子页签、Idle/二次确认模态、且当前 Provider 是 TokenInput 时发起。
- **时间输入**：runtime 每次 dispatch 捕获一份 `ReductionTime`（epoch 毫秒 + 单调时钟），初始 action 与同步后续 action 共用该快照。历史采样、查询窗口、保留 cutoff 和成功刷新时刻都从此输入计算；reducer 与状态变换方法不自行读取时钟。测试辅助 `reduce()` 仅在 test 构建中提供固定时间。
- **Token 展示**：`TokenInputQueryState` 统一保存窗口可见性、请求编号和 `TokenInputLoadState`；只保存脱敏结果，不保存凭证副本或 manager 句柄。selector 输出 `Loading / Ready(TokenInputState) / Unavailable`，未完成的外部查询不能被当成缺少 Token；本地 override 可即时显示。低频复查保留上次已确认的展示，不打断编辑，也不与在途查询重叠。
- **窗口 / Debug 生命周期**：`SettingsWindowOpened` 标记窗口可见并清除旧 Token 编辑标记；`SettingsWindowClosed` 清理 Token 查询上下文；`DebugRefreshStarted` 把 runtime 捕获的原日志级别交回 reducer，且必须先于发送失败的完成 action 结算。view 构造和 effect handler 不直接写 `AppSession`。
- **Debug 刷新身份**：`DebugUiState` 额外保存活动刷新 Provider；完成事件按活动目标恢复日志级别，不依赖用户在刷新期间当前选中的下拉项。
- **历史读取身份**：`HistoryLoadRequest` / `QuotaHistoryLoaded` 透传 `HistoryScope::Settings | Popup`，每个范围内再用 `request_id + ProviderId` 匹配当前 Loading。相同编号的不同范围请求不能共享结果。
- **全局热键保存流**：`SaveGlobalHotkey` 不直接修改 `settings.system.global_hotkey`；reducer 发出 `ContextEffect::ApplyGlobalHotkey`，runtime 完成平台冲突 probe、注册和同步持久化后返回 `GlobalHotkeyApplyFinished`。只有保存成功时 reducer 才提交新值；持久化失败会恢复旧平台热键并保留旧设置。其中 macOS 使用 `RegisterEventHotKey` 的系统级注册路径。
- **账号实例管理**：`accounts.rs` 定义 `AccountWrite` / `AccountOAuthPayload` / `AccountError`；`reducer/accounts.rs` 根据 Provider 声明的授权方式（`OAuth` / `Key`）创建条目。OAuth 账号支持两条入口：应用内浏览器 PKCE 登录（`StartOAuthLogin` → `SettingsEffect::StartOAuthLogin` → `OAuthLoginFinished`）与手动 CPA JSON 导入（`SubmitAccount`）；顶层 `reduce_at` 保证任何离开或取消等待中 OAuth 表单的路径都自动发出 `SettingsEffect::CancelOAuthLogin` 立即释放本地回调端口。保存回执成功后登记/更新前台状态（替换已有 Key 或 OAuth 凭证时同步清除 `alert_engine` 基线），先同步 `UpdateConfig`，再刷新该账号。YAML reload 不覆盖前台账号实例。删除确认携带 `deleting` / `error` 状态，删除进行中不可取消；删除账号才清理持久引用、托管凭证（`credentials.json` 或 `auth/*.json`）和历史（若侧栏清空则切回 `AddingProvider`），移出侧栏仅停用并隐藏。写入或 OAuth 登录失败统一用 `AccountError` 表达；写盘回执到达时表单或确认态已离开则改发系统通知。
- **自定义 Provider 自动注册**：`SubmitNewApi` 保存时通过 `models::newapi_provider_id()` 计算 ID（含 user_id 维度，同站多账号为 `{slug}-{user}:newapi`）并预注册到统一 `provider_layout`；新增模式下身份（站点 + 账号）已被占用时拒绝保存并通知用户改用编辑，不静默覆盖 YAML；编辑模式下 Provider 身份始终来自 `SettingsModalState::EditingNewApi` 的原始 `base_url` / `original_filename` / `original_id`（编辑保持身份不变，不随 user_id 修改迁移），不信任 action payload 修改身份；YAML 生成和文件写入委托给 `NewApiEffect::SaveProvider`；runtime 回传 `NewApiSaveFinished` 后，reducer 再统一通知、reload 或回滚
- **NewAPI 删除 / 加载流**：`DeleteNewApi` 会先把 `SettingsModalState::ConfirmingDeleteNewApi` 恢复为 `Idle`，然后委托 `NewApiEffect::DeleteProvider` 执行磁盘删除；成功后立即删除 Provider layout item 和 hidden quota 引用并发出 `PersistSettings`，不等待 reload 才收敛。`EditNewApi` 委托 `NewApiEffect::LoadConfig` 读取 YAML，runtime 通过 `NewApiLoadFinished` 回填编辑态或失败通知
- **脚本 Provider 流**：`SubmitScriptProvider` 预注册 `{slug}:script` custom provider 到统一 `provider_layout` 并委托 `ScriptProviderEffect::SaveProvider` 写入脚本 + YAML；`TestScriptProvider` 只发送后台测试请求，不持久化，完成或排队失败都由 `ScriptProviderTestFinished` 回填结果；`EditScriptProvider` / `DeleteScriptProvider` 的磁盘 I/O 都在 runtime effect 中执行，并通过 `ScriptProvider*Finished` action 回到 reducer；YAML 删除成功即清理 settings 引用并持久化，即使 companion script 删除失败而返回 partial success 也不保留幽灵 Provider
- **异步完成校验**：删除完成 action 携带 `request_id`，仅在其与记录的请求号及 `ProviderId` 匹配时结算；加载结果仅在 modal 仍为对应 Provider 的 Loading 状态时回填，避免旧加载结果覆盖其他表单。
- **新增失败回滚持久化**：NewAPI / 脚本 Provider 新增保存失败时，reducer 移除统一 `provider_layout` item 及 hidden-quota 等全部持久引用后必须再次发出 `PersistSettings`，以更新后的 revision 覆盖可能已排队的旧 settings 快照，避免重启后恢复幽灵 Provider；编辑失败只恢复表单态，不修改持久设置

测试目录：`reducer_tests/`（按 settings / refresh / provider_sidebar / newapi / script_provider / debug 拆分）

### `effect.rs` — 副作用声明

- **`AppEffect`** — 两级副作用枚举（`Context(ContextEffect)` / `Common(CommonEffect)`）
  - `ContextEffect` — 需要 GPUI 上下文的 effect（Render / OpenSettingsWindow / OpenUrl / ApplyTrayIcon / ApplyGlobalHotkey / PublishQuotaSnapshot / QuitApp）。`PublishQuotaSnapshot` 让 Linux shell 在设置保存后即时向 D-Bus 推送当前快照，非 Linux 平台经 capability 默认实现为空操作
  - `CommonEffect` — GPUI-free 的领域路由 effect（Settings / Notification / Refresh / Debug / NewApi / ScriptProvider）
  - 领域子枚举：`SettingsEffect`、`NotificationEffect`、`RefreshEffect`、`DebugEffect`、`NewApiEffect`、`ScriptProviderEffect`
  - `From<ContextEffect>` / `From<CommonEffect>` / `From<领域子枚举>` trait impl — reducer 使用 `SubEnum::Variant.into()` 风格构造
- **`TrayIconRequest`** — 托盘图标请求类型（Static/DynamicStatus）

### `quota_alert.rs` — 配额提醒领域引擎

- **`AlertEngine`** — 接收统一的 `QuotaObservation` 快照，组合两个独立策略：阈值状态策略负责 Low / Exhausted / Recovered，`UsageProgressPolicy` 负责按百分点步长跟踪累计下降。策略共享同一份 effective `QuotaRules` 和 quota 快照，但各自维护状态。
- **`QuotaNotificationEvent`** — 通知领域事件（LowQuota / Exhausted / Recovered / UsageProgress）；前三者携带触发告警的 `QuotaInfo`，供通知 formatter 按单位输出真实剩余值（`$2.50` / `40.00` / `30%`）
- **`UsageProgress` 用量步长提醒**：按配置步长（百分点）跟踪最差剩余额度的累计消耗，达到步长时发一次提醒并把基线重置到当前余量（大步下降不连环触发）。规则要点：
  - 首次有效采样只建基线；余量回升、步长变化、旧告警发生时都重建基线，不补发
  - 同一次更新中 LowQuota / Exhausted / Recovered 优先于 UsageProgress
  - 纯余额（limit ≤ 0）quota 不参与用量采样；`hidden_quotas` 只影响显示不影响监测
  - `reset_usage(id)` / `reset_all_usage()` 只清用量基线；`remove(id)` 清全部跟踪状态
  - 旧告警 state 与用量基线独立演进；总开关关闭时 reducer 传 step=0，不累计用量
  - 通过设置页保存 app-managed 凭证且新值与已保存值不同时，重建该 Provider 的用量基线；保存相同值不重置
- 该模块只表达“应该发什么告警”，不关心 OS 通知如何发送

### `newapi_ops.rs` — NewAPI 保存操作纯函数

NewAPI 保存完成后由 reducer 调用的纯状态操作逻辑：

- **`rollback_newapi_edit()`** — 编辑模式失败回滚：从 config 重建 `NewApiEditData` 回填表单
- **`rollback_newapi_create_registration()` / `restore_newapi_create_form()`** — 新增模式失败时始终移除预注册 ID（而非写回 disabled）；仅当完成结果仍属于当前提交上下文时恢复空表单并回退 `selected_provider`
- **`newapi_save_notification_keys()`** — 根据保存成功结果选择通知 i18n key（partial / edit_success / save_success）
- **`newapi_save_failed_notification_keys()`** — YAML 写入失败并回滚表单后使用的失败通知 key。
- **`newapi_load_failed_notification_keys()`** — 编辑态 YAML 读取失败时使用的失败通知 key。

本模块为纯函数，不包含 I/O 或 GPUI 依赖。`application` 模块不经 `app` feature 门控（见 `src/lib.rs`），本模块随所有 lib 构建（含 `--no-default-features` 测试）参与编译并保留单元测试覆盖。

### `script_provider_ops.rs` — 脚本 Provider 保存操作纯函数

脚本 Provider 保存完成后由 reducer 调用的状态回滚和通知 key 选择：

- **`rollback_script_provider_edit()`** — 编辑模式失败时保留原表单数据和原文件名。
- **`rollback_script_provider_create_registration()` / `restore_script_provider_create_form()`** — 新增模式失败时始终移除预注册 provider；仅当完成结果仍属于当前提交上下文时恢复添加表单。
- **`script_provider_save_notification_keys()`** — 根据保存成功结果选择通知 i18n key（partial / edit_success / save_success）。
- **`script_provider_save_failed_notification_keys()`** — 脚本 / YAML 写入失败并回滚表单后使用的失败通知 key。

脚本执行和文件读写在 `runtime/effects/script_provider.rs` 中完成；provider reload、用户通知、表单回滚由 runtime 回传完成 action 后在 reducer 中声明为 effects。

### `selectors/` — 视图状态选择器

从 `AppSession` 中派生 ViewModel，供 UI 渲染使用：

| 文件 | 职责 |
|------|------|
| `mod.rs` | ViewModel 类型定义（含 `OverviewQuotaItem`）+ 公共 re-export（含 D-Bus DTO） |
| `tray.rs` | 弹窗面板 ViewModel（header / provider detail / nav / global actions） |
| `settings.rs` | 设置窗口 ViewModel（provider list / detail / available providers / 右侧面板 enum）；表单类 right pane 显式携带 `FormIdentity`，供 UI 判断输入缓存是否可复用 |
| `dbus_dto.rs` | D-Bus JSON DTO（`DBusQuotaSnapshot` 等）+ 格式化函数，跨平台可测试 |
| `debug.rs` | Debug Tab ViewModel（系统信息、日志捕获、调试刷新） |
| `format.rs` | 共享格式化函数（时间、百分比、quota 文本）；`format_quota_remaining_text()` 按单位输出剩余值供通知展示，`quota_display_view_state()` 按 effective rules 预计算 `status_level`，widget 不再自行判定 |
| `*_tests.rs` | 各 selector 的单元测试 |

`application/mod.rs` 只 re-export 当前 UI/运行时直接依赖的 selector API，避免把仅供 selector 内部或测试使用的类型持续暴露在根模块 facade 上。

## 数据流

```
User Event / Background Event
  → AppAction
    → reduce_at(&mut AppSession, action, time)
      → Vec<AppEffect>
        → runtime/ 执行 effects
          → 可选返回后续 AppAction（I/O completion / enqueue failure）
          → reduce_at(..., time) 继续处理完成事件
```

## 约束

- **不可导入 `gpui`** — 这是最核心的测试边界。所有类型必须是纯 Rust。
- **不可导入 `providers/`** — 避免 application → providers 的反向依赖。NewAPI 纯数据类型位于 `models/newapi.rs`，脚本 Provider 纯数据类型位于 `models/script_provider.rs`。
- **不可导入 `platform/notification` 承载业务规则** — quota 告警状态机留在 application，platform 只负责通知发送适配。
- Reducer 必须是**纯函数**（给定 state + action + time → 确定的状态变化与 effects），便于测试。
- CommonEffect handler 需要同步回到状态机时应返回后续 `AppAction`，不要直接修改 `AppSession`。
- Effect handler 不得在执行期间再次调用 `dispatch_*()`（重入保护）。
