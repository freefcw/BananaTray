# src/models/settings/

应用配置系统，按语义职责将设置分组为六个子结构体。

## 顶层结构

```
AppSettings
├── system: SystemSettings        - 系统行为
├── notification: NotificationSettings - 通知
├── display: DisplaySettings      - 显示/外观
├── logging: LoggingSettings      - 日志轮转/清理阈值（不在 UI 暴露）
├── quota: QuotaRules             - 全局额度状态/提醒阈值（按单位分组）
└── provider: ProviderConfig      - Provider 管理（含 app-managed credentials）
```

## 文件说明

### `mod.rs` — 结构定义 + ProviderConfig 核心逻辑

- **`AppSettings`** — 顶层设置结构体
- **`SystemSettings`** — `auto_hide_window` / `start_at_login` / `refresh_interval_mins` / `global_hotkey`
  - 关联常量 `DEFAULT_REFRESH_INTERVAL_MINS: u64 = 5`，供 `RefreshScheduler` 等模块引用，保持默认值单一来源
  - 关联常量 `DEFAULT_GLOBAL_HOTKEY`，作为首次启动和无效配置回退时的默认全局热键；值使用 GPUI 可回读的持久化格式
- **`NotificationSettings`** — `session_quota_notifications`（配额四类提醒总开关）/ `notification_sound` / `quota_usage_step_pct`（全局用量步长百分点，0 = 关闭）
- **`DisplaySettings`** - `theme` / `language` / `tray_icon_style` / `quota_display_mode` / `quota_card_style` / `quota_card_history_range` / `merge_history_charts` / `tray_popup` / 各 UI 开关。`quota_card_history_range` 决定托盘配额卡内嵌折线看近 24 小时还是配额当前周期；认不出周期的配额仍画近 24 小时，设置页不受影响。`quota_display_mode` 同时决定配额卡片和历史折线画剩余还是已用；纯余额没有已用，折线仍画剩余。默认剩余。`quota_card_style` 有线条 / 圆圈 / 迷你 / 双行 / 宽松 / 紧凑六种；后四种平时不画折线、点击条目 / 迷你卡才在该配额下方展开折线，`quota_card_history_range` 对它们同样生效——迷你卡给每条配额一张半高小卡，双行 / 宽松 / 紧凑把全部配额合成一张卡（行密度依次递减）。`merge_history_charts` 默认打开：设置页把单位和含义相同的历史折线画进同一张图；关掉后每条配额一张图。托盘不受这个开关影响。
- **`LoggingSettings`** - `max_bytes` / `max_files`；日志轮转与启动清理阈值，默认 5 MiB × 4 份（磁盘硬上限约 25 MiB）。不在 UI 暴露，仅在 settings.json 持久化；`#[serde(default)]` 保证旧配置无需迁移。详见 `docs/logging.md`
- **`QuotaRules`**（`AppSettings::quota`）— 全局额度状态/提醒阈值，按 `QuotaThresholdUnit` 分三组：百分比默认 50/20/10，货币默认 10/2/1，积分·额度默认 100/20/10（warning / critical / notify，全部为剩余值、inclusive `<=` 边界）。`AppSettings::effective_quota_rules(&ProviderId)` 叠加 Provider 覆盖后返回生效规则。
- **`ProviderConfig`** — `credentials` / `provider_layout` / `hidden_quotas` / `primary_quotas` / `quota_usage_steps` / `quota_threshold_overrides` / `quota_card_style_overrides`
  - `provider_layout` 是有序 Provider 偏好列表；数组顺序就是排序，每个 item 只保存稳定 `id`、`in_sidebar` 和 `enabled`
  - `in_sidebar: false` 的 item 保留在布局中，用于重新加入时恢复原位置；隐藏 Provider 始终为 disabled，启用 Provider 会自动将其加入 sidebar
  - `quota_usage_steps` 是 Provider 级用量步长覆盖（key = 稳定 `id_key`，无条目 = 跟随全局 `notification.quota_usage_step_pct`，显式 0 = 关闭该 Provider 的用量提醒）；`remove_provider_references()` 会一并清理
  - `quota_threshold_overrides` 是 Provider 级阈值覆盖（key = 稳定 `id_key`）：按单位整组覆盖，某单位为 `None` 即继承全局；值为 `Some` 即构成“自定义”身份，即使数值与全局相同也保留记录。`set_quota_threshold_override()` 传 `None` 清除该单位覆盖，三个单位全空时删除整条 entry；`remove_provider_references()` 会一并清理
  - `quota_card_style_overrides` 是 Provider 级配额卡样式覆盖（key = 稳定 `id_key`）：无条目 = 跟随全局 `display.quota_card_style`，有条目 = 该 Provider 单独使用指定样式（Bar/Ring/Mini/TwoLine/Cozy/Compact）。`AppSettings::effective_quota_card_style()` 解析生效值；`remove_provider_references()` 会一并清理
  - Provider 名称、图标、能力和运行时状态均从 Provider descriptor / `ProviderStatus` 计算，不复制到 settings
  - 旧版 `enabled_providers` / `provider_order` / `sidebar_providers` 在 `settings_store` 加载边界一次性迁移；缺失字段与显式空数组语义不同。仅在 `enabled_providers` 中启用、未出现在 `sidebar_providers` 的项会保持 enabled 并补进 sidebar（旧 Overview / refresh 不要求 sidebar 成员资格）；不要改成按 sidebar 成员强制禁用，否则会静默停止监控
  - `is_enabled()` / `set_enabled()` / `is_in_sidebar()` / `add_to_sidebar()` / `remove_from_sidebar()` / `register_discovered_custom_providers()` / `quota_usage_step()` / `set_quota_usage_step()` / `effective_quota_usage_step()`
