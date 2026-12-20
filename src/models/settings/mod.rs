use super::auth::ProviderAccount;
use super::provider::{ProviderId, ProviderKind};
use super::quota::{
    QuotaInfo, QuotaRuleOverrides, QuotaRules, QuotaThresholdUnit, QuotaThresholds,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

// ============================================================================
// 子结构体定义（按语义职责分组）
// ============================================================================

/// 系统行为设置
///
/// 容器级 `#[serde(default)]`：缺失字段从 `SystemSettings::default()` 回填（而非
/// 字段类型零值——`auto_hide_window` 的语义默认是 true）。旧配置无需迁移，
/// 未来新增字段即使忘加字段级属性也不会导致整个文件反序列化失败。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemSettings {
    pub auto_hide_window: bool,
    /// 开机自启动
    #[serde(default)]
    pub start_at_login: bool,
    /// 自动刷新间隔（分钟），0 表示禁用自动刷新
    pub refresh_interval_mins: u64,
    #[serde(default = "default_global_hotkey")]
    pub global_hotkey: String,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            auto_hide_window: true,
            start_at_login: false,
            refresh_interval_mins: Self::DEFAULT_REFRESH_INTERVAL_MINS,
            global_hotkey: default_global_hotkey(),
        }
    }
}

impl SystemSettings {
    /// 默认刷新间隔（分钟）— 供 RefreshScheduler 等模块引用，保持单一来源。
    pub const DEFAULT_REFRESH_INTERVAL_MINS: u64 = 5;
    /// 默认全局热键，使用可回读的持久化格式保存。
    #[cfg(target_os = "macos")]
    pub const DEFAULT_GLOBAL_HOTKEY: &'static str = "cmd-shift-s";
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub const DEFAULT_GLOBAL_HOTKEY: &'static str = "super-shift-s";
    #[cfg(target_os = "windows")]
    pub const DEFAULT_GLOBAL_HOTKEY: &'static str = "win-shift-s";
}

/// 日志轮转 / 清理配置（不在 UI 中暴露，仅 settings.json 持久化）。
///
/// 阈值默认值与 `platform::logging` 中的常量保持一致；缺失字段通过
/// 容器级 `#[serde(default)]` 回填，保证旧 settings.json 无需迁移即可加载。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LoggingSettings {
    /// 单个日志文件大小上限（字节），超过即轮转。0 表示禁用轮转。
    #[serde(default = "default_log_max_bytes")]
    pub max_bytes: u64,
    /// 保留的轮转文件份数（不含当前活跃文件）。
    #[serde(default = "default_log_max_files")]
    pub max_files: usize,
}

impl Default for LoggingSettings {
    fn default() -> Self {
        Self {
            max_bytes: default_log_max_bytes(),
            max_files: default_log_max_files(),
        }
    }
}

/// 默认单个日志文件上限：5 MiB。
const DEFAULT_LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// 默认保留轮转份数（1 活跃 + 4 轮转 = 5 文件）。
const DEFAULT_LOG_MAX_FILES: usize = 4;

fn default_log_max_bytes() -> u64 {
    DEFAULT_LOG_MAX_BYTES
}

fn default_log_max_files() -> usize {
    DEFAULT_LOG_MAX_FILES
}

/// 通知设置（容器级 `#[serde(default)]` 语义见 `SystemSettings`）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    /// Session 配额变更通知
    #[serde(default = "default_true")]
    pub session_quota_notifications: bool,
    /// 通知是否带声音
    #[serde(default = "default_true")]
    pub notification_sound: bool,
    /// 全局用量步长提醒（百分比），0 表示关闭
    #[serde(default, deserialize_with = "deserialize_step_pct")]
    pub quota_usage_step_pct: u8,
}

