# src/ui/settings_window/

设置窗口 UI 模块，独立窗口 + Tab 导航 + 双栏 Provider 管理。

## 文件说明

### 窗口管理

| 文件 | 职责 |
|------|------|
| `mod.rs` | **`SettingsView`** 主视图 + `build_settings_view()` 工厂 — 头部、Tab 导航栏、内容区路由；含 `TokenInputDraft`、`NewApiFormInputs`、`ScriptProviderFormInputs` 表单状态和 Debug 诊断快照管理；表单缓存按 modal identity 驱动重建，由 `bootstrap` 直接调用工厂，构造前派发 `SettingsWindowOpened` 清除旧 Token 编辑标记 |
| `components.rs` | 设置页共享布局基元（统一 20px 页边距、分区标题、卡片容器、分隔线，以及无彩色图标块的统一设置行 `render_setting_row` / `render_switch_row` / `render_segmented_row` / `render_stacked_segmented_row`） |
| `quota_usage.rs` | 用量步长步进器共享组件 — Alerts 全局入口与 Provider 详情覆盖入口复用；`[−] 每 N% [+]`，0 = 关闭、上限 100；配置文件可保存 / 显示 0–100 任意整数，非整档值按原值显示、点按按钮时按规则对齐。步进规则：递增 — 当前值 <10 时每次 +1，≥10 时对齐到下一个 5 的倍数（10→15、12→15）；递减 — 当前值 ≤10 时每次 −1（10→9，可一直减到 0 = 关闭），>10 时对齐到上一个 5 的倍数且不低于 10（12→10、100→95）。`selection: Option<u8>`（`None` = 跟随全局）+ `inherited_step`（Provider 入口传入全局值：跟随时弱化显示全局值，点 `−`/`+` 以生效值为起点创建覆盖，已覆盖时显示「恢复跟随全局」）。`render_provider_quota_usage_row` 嵌入 Provider 详情页的「提醒与状态阈值」卡片内：左侧标题 +「跟随全局 / 自定义」标签（与阈值行一致），右侧步进器与覆盖时的「恢复跟随全局」文字按钮（不用刷新图标，避免与详情页顶部刷新按钮混淆）。设置窗最小宽度 460（侧栏 160）下标题与控件 `flex_wrap`，避免约 148px 步进器挤出卡片 |
| `quota_thresholds.rs` | 额度状态与提醒阈值共享组件 — Alerts「额度状态与提醒」section 编辑全局 `QuotaRules`（卡片顶部附带四档颜色图例），Provider 详情页由 `append_provider_threshold_units` 与「用量提醒」行合并在同一张「提醒与状态阈值」卡片中，并按单位展示继承 / 自定义标签（由 selector 过滤为当前 Provider 实测额度所含单位 + 已配置覆盖的单位，无实测额度时展示全部三个单位）。`render_quota_thresholds_section` 的 Provider 分支只给 UI 测试包一层无标题卡片外壳，生产路径不走这层。全局默认态与 Provider「跟随全局」未编辑态均折叠为单行紧凑摘要（三档色点 + 阈值数值 +「编辑 / 自定义」按钮），仅在 Provider 已覆盖或点击「编辑 / 自定义」进入编辑态时原位展开四段区间条与比例尺。编辑时输入框原位替换区间块中的数值，取消 / 保存按钮位于区间条下方与提示同行（窄宽度换行右对齐）；编辑草稿由 view-local `QuotaThresholdDraft`（target + unit + 三个 `InputState`）承载，仅整组保存才派发 `SettingChange::SetGlobalQuotaThresholds` / `SetProviderQuotaThresholds` |
| `quota_ui_tests.rs` | Opt-in GPUI mock-window UI 回归测试（`#[cfg(all(test, feature = "ui-tests"))]`，运行 `just test-settings-ui` 或 `cargo test --lib --locked --features ui-tests ui::settings_window -- --test-threads=1`）— 真实渲染并点击步进器 / 阈值 section，经 `debug_selector` 定位断言布局与派发；只构造纯内存 AppState + no-op SettingsWriter，无真实配置 I/O |
| `form_ui_tests.rs` | 同门槛的表单校验回归 — NewAPI / Script Provider 表单的 `collect_*` 提交路径：必填 / 格式校验失败落到字段 state 的 `validation_error`，修正后复验清除；required 错误按稳定 `ValidationCode` 断言，不再依赖上游英文文案 |

### Tab 内容页