- **`ProviderSettings`** — 扁平 key-value 凭证存储（`github_token`、`custom_token` 等），位于 `ProviderConfig::credentials`
  - 这里只存 BananaTray 自己管理的 provider token；Provider 真实可用凭证也可能来自外部配置文件、CLI 登录态或环境变量
- **`TrayPopupSettings`** — 托盘弹窗的持久化 UI 状态；当前包含 Linux 下用户拖动后的上次窗口位置
- 枚举：**`TrayIconStyle`**（Monochrome/Yellow/Colorful/Dynamic）、**`QuotaDisplayMode`**（Remaining/Used）、**`AppTheme`**（Light/Dark/System）

### 领域方法文件（ProviderConfig 的扩展 impl）

| 文件 | 职责 |
|------|------|
| `provider_config_ordering.rs` | Provider 排序逻辑：`ordered_provider_ids()` / `move_provider_to_index()`；数组位置是唯一排序来源 |
| `provider_config_quota.rs` | 配额可见性与总览主额度：`is_quota_visible()` / `toggle_quota_visibility()` / `primary_quota_key()` / `toggle_primary_quota()` / `visible_worst_status()` / `reveal_positive_extra_usage()`，按 `ProviderId` 存储，避免多个 custom provider 共享同一个 `custom` 可见性状态。隐藏的配额同时退出状态颜色和告警；超额用量余额卡余额 > 0 时自动取消隐藏。`primary_quotas` 只影响总览折叠态展示哪个配额（不设 = 最差配额优先），不参与状态颜色与告警；主额度被隐藏或配额消失时回退到最差配额 |
| `provider_config_sidebar.rs` | Sidebar 管理：`sidebar_provider_ids()` / `register_discovered_custom_providers()` / `add_to_sidebar()` / `remove_from_sidebar()` |

### `tests.rs` — 单元测试

覆盖所有配置方法（排序、可见性、sidebar、序列化/反序列化兼容性）。

## 持久化

配置通过 `settings_store.rs` 以 JSON 格式序列化到平台配置目录：

- macOS: `~/Library/Application Support/BananaTray/settings.json`
- Linux: `~/.config/bananatray/settings.json`

顶层 JSON 由 `settings_store::PersistedAppSettingsV1` 负责反序列化和默认值回填；缺失字段（或缺失的整个 section）从对应结构的 `Default` 回填，而非直接使用字段类型零值（例如 `auto_hide_window` 的语义默认是 `true`）。Provider 配置在该边界执行旧三字段到 `provider_layout` 的迁移，并区分缺失布局与显式空布局。回归测试锁定空 JSON、旧格式和新格式的兼容契约。

用量步长提醒的 JSON 形状：`notification.quota_usage_step_pct`（缺省 0 = 关闭）是全局步长百分点；`provider.quota_usage_steps`（缺省 `{}`，空时省略序列化）是 `{ "<id_key>": <step_pct> }` 覆盖表，无条目表示跟随全局、显式 `0` 表示该 Provider 单独关闭。清除覆盖即删除对应 map 条目，保存时同步从磁盘移除。两处 step 值均按数字宽松解析：手改写入越界值 clamp 到 100、负数按 0（关闭）处理；覆盖表中的非数字条目只丢弃该条（跟随全局），不破坏文件中的其它配置。

额度阈值的 JSON 形状：顶层 `quota` 节保存全局规则（`{"percentage"|"currency"|"amount": {"warning", "critical", "notify"}}`，全部字段必填）；`provider.quota_threshold_overrides` 是 `{ "<id_key>": {"percentage"?|...} }` 覆盖表。加载时缺失 section 或缺失单位组回落对应单位默认值；某单位组数值非法（非正数、非有限、顺序反转、百分比 warning > 100）只回落该单位，Provider 覆盖中非法的单位组按未覆盖处理（继承全局），不破坏其它配置。整组必须三字段齐全，不支持半组手写配置。全局与 Provider 覆盖在持久化层共用同一组字段形状（settings_store 内部的 `PersistedQuotaRuleGroups`）。

配额卡样式的 JSON 形状：`provider.quota_card_style_overrides`（缺省 `{}`，空时省略序列化）是 `{ "<id_key>": "Bar"|"Ring"|"Mini"|"TwoLine"|"Cozy"|"Compact" }` 覆盖表，无条目表示跟随全局 `display.quota_card_style`。逐条宽松解析：非法字符串 / 非字符串条目只丢弃该条（跟随全局），不破坏文件中的其它配置；清除覆盖即删除对应 map 条目，保存时同步从磁盘移除。

`system.global_hotkey` 持久化为 GPUI 可直接回读的字符串格式（如 macOS 上的 `cmd-shift-s`），
设置页中则通过键捕获控件展示为用户友好的快捷键标签。runtime 仍兼容读取旧版展示格式
（如 `Cmd+Shift+S` / `Cmd+S`），并会在成功注册后规范化回写。

若磁盘配置缺失该字段，会自动回落到 `DEFAULT_GLOBAL_HOTKEY`；若配置值本身无效，
启动阶段会回退默认值并修正磁盘；若配置合法但当前注册失败（例如冲突），则保留用户原值。
在 macOS 上，成功保存后的注册现在走系统级 `RegisterEventHotKey` 路径，而不是纯事件监听。