/// settings.json 可被手改：step 写入越界 / 负数 / 非整数时宽松解析并 clamp 到
/// 0..=100（0 = 关闭提醒），避免单个非法字段让整个设置文件回退默认值。
fn deserialize_step_pct<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<f64>::deserialize(deserializer)?;
    Ok(match raw {
        Some(value) if value.is_finite() && value > 0.0 => value.round().min(100.0) as u8,
        _ => 0,
    })
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            session_quota_notifications: true,
            notification_sound: true,
            quota_usage_step_pct: 0,
        }
    }
}

/// 显示/外观设置（容器级 `#[serde(default)]` 语义见 `SystemSettings`）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    pub theme: AppTheme,
    /// 界面语言（"system" 表示跟随系统，"en" / "zh-CN" 等为具体语言）
    #[serde(default = "default_language")]
    pub language: String,
    /// 托盘图标风格
    #[serde(default)]
    pub tray_icon_style: TrayIconStyle,
    /// 额度显示模式：剩余 or 已用
    #[serde(default)]
    pub quota_display_mode: QuotaDisplayMode,
    /// 配额卡全局默认样式（线条 / 圆圈 / 迷你小卡 / 双行 / 宽松 / 紧凑）；
    /// 可被 `provider.quota_card_style_overrides` 按 Provider 单独覆盖。
    #[serde(default)]
    pub quota_card_style: QuotaCardStyle,
    /// 配额卡内嵌折线的时间范围：近 24 小时或配额自己的当前周期。
    #[serde(default)]
    pub quota_card_history_range: QuotaCardHistoryRange,
    /// 设置页历史图是否把单位相同的配额画在一张图里。托盘仍是每张卡一条线。
    #[serde(default = "default_true")]
    pub merge_history_charts: bool,
    /// 是否在工具栏显示 Dashboard 按钮
    #[serde(default = "default_true")]
    pub show_dashboard_button: bool,
    /// 是否在工具栏显示 Refresh 按钮
    #[serde(default = "default_true")]
    pub show_refresh_button: bool,
    /// 是否显示 Debug 标签页
    #[serde(default)]
    pub show_debug_tab: bool,
    /// 是否在 Provider 面板显示账户信息卡片
    #[serde(default = "default_true")]
    pub show_account_info: bool,
    /// 是否在托盘弹窗显示 Overview 总览面板
    #[serde(default = "default_true")]
    pub show_overview: bool,
    /// 顶部导航栏 Tab 展示风格
    #[serde(default)]
    pub nav_tab_style: NavTabStyle,
    /// 是否在顶部导航栏的服务商图标上叠加配额异常状态点
    #[serde(default)]
    pub nav_status_dots: bool,
    #[serde(default, skip_serializing_if = "TrayPopupSettings::is_default")]
    pub tray_popup: TrayPopupSettings,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            theme: AppTheme::Dark,
            language: default_language(),
            tray_icon_style: TrayIconStyle::default(),
            quota_display_mode: QuotaDisplayMode::default(),
            quota_card_style: QuotaCardStyle::default(),
            quota_card_history_range: QuotaCardHistoryRange::default(),
            merge_history_charts: true,
            show_dashboard_button: true,
            show_refresh_button: true,
            show_debug_tab: false,
            show_account_info: true,
            show_overview: true,
            nav_tab_style: NavTabStyle::default(),
            nav_status_dots: false,
            tray_popup: TrayPopupSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TrayPopupSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux_last_position: Option<SavedWindowPosition>,
}