| 文件 | Tab | 内容 |
|------|-----|------|
| `general_tab.rs` | General | 系统与窗口（开机自启、自动隐藏窗口、全局热键）、数据与历史（刷新间隔、历史保留天数、清除全部历史）、开发者选项（调试标签页开关）与退出应用 |
| `display_tab.rs` | Display | 界面与菜单栏（主题、语言、托盘图标风格）、托盘弹窗布局（总览面板、导航栏样式、导航栏状态点、账户信息、仪表盘按钮、刷新按钮）、配额卡片与图表（额度显示模式、6 档额度样式采用堆叠分段控件适配 460px 最小窗宽、内嵌折线范围、合并历史折线） |
| `alerts_tab.rs` | Alerts | 桌面通知（额度通知总开关、用量提醒步长、通知声音；总开关关闭时子项弱化）与全局额度状态与提醒阈值 |
| `about_tab.rs` | About | 版本信息、系统信息、开源许可、贡献者、问题上报（GitHub Issue） |
| `debug_tab.rs` | Debug | 调试控制台：日志级别下拉选择、日志捕获、可滚动 Provider 下拉选择、单 Provider 刷新、通知测试、后台采集并可手动刷新的系统诊断快照 |

### Provider 管理（双栏布局）

`providers/` 子目录实现设置窗口的 **Providers** Tab：

| 文件 | 职责 |
|------|------|
| `providers/mod.rs` | 入口 — 双栏布局组装（sidebar + divider + right panel 切换），右侧表单 identity 由 selector 显式下发 |
| `providers/shared.rs` | Provider 表单/按钮共享基元（设置卡片外壳与统一卡片头、继承状态徽章、字段标签、输入框、只读字段、确认/取消按钮、字段级校验错误展示） |
| `providers/sidebar.rs` | 左侧 Sidebar — Provider 列表（拖拽排序、添加/删除按钮） |
| `providers/detail/` | 右侧详情模块 — shell、section renderer、配额可见性和 editable-provider actions；模块契约见 `providers/detail/README.md` |
| `providers/picker.rs` | 添加面板 — 可选 Provider 列表（从 sidebar 中排除已添加的），另提供添加监控账号和恢复隐藏账号的入口 |
| `providers/account_form.rs` | 账号表单 — 额外监控账号添加 / 编辑表单；OAuth 类服务商提供应用内浏览器 PKCE 登录、等待取消卡片与 CPA JSON 多行导入（`TextareaState`），Key 类提供密码输入；已有密钥不回填，密码草稿仅留在表单内 |
| `providers/token_input_panel.rs` | Token 输入面板 — 通用 Provider token 设置 UI；编辑草稿由 `SettingsView::begin_token_input()` 创建并在会话内复用 |
| `providers/newapi_form.rs` | NewAPI 表单 — 自定义 Provider 快速添加/编辑表单（name, url, cookie, user_id, divisor） |
| `providers/script_provider_form.rs` | 自定义脚本表单 — 编辑 provider 名称、解释器、超时和脚本源码；Run Test 后台解析 stdout JSON，保存后生成脚本文件与 `source.type: cli` YAML |

## 窗口交互流程

```
SettingsView::render()
  ├── render_header()      — 图标 + "Settings" + ✕ 关闭按钮
  ├── render_tab_bar()     — 水平 pill 导航（General / Providers / Display / Alerts / About / Debug?）
  └── content area         — 按 active_tab 路由到对应 Tab 渲染
        └── Providers Tab
              ├── sidebar          — 已添加的 Provider 列表
              ├── divider          — 竖线分隔
              └── right panel      — 多态切换：
                    ├── detail     — Provider 配置详情
                    ├── picker     — 添加新 Provider 选择
                    ├── account    — 额外监控账号表单（OAuth / CPA 导入 / API Key）
                    ├── newapi     — NewAPI 自定义 Provider 表单
                    └── script     — 自定义脚本 Provider 表单
```

## 约束