impl TrayPopupSettings {
    fn is_default(&self) -> bool {
        self.linux_last_position.is_none()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct SavedWindowPosition {
    pub x: f32,
    pub y: f32,
}

/// Provider 在设置页中的用户偏好。
///
/// 数组位置就是 Provider 的排序，不再额外保存 order 字段。
///
/// `in_sidebar` 与 `enabled` 是两个用户可感知的维度，但有明确约束：
/// 启用 Provider 必须出现在 sidebar 中；隐藏 Provider 必须同时禁用。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderLayoutItem {
    /// 稳定的 Provider id_key；内置 Provider 来自 `ProviderKind::id_key()`。
    id: String,
    /// 是否出现在设置页 sidebar / Provider 导航中。
    #[serde(default)]
    in_sidebar: bool,
    /// 是否参与 Overview、托盘状态和后台刷新。
    #[serde(default)]
    enabled: bool,
}

impl ProviderLayoutItem {
    pub fn new(id: impl Into<String>, in_sidebar: bool, enabled: bool) -> Self {
        Self {
            id: id.into(),
            in_sidebar,
            enabled: in_sidebar && enabled,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn is_in_sidebar(&self) -> bool {
        self.in_sidebar
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
}

/// Provider 管理配置。
///
/// Provider 的布局和启用状态统一存储在 `provider_layout`；凭证与 quota 可见性仍然
/// 分别属于独立的数据域，不混入布局项。
#[derive(Debug, Clone)]
pub struct ProviderConfig {
    /// BananaTray 自己管理的 Provider 凭证覆盖值（如 github_token / custom_token）。
    ///
    /// 注意：这不代表 Provider 的完整认证状态；部分 Provider 还会从外部配置文件、
    /// CLI 登录态或环境变量读取凭证。
    pub credentials: ProviderSettings,
    /// 有序的 Provider 用户偏好；数组顺序就是设置页和导航排序。
    pub provider_layout: Vec<ProviderLayoutItem>,
    /// 每个 Provider 中被隐藏的配额标签集合（不在托盘弹窗中显示）。
    /// key = provider id_key (如 "claude"), value = 隐藏的 quota label 集合。
    pub hidden_quotas: HashMap<String, HashSet<String>>,
    /// 每个 Provider 的总览主额度：折叠态优先展示该配额而非最差配额。
    /// key = provider id_key, value = `QuotaInfo::stable_key`。
    pub primary_quotas: HashMap<String, String>,
    pub quota_usage_steps: HashMap<String, u8>,
    pub quota_threshold_overrides: HashMap<String, QuotaRuleOverrides>,
    /// 按 provider 覆盖的配额卡样式。缺项表示跟随全局 `display.quota_card_style`。
    pub quota_card_style_overrides: HashMap<String, QuotaCardStyle>,
    /// 按 provider 覆盖的历史保留天数。缺项表示跟随全局。
    pub history_retention_days: HashMap<String, u16>,
    /// 额外账号实例（默认账号 = 本机登录态，隐式存在，不在此表）。
    ///
    /// 每条实例是一个独立的监控条目（独立的卡片 / 历史 / 告警 / 阈值），
    /// ProviderId 为 `Account(kind, slug)`，id_key 为 `{kind}@{slug}`。
    pub accounts: Vec<ProviderAccount>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            credentials: ProviderSettings::default(),
            provider_layout: Self::default_layout(),
            hidden_quotas: HashMap::new(),
            primary_quotas: HashMap::new(),
            quota_usage_steps: HashMap::new(),
            quota_threshold_overrides: HashMap::new(),
            quota_card_style_overrides: HashMap::new(),
            history_retention_days: HashMap::new(),
            accounts: Vec::new(),
        }
    }
}

// ── ProviderConfig 核心方法（启用/禁用/清理）──
impl ProviderConfig {
    /// 首次启动默认展示 Claude + Codex，但不自动开启后台监控。
    pub fn default_layout() -> Vec<ProviderLayoutItem> {
        [ProviderKind::Claude, ProviderKind::Codex]
            .into_iter()
            .map(|kind| ProviderLayoutItem::new(kind.id_key(), true, false))
            .collect()
    }

    /// 检查指定 Provider 是否已启用。
    pub fn is_enabled(&self, id: &ProviderId) -> bool {
        self.layout_item(id).is_some_and(|item| item.enabled)
    }

    /// 检查指定 Provider 是否出现在 sidebar。
    pub fn is_in_sidebar(&self, id: &ProviderId) -> bool {
        self.layout_item(id).is_some_and(|item| item.in_sidebar)
    }

    /// 检查指定 Provider 是否已经有用户配置记录。
    pub fn has_layout_item(&self, id: &ProviderId) -> bool {
        self.layout_item(id).is_some()
    }

    /// 设置指定 Provider 的启用状态（按 ProviderKind）。
    ///
    /// 已废弃：请使用 `set_enabled(&ProviderId::BuiltIn(kind), enabled)` 替代。
    #[deprecated(note = "use set_enabled(&ProviderId::BuiltIn(kind), enabled) instead")]
    pub fn set_provider_enabled(&mut self, kind: ProviderKind, enabled: bool) {
        self.set_enabled(&ProviderId::BuiltIn(kind), enabled);
    }

    /// 通过 ProviderId 设置启用状态。
    pub fn set_enabled(&mut self, id: &ProviderId, enabled: bool) {
        let item = self.ensure_layout_item(id);
        item.enabled = enabled;
        if enabled {
            item.in_sidebar = true;
        }
    }

    /// 删除一个已从磁盘移除的 Provider 的所有持久引用。
    pub fn remove_provider_references(&mut self, id: &ProviderId) {
        let key = id.id_key();
        self.provider_layout.retain(|item| item.id != key);
        self.hidden_quotas.remove(&key);
        self.primary_quotas.remove(&key);
        self.quota_usage_steps.remove(&key);
        self.quota_threshold_overrides.remove(&key);
        self.quota_card_style_overrides.remove(&key);
        self.history_retention_days.remove(&key);
        self.accounts.retain(|account| account.id_key() != key);
    }

    /// 按 ProviderId 查找已配置的账号实例。
    pub fn account_by_id(&self, id: &ProviderId) -> Option<&ProviderAccount> {
        let key = id.id_key();
        self.accounts.iter().find(|a| a.id_key() == key)
    }

    /// 为配置中存在但 layout 缺失的账号实例补登记条目。
    /// 新实例默认进 sidebar 且启用——用户显式添加的账号默认就是要监控的。
    pub fn register_discovered_accounts(&mut self) {
        for account in &self.accounts {
            if let Some(id) = account.provider_id() {
                if !self.has_layout_item(&id) {
                    self.provider_layout
                        .push(ProviderLayoutItem::new(id.id_key(), true, true));
                }
            }
        }
    }

    pub fn quota_usage_step(&self, id: &ProviderId) -> Option<u8> {
        self.quota_usage_steps
            .get(&id.id_key())
            .map(|step| (*step).min(100))
    }

    pub fn history_retention_days(&self, id: &ProviderId) -> Option<u16> {
        self.history_retention_days.get(&id.id_key()).copied()
    }

    /// `None` 表示删除覆盖，重新跟随全局。非法天数被丢掉。
    pub fn set_history_retention_days(&mut self, id: &ProviderId, days: Option<u16>) {
        let key = id.id_key();
        match days.filter(|days| valid_retention_days(*days)) {
            Some(days) => {
                self.history_retention_days.insert(key, days);
            }
            None => {
                self.history_retention_days.remove(&key);
            }
        }
    }

    pub fn set_quota_usage_step(&mut self, id: &ProviderId, step_pct: Option<u8>) {
        let key = id.id_key();
        match step_pct {
            Some(step) => {
                self.quota_usage_steps.insert(key, step.min(100));
            }
            None => {
                self.quota_usage_steps.remove(&key);
            }
        }
    }

    pub fn effective_quota_usage_step(&self, id: &ProviderId, global_step: u8) -> u8 {
        self.quota_usage_step(id)
            .unwrap_or_else(|| global_step.min(100))
    }

    /// Provider 的配额卡样式覆盖；`None` 表示跟随全局。
    pub fn quota_card_style_override(&self, id: &ProviderId) -> Option<QuotaCardStyle> {
        self.quota_card_style_overrides.get(&id.id_key()).copied()
    }