- 设置窗口和托盘弹窗是**不同的 GPUI 窗口**，可同时存在
- 设置窗口的异步调度与多显示器复用逻辑已迁至 `bootstrap::schedule_open_settings_window()`
- Token 查询由进入面板、切换 Provider、保存 override 和 registry 更新事件驱动：reducer 发 `SettingsEffect::ResolveTokenInputState`，runtime 在阻塞线程池执行，bootstrap 前台 pump 回投 `TokenInputStateResolved`。渲染只读 detail selector 的 `token_input`，区分查询中、已确认结果和暂时不可读；本地 override 即时显示，未完成外部查询不显示配置缺失引导。结果只匹配当前 Provider / 请求编号，关闭窗口或离开面板时失效，不在 view 保存凭证副本或 manager 快照。
- view-owned 定时任务只在可见 Token 面板每 5 秒派发一次复查 action，不读取凭证或执行 provider 方法；在途查询和编辑期间不重复查询，复查保留已确认展示。窗口销毁时定时任务取消，底层不可取消的读取自行完成，但不再回填已关闭的上下文。
- Token 输入框使用 view-local `TokenInputDraft` 复用 `InputState`，进入编辑时创建草稿，保存 / 取消 / 离开当前 provider 入口（含切到「用量与历史」子页签）时清理；凭证输入采用 Password 类型，界面与 AccessKit 值均只暴露掩码，保存仍使用原始内容。输入容器的键盘 wiring 统一走 fc-ui 官方 `input_state::wire_actions`（自带 `key_context("Input")` / `track_focus` / 全部编辑 action），不要手写 `on_action` 注册——手写版曾长期漏掉 enter/tab/escape 与 disabled 判空
- 当前表单为了保留 BananaTray 自定义外壳，直接使用 `wire_actions` 而不是 fc-ui 的 `Input` / `Textarea` 组件。官方组件提供的 AccessKit role / aria 语义不会从 `wire_actions` 自动继承，因此共享外壳统一调用 fc-ui 0.10 的 `input_field_semantics` / `textarea_field_semantics` 生成角色、标签、值、placeholder、disabled / required / invalid，再由 `apply_field_semantics` 安装；密码值只暴露掩码，Token 的 provider 特定 description 也随语义安装。新增自定义输入外壳必须复用这组官方 helper，避免退回无标签控件或另写一套语义映射。
- 所有 `InputState` / `TextareaState` 实体由 fc-ui 全局 `ThemeState` 提供光标 / 选区 / 占位色，该主题由 `sync_fc_ui_theme()`（`src/ui/fc_ui_theme.rs`）按用户主题偏好 + 系统外观同步安装，primary 覆盖为 BananaTray accent；修改主题链路时不要绕过它单独 `install_theme`
- 阈值编辑草稿 `QuotaThresholdDraft` 同样为 view-local：target 区分 Global / Provider(id)，渲染非归属目标区域时丢弃（切设置大 Tab / 切 Provider / 切到「用量与历史」子页签 / 离开 detail 都不会串草稿）；输入通过 `QuotaThresholds::parse` 与 reducer 共用同一套校验，错误内联展示。切子页签时 `DetailActionDispatcher::clear_drafts` 同时清 `TokenInputDraft` 与 `QuotaThresholdDraft`
- General Tab 的全局热键区域使用 view-local `HotkeyInputState` 做键捕获，`SettingsView` 额外维护一个已同步快照，避免成功保存前覆盖用户正在录制的候选值
- 真正的热键预检、重绑与错误回填仍由 `AppAction::SaveGlobalHotkey` → runtime effect 完成；设置页只会在当前候选值仍等于上次失败候选时显示 runtime 错误，避免把旧失败提示错误地挂到新录制结果上
- macOS 下该保存流现在会落到系统级 `RegisterEventHotKey` 注册，而不是旧的 `NSEvent` monitor 监听
- `NewApiFormInputs` 使用 fc-ui 的 `InputState`（单行输入）和 `TextareaState`（Cookie 等长文本多行编辑）；右侧面板 selector 会显式传入当前 form identity，同一 identity 复用输入实体，不同 identity 重建，避免跨 provider 串用旧草稿
- `ScriptProviderFormInputs` 同样使用 `InputState` + `TextareaState`，provider id 由名称生成并只读展示；编辑模式保留原始 YAML / 脚本文件名，避免保存时改名造成残留文件；缓存重建规则与 NewAPI 表单一致
- NewAPI / Script Provider 表单的**字段级校验走 fc-ui state 机制**（fc-ui 0.9.3+）：构造时在 `newapi_input` / `ScriptProviderFormInputs` 里配置 `validation_rules`（`required` / `custom_validator`），并开启 `validate_on_change` 即时复验；`collect_*` 提交前对全部字段 `validate()`（不短路），失败写入各 state 的 `validation_error`，由 `providers::shared` 的 `input_field_error` / `textarea_field_error` 读取并画红描边 + 字段下文案。fc-ui 0.10 起内置规则按稳定 `ValidationCode` 映射到 i18n key（`Required` → `common.validation.required`），不再匹配上游英文 message；`custom_validator` 使用 `ValidationError::custom`，其 message 构造时已本地化直接透传。新增表单字段按此接线，不要回退到静默 `is_empty()` 拦截
- Debug 环境诊断在进入 Tab 或点击刷新按钮时由后台执行器采集；`render_debug_tab()` 只能读取缓存，不得执行文件 metadata、外部命令等阻塞操作