    /// `None` 表示删除覆盖，重新跟随全局。
    pub fn set_quota_card_style_override(
        &mut self,
        id: &ProviderId,
        style: Option<QuotaCardStyle>,
    ) {
        let key = id.id_key();
        match style {
            Some(style) => {
                self.quota_card_style_overrides.insert(key, style);
            }
            None => {
                self.quota_card_style_overrides.remove(&key);
            }
        }
    }

    pub fn quota_threshold_override(
        &self,
        id: &ProviderId,
        unit: QuotaThresholdUnit,
    ) -> Option<QuotaThresholds> {
        self.quota_threshold_overrides
            .get(&id.id_key())
            .and_then(|overrides| overrides.get(unit))
    }

    pub fn set_quota_threshold_override(
        &mut self,
        id: &ProviderId,
        unit: QuotaThresholdUnit,
        thresholds: Option<QuotaThresholds>,
    ) {
        let key = id.id_key();
        match thresholds {
            Some(value) => {
                self.quota_threshold_overrides
                    .entry(key)
                    .or_default()
                    .set(unit, Some(value));
            }
            None => {
                if let Some(overrides) = self.quota_threshold_overrides.get_mut(&key) {
                    overrides.set(unit, None);
                    if overrides.is_empty() {
                        self.quota_threshold_overrides.remove(&key);
                    }
                }
            }
        }
    }

    pub(crate) fn normalize_layout(&mut self) -> bool {
        let before = self.provider_layout.clone();
        let mut seen = HashSet::new();
        self.provider_layout.retain_mut(|item| {
            if item.id.is_empty() || !seen.insert(item.id.clone()) {
                return false;
            }
            if !item.in_sidebar {
                item.enabled = false;
            }
            true
        });
        before != self.provider_layout
    }

    pub(super) fn layout_item(&self, id: &ProviderId) -> Option<&ProviderLayoutItem> {
        let key = id.id_key();
        self.provider_layout.iter().find(|item| item.id == key)
    }

    pub(super) fn layout_item_mut(&mut self, id: &ProviderId) -> Option<&mut ProviderLayoutItem> {
        let key = id.id_key();
        self.provider_layout.iter_mut().find(|item| item.id == key)
    }

    pub(super) fn ensure_layout_item(&mut self, id: &ProviderId) -> &mut ProviderLayoutItem {
        let key = id.id_key();
        if !self.provider_layout.iter().any(|item| item.id == key) {
            self.provider_layout
                .push(ProviderLayoutItem::new(key, false, false));
        }
        self.provider_layout
            .iter_mut()
            .find(|item| item.id == id.id_key())
            .expect("provider layout item was inserted")
    }
}

// ── ProviderConfig 领域方法（独立文件）──
mod provider_config_ordering;
mod provider_config_quota;
mod provider_config_sidebar;

// ============================================================================
// 枚举类型
// ============================================================================

/// 托盘图标风格
///
/// macOS 的 NSImage `setTemplate:YES` 会强制将图标当作模板图像，
/// 只读取 alpha 通道并忽略所有颜色信息，由系统根据菜单栏明暗模式
/// 自动着色（浅色模式 → 深色图标，深色模式 → 浅色图标）。
///
/// 为了支持彩色图标，`Monochrome` 使用 template 模式（跟随系统），
/// 而 `Yellow` / `Colorful` 通过 fc-gpui 的 `TrayIconRenderingMode::Original`
/// 将 `setTemplate` 关闭，使图标显示原始颜色。
///
/// 在 Windows / Linux 上没有 template 概念，PNG 颜色直接生效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayIconStyle {
    /// 单色 — macOS template 模式，跟随系统深色/浅色自动适配
    Monochrome,
    /// 黄色香蕉
    Yellow,
    /// 多彩渐变色香蕉
    Colorful,
    /// 动态模式 — 根据所有已启用 Provider 的额度综合状态自动切换颜色
    /// Green 状态使用 Monochrome，Yellow/Red 状态使用对应彩色图标
    Dynamic,
}

// Linux 没有 template rendering，黑色 Monochrome 在深色面板上不可见，
// 默认使用 Yellow 确保首次启动图标可见。
// 两个 #[cfg] 分支各自返回不同变体，derive 无法表达这种平台差异。
#[cfg(target_os = "linux")]
#[allow(clippy::derivable_impls)]
impl Default for TrayIconStyle {
    fn default() -> Self {
        Self::Yellow
    }
}

#[cfg(not(target_os = "linux"))]
#[allow(clippy::derivable_impls)]
impl Default for TrayIconStyle {
    fn default() -> Self {
        Self::Monochrome
    }
}

/// 配额卡片的画法。
///
/// 线条是现在的大数字加进度条，历史折线画在卡片底部。圆圈把数字放进圆环，
/// 同一张卡的右侧画历史折线，窗口不再为折线加高。其余四种平时不画折线，
/// 点击对应条目 / 迷你卡才在该配额下方展开折线：
/// 迷你卡给每条配额一张半高卡；双行 / 宽松 / 紧凑把全部配额合进一张卡，
/// 行密度从宽到窄依次是双行（两行一组、全宽进度条）、宽松（单行、状态点、
/// 中号进度条）、紧凑（单行、小进度条）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QuotaCardStyle {
    /// 大数字、进度条，历史折线在卡片底部。
    #[default]
    Bar,
    /// 圆环里放数字，历史折线在右侧。
    Ring,
    /// 每条配额一张半高小卡：label + 详情一行，全宽进度条 + 数值一行。
    Mini,
    /// 全部配额合进一张卡，每条配额两行：label + 详情，全宽进度条 + 数值。
    TwoLine,
    /// 全部配额合进一张卡，每条配额一行：状态点 + label + 详情 + 数值 + 中号进度条。
    Cozy,
    /// 全部配额合进一张卡，每条配额一行：label + 详情 + 数值 + 小进度条。
    Compact,
}

/// 顶部导航栏 Tab 的展示风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum NavTabStyle {
    /// 所有项都展示「图标 + 名称」胶囊。
    #[default]
    Full,
    /// 项数较多时未选中项收起为纯图标（悬停显示名称），选中项展开「图标 + 名称」。
    Compact,
}

/// 托盘配额卡内嵌折线的时间范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QuotaCardHistoryRange {
    /// 近 24 小时。
    #[default]
    Last24Hours,
    /// 配额自己的当前周期：横轴从周期起点到重置时间。认不出周期的配额仍画近 24 小时。
    CurrentPeriod,
}

/// 额度显示模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QuotaDisplayMode {
    /// 显示剩余额度（默认）
    #[default]
    Remaining,
    /// 显示已用额度
    Used,
}

/// 应用主题
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppTheme {
    Light,
    Dark,
    System,
}

impl AppTheme {
    /// 将 System 解析为具体的 Light 或 Dark
    ///
    /// `system_is_dark` 由调用方提供（从平台 API 检测），
    /// 保持数据模型不依赖系统调用（DIP/可测试性）。
    pub fn resolve(self, system_is_dark: bool) -> AppTheme {
        match self {
            AppTheme::System => {
                if system_is_dark {
                    AppTheme::Dark
                } else {
                    AppTheme::Light
                }
            }
            other => other,
        }
    }
}

/// Provider 设置中由 BananaTray 自己持久化的凭证存储
#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ProviderSettings {
    /// Provider-specific credentials, flattened for backward-compatible JSON shape.
    #[serde(flatten)]
    entries: BTreeMap<String, String>,
}

impl std::fmt::Debug for ProviderSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderSettings").finish_non_exhaustive()
    }
}

impl ProviderSettings {
    /// 通过 credential_key 获取凭证值（对应 `SettingsCapability::TokenInput::credential_key`）
    pub fn get_credential(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// 通过 credential_key 设置凭证值
    pub fn set_credential(&mut self, key: &str, value: String) {
        if key.trim().is_empty() {
            log::warn!(target: "settings", "empty credential key");
            return;
        }
        self.entries.insert(key.to_string(), value);
    }

    /// 删除指定 credential。
    pub fn remove_credential(&mut self, key: &str) -> bool {
        self.entries.remove(key).is_some()
    }
}

// ============================================================================
// 应用设置（顶层）
// ============================================================================

pub const DEFAULT_RETENTION_DAYS: u16 = 90;
pub const MIN_RETENTION_DAYS: u16 = 1;
pub const MAX_RETENTION_DAYS: u16 = 365;
pub const RETENTION_PRESETS: [u16; 5] = [7, 30, 90, 180, 365];

pub fn valid_retention_days(days: u16) -> bool {
    (MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS).contains(&days)
}

/// 用量历史保留策略。天数只活在设置里，不写进 sqlite。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HistorySettings {
    pub retention_days: u16,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            retention_days: DEFAULT_RETENTION_DAYS,
        }
    }
}

impl HistorySettings {
    pub fn normalized(self) -> Self {
        if valid_retention_days(self.retention_days) {
            self
        } else {
            log::warn!(
                target: "settings",
                "invalid history retention {}, falling back to {}",
                self.retention_days,
                DEFAULT_RETENTION_DAYS
            );
            Self::default()
        }
    }
}

/// 应用运行时配置 — 按职责分为七组子设置。
///
/// 顶层磁盘格式由 `settings_store::PersistedAppSettingsV1` 负责；这里不直接派生
/// serde，避免领域模型与 settings.json 的版本演进绑定。
#[derive(Debug, Clone, Default)]
pub struct AppSettings {
    /// 系统行为：自动隐藏、开机自启、刷新间隔、全局热键
    pub system: SystemSettings,
    /// 通知：配额通知、通知声音
    pub notification: NotificationSettings,
    /// 显示/外观：主题、语言、托盘图标、各 UI 开关
    pub display: DisplaySettings,
    /// 日志：轮转 / 清理阈值（不在 UI 中暴露）
    pub logging: LoggingSettings,
    /// Provider 管理：启用状态、排序、隐藏配额、sidebar、以及 app-managed credentials
    pub provider: ProviderConfig,
    /// 配额状态与提醒阈值规则（全局生效各单位的默认值；Provider 级覆盖见
    /// `ProviderConfig::quota_threshold_overrides`）
    pub quota: QuotaRules,
    /// 用量历史保留天数。Provider 级覆盖见 `ProviderConfig::history_retention_days`。
    pub history: HistorySettings,
}

impl AppSettings {
    pub fn effective_quota_rules(&self, id: &ProviderId) -> QuotaRules {
        self.provider
            .quota_threshold_overrides
            .get(&id.id_key())
            .map(|overrides| self.quota.resolve(overrides))
            .unwrap_or(self.quota)
    }

    pub fn effective_history_retention_days(&self, id: &ProviderId) -> u16 {
        self.provider
            .history_retention_days(id)
            .unwrap_or(self.history.retention_days)
    }

    /// Provider 生效的配额卡样式：覆盖优先，否则跟随全局 `display.quota_card_style`。
    pub fn effective_quota_card_style(&self, id: &ProviderId) -> QuotaCardStyle {
        self.provider
            .quota_card_style_override(id)
            .unwrap_or(self.display.quota_card_style)
    }
}

fn default_true() -> bool {
    true
}

fn default_language() -> String {
    "system".to_string()
}

fn default_global_hotkey() -> String {
    SystemSettings::DEFAULT_GLOBAL_HOTKEY.to_string()
}

// ============================================================================
#[cfg(test)]
mod tests;
