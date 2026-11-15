//! D-Bus JSON DTO — 用于 Rust daemon → GNOME Shell Extension 的数据传输
//!
//! 这些类型与 GPUI ViewModel 分离，是扁平的 JSON 友好结构体。
//! GJS 侧解析简单，调试方便（busctl 直接看 JSON），前向兼容。
//!
//! **放在 `application/selectors` 下而非 `dbus/` 下**：DTO 类型和格式化逻辑
//! 不依赖 GPUI / zbus，可在任何平台编译和测试。

use serde::Serialize;

use super::super::state::{AppSession, HeaderStatusKind};
use super::format::{split_stale_age, StaleAgeUnit};
use crate::models::{ConnectionStatus, ProviderId, ProviderStatus, QuotaInfo, StatusLevel};

// ============================================================================
// 顶层快照
// ============================================================================

/// 当前 D-Bus JSON 快照协议版本。
///
/// 兼容规则：同版本内允许新增可选字段；删除/改名/改类型必须提升版本。
pub const DBUS_QUOTA_SCHEMA_VERSION: u32 = 1;

/// schema v1 中 `header.status_kind` 允许的稳定 wire 值。
///
/// 顺序与 `format_header_status_kind` 的穷尽匹配一致：Synced / Syncing / Stale / Offline。
pub const DBUS_HEADER_STATUS_KIND_WIRE_VALUES: [&str; 4] =
    ["Synced", "Syncing", "Stale", "Offline"];

/// D-Bus 传输的配额快照
#[derive(Debug, Clone, Serialize)]
pub struct DBusQuotaSnapshot {
    /// JSON 协议版本，供 Extension 在运行时校验兼容性
    pub schema_version: u32,
    pub providers: Vec<DBusProviderEntry>,
    pub header: DBusHeaderInfo,
}

/// 头部状态信息
#[derive(Debug, Clone, Serialize)]
pub struct DBusHeaderInfo {
    /// 状态文本（如 "Synced"、"5 min ago"）
    pub status_text: String,
    /// 状态种类标识符（"Synced" / "Syncing" / "Stale" / "Offline"）
    pub status_kind: String,
    /// 状态经过秒数（仅在 Stale 时填充，供扩展本地化展示）
    pub elapsed_secs: Option<u64>,
}

// ============================================================================
// Provider 条目
// ============================================================================

/// 单个 Provider 的 D-Bus 传输数据
#[derive(Debug, Clone, Serialize)]
pub struct DBusProviderEntry {
    /// Provider 标识符（如 "claude"、"copilot"）
    pub id: String,
    /// 显示名称（如 "Claude"）
    pub display_name: String,
    /// 图标资源路径
    pub icon_asset: String,
    /// 连接状态（"Connected" / "Refreshing" / "Error" / "Disconnected"）
    pub connection: String,
    /// 账号邮箱
    pub account_email: Option<String>,
    /// 账号层级（如 "Pro"、"Max"）
    pub account_tier: Option<String>,
    /// 配额列表
    pub quotas: Vec<DBusQuotaEntry>,
    /// 可兑换的限流重置。空列表省略，旧扩展忽略未知字段。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rate_limit_resets: Vec<DBusRateLimitReset>,
    /// 最高严重状态等级（"Green" / "Yellow" / "Red"）
    pub worst_status: String,
}

/// 一条限流重置。`granted_at` / `expires_at` 缺省表示这次没有对应时间。
///
/// 只有数量、没有明细时，`reset_type` 是一句说明，两个时间都为空。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DBusRateLimitReset {
    pub reset_type: String,
    pub granted_at: Option<String>,
    pub expires_at: Option<String>,
}

// ============================================================================
// Quota 条目
// ============================================================================

/// 单个配额的 D-Bus 传输数据
#[derive(Debug, Clone, Serialize)]
pub struct DBusQuotaEntry {
    /// 配额标题（如 "Session"、"Weekly"）
    pub label: String,
    /// 已用量
    pub used: f64,
    /// 总配额
    pub limit: f64,
    /// 状态等级（"Green" / "Yellow" / "Red"）
    pub status_level: String,
    /// 预计算的显示文本（如 "55%"、"$15.00"）
    pub display_text: String,
    /// Overview 进度条比例 [0.0, 1.0]，语义与当前 quota_display_mode 对齐
    pub bar_ratio: f32,
    /// 配额类型稳定键（如 "session"、"weekly"、"credit"）
    pub quota_type_key: String,
}

// ============================================================================
// 转换实现
// ============================================================================

impl DBusQuotaSnapshot {
    /// 从 AppSession 构建配额快照
    pub fn from_session(session: &AppSession) -> Self {
        let providers: Vec<DBusProviderEntry> = session
            .provider_store
            .enabled_providers(&session.settings)
            .map(|p| DBusProviderEntry::from_provider(p, session))
            .collect();

        let (status_kind, elapsed_secs) = session.header_status_text();
        let elapsed_secs = matches!(status_kind, HeaderStatusKind::Stale)
            .then_some(elapsed_secs)
            .flatten();
        DBusQuotaSnapshot {
            schema_version: DBUS_QUOTA_SCHEMA_VERSION,
            providers,
            header: DBusHeaderInfo {
                status_text: dbus_header_status_text(session),
                status_kind: format_header_status_kind(status_kind).to_string(),
                elapsed_secs,
            },
        }
    }
}

impl DBusProviderEntry {
    fn from_provider(provider: &ProviderStatus, session: &AppSession) -> Self {
        let rules = session
            .settings
            .effective_quota_rules(&provider.provider_id);
        let visible_quotas = session
            .settings
            .provider
            .visible_quotas(&provider.provider_id, &provider.quotas);

        let quotas: Vec<DBusQuotaEntry> = visible_quotas
            .iter()
            .map(|q| {
                DBusQuotaEntry::from_quota(q, session.settings.display.quota_display_mode, &rules)
            })
            .collect();

        let worst = session.settings.provider.visible_worst_status(
            &provider.provider_id,
            &provider.quotas,
            &rules,
        );

        DBusProviderEntry {
            id: format_provider_id(&provider.provider_id),
            display_name: provider.display_label().to_string(),
            icon_asset: provider.icon_asset().to_string(),
            connection: format_connection_status(provider.connection),
            account_email: provider.account_email.clone(),
            account_tier: provider.account_tier.clone(),
            quotas,
            rate_limit_resets: dbus_rate_limit_resets(&provider.rate_limit_resets),
            worst_status: format_status_level(worst),
        }
    }
}

fn dbus_rate_limit_resets(
    snapshot: &crate::models::RateLimitResetSnapshot,
) -> Vec<DBusRateLimitReset> {
    let Some(section) = super::format::rate_limit_reset_section(snapshot) else {
        return Vec::new();
    };
    let mut entries = section
        .rows
        .into_iter()
        .map(|row| DBusRateLimitReset {
            reset_type: row.reset_type,
            granted_at: Some(row.granted_at),
            expires_at: Some(row.expires_at),
        })
        .collect::<Vec<_>>();
    if let Some(summary) = section.summary {
        entries.push(DBusRateLimitReset {
            reset_type: summary,
            granted_at: None,
            expires_at: None,
        });
    }
    entries
}

impl DBusQuotaEntry {
    fn from_quota(
        quota: &QuotaInfo,
        display_mode: crate::models::QuotaDisplayMode,
        rules: &crate::models::QuotaRules,
    ) -> Self {
        let sl = quota.status_level(rules);
        DBusQuotaEntry {
            label: super::format_quota_label(quota),
            used: quota.used,
            limit: quota.limit,
            status_level: format_status_level(sl),
            display_text: super::compact_quota_display_text(quota, display_mode),
            bar_ratio: super::compact_quota_bar_ratio(quota, sl, display_mode),
            quota_type_key: quota.quota_type.stable_key(),
        }
    }
}

// ============================================================================
// 格式化辅助（公开，供测试和其他模块复用）
// ============================================================================

/// 将 StatusLevel 转为字符串（用于 D-Bus JSON 传输）
pub fn format_status_level(level: StatusLevel) -> String {
    match level {
        StatusLevel::Green => "Green".to_string(),
        StatusLevel::Yellow => "Yellow".to_string(),
        StatusLevel::Red => "Red".to_string(),
    }
}

/// 将 ConnectionStatus 转为字符串（用于 D-Bus JSON 传输）
pub fn format_connection_status(status: ConnectionStatus) -> String {
    match status {
        ConnectionStatus::Connected => "Connected".to_string(),
        ConnectionStatus::Disconnected => "Disconnected".to_string(),
        ConnectionStatus::Refreshing => "Refreshing".to_string(),
        ConnectionStatus::Error => "Error".to_string(),
    }
}

/// 将 HeaderStatusKind 转为 schema v1 的稳定 wire 值。
///
/// 必须显式穷尽匹配，避免 Rust variant 的 Debug 名称意外成为跨语言协议。
pub fn format_header_status_kind(kind: HeaderStatusKind) -> &'static str {
    match kind {
        HeaderStatusKind::Synced => DBUS_HEADER_STATUS_KIND_WIRE_VALUES[0],
        HeaderStatusKind::Syncing => DBUS_HEADER_STATUS_KIND_WIRE_VALUES[1],
        HeaderStatusKind::Stale => DBUS_HEADER_STATUS_KIND_WIRE_VALUES[2],
        HeaderStatusKind::Offline => DBUS_HEADER_STATUS_KIND_WIRE_VALUES[3],
    }
}

/// 将 ProviderId 转为字符串标识符
pub fn format_provider_id(id: &ProviderId) -> String {
    match id {
        ProviderId::BuiltIn(kind) => kind.id_key().to_string(),
        ProviderId::Account(..) => id.id_key(),
        ProviderId::Custom(s) => s.clone(),
    }
}

/// D-Bus 专用头部状态文本（兼容旧消费者；新扩展优先用 `status_kind` + `elapsed_secs`）
fn dbus_header_status_text(session: &AppSession) -> String {
    let (status_kind, elapsed) = session.header_status_text();
    match status_kind {
        HeaderStatusKind::Synced => "Synced".to_string(),
        HeaderStatusKind::Syncing => "Syncing".to_string(),
        HeaderStatusKind::Offline => "Offline".to_string(),
        HeaderStatusKind::Stale => match split_stale_age(elapsed.unwrap_or(0)) {
            (value, StaleAgeUnit::Minutes) => format!("{} min ago", value),
            (value, StaleAgeUnit::Hours) => format!("{} hr ago", value),
        },
    }
}

// ============================================================================
// 测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::test_helpers::setup_test_locale as setup_locale;
    use std::time::Duration;

    // ── 格式化函数 ──────────────────────────────────────

    #[test]
    fn status_level_formatting() {
        assert_eq!(format_status_level(StatusLevel::Green), "Green");
        assert_eq!(format_status_level(StatusLevel::Yellow), "Yellow");
        assert_eq!(format_status_level(StatusLevel::Red), "Red");
    }

    #[test]
    fn connection_status_formatting() {
        assert_eq!(
            format_connection_status(ConnectionStatus::Connected),
            "Connected"
        );
        assert_eq!(
            format_connection_status(ConnectionStatus::Disconnected),
            "Disconnected"
        );
        assert_eq!(
            format_connection_status(ConnectionStatus::Refreshing),
            "Refreshing"
        );
        assert_eq!(format_connection_status(ConnectionStatus::Error), "Error");
    }

    #[test]
    fn provider_id_formatting() {
        use crate::models::ProviderKind;
        assert_eq!(
            format_provider_id(&ProviderId::BuiltIn(ProviderKind::Claude)),
            "claude"
        );
        assert_eq!(
            format_provider_id(&ProviderId::Custom("my-api".to_string())),
            "my-api"
        );
    }

    // ── QuotaEntry 序列化 ───────────────────────────────

    #[test]
    fn dbus_quota_entry_from_quota_used_mode() {
        let _g = setup_locale();
        use crate::models::{QuotaLabelSpec, QuotaType};

        let quota = QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            45.0,
            100.0,
            QuotaType::Session,
            None,
        );

        let entry = DBusQuotaEntry::from_quota(
            &quota,
            crate::models::QuotaDisplayMode::Used,
            &crate::models::QuotaRules::default(),
        );

        assert_eq!(entry.used, 45.0);
        assert_eq!(entry.limit, 100.0);
        // 45% used = 55% remaining > 50% => Green
        assert_eq!(entry.status_level, "Green");
        assert_eq!(entry.quota_type_key, "session");
        assert!((entry.bar_ratio - 0.45).abs() < f32::EPSILON);

        // JSON 序列化验证
        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains("\"used\":45.0"));
        assert!(json.contains("\"limit\":100.0"));
        assert!(json.contains("\"status_level\":\"Green\""));
        assert!(json.contains("\"bar_ratio\":0.45"));
    }

    #[test]
    fn dbus_quota_entry_from_quota_remaining_mode() {
        let _g = setup_locale();
        use crate::models::{QuotaLabelSpec, QuotaType};

        let quota =
            QuotaInfo::with_details(QuotaLabelSpec::Weekly, 85.0, 100.0, QuotaType::Weekly, None);

        let entry = DBusQuotaEntry::from_quota(
            &quota,
            crate::models::QuotaDisplayMode::Remaining,
            &crate::models::QuotaRules::default(),
        );

        // 85% used = 15% remaining => Red (remaining <= 20%)
        assert_eq!(entry.status_level, "Red");
        assert_eq!(entry.quota_type_key, "weekly");
        // Remaining mode: "15%"
        assert_eq!(entry.display_text, "15%");
        assert!((entry.bar_ratio - 0.15).abs() < f32::EPSILON);
    }

    #[test]
    fn dbus_quota_entry_credit_type() {
        let _g = setup_locale();
        use crate::models::{QuotaLabelSpec, QuotaType};

        let quota =
            QuotaInfo::with_details(QuotaLabelSpec::Credits, 5.0, 20.0, QuotaType::Credit, None);

        let entry = DBusQuotaEntry::from_quota(
            &quota,
            crate::models::QuotaDisplayMode::Used,
            &crate::models::QuotaRules::default(),
        );

        assert_eq!(entry.status_level, "Green");
        // Used mode for Credit: "$5.00"
        assert_eq!(entry.display_text, "$5.00");
    }

    #[test]
    fn dbus_reset_entries_filter_expired_rows_and_preserve_summary() {
        let _g = setup_locale();
        use crate::models::test_helpers::make_test_provider;
        use crate::models::{
            AppSettings, ConnectionStatus, ProviderKind, RateLimitReset, RateLimitResetSnapshot,
        };

        let mut settings = AppSettings::default();
        settings
            .provider
            .set_enabled(&ProviderId::BuiltIn(ProviderKind::Codex), true);
        let mut provider = make_test_provider(ProviderKind::Codex, ConnectionStatus::Connected);
        let now = crate::utils::time_utils::now_epoch_secs();
        provider.rate_limit_resets = RateLimitResetSnapshot {
            available_count: Some(3),
            details_known: true,
            resets: vec![
                RateLimitReset {
                    reset_type: "codex_rate_limits".into(),
                    title: Some("Expired reset".into()),
                    granted_at_secs: Some(now - 86_400),
                    expires_at_secs: Some(now - 1),
                },
                RateLimitReset {
                    reset_type: "codex_rate_limits".into(),
                    title: Some("Available reset".into()),
                    granted_at_secs: Some(now - 86_400),
                    expires_at_secs: Some(now + 86_400),
                },
            ],
        };
        let mut session = AppSession::new(settings, vec![provider]);
        let snapshot = DBusQuotaSnapshot::from_session(&session);
        let json = serde_json::to_value(&snapshot).unwrap();
        let entries = json["providers"][0]["rate_limit_resets"]
            .as_array()
            .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["reset_type"], "Available reset");
        assert!(entries[0]["granted_at"].is_string());
        assert!(entries[0]["expires_at"].is_string());
        assert_eq!(entries[1]["reset_type"], "1 more without type or expiry");
        assert!(entries[1]["granted_at"].is_null());
        assert!(entries[1]["expires_at"].is_null());

        let resets = &mut session.provider_store.providers[0].rate_limit_resets;
        resets.available_count = Some(2);
        resets.resets[1].expires_at_secs = Some(now - 1);
        let snapshot = DBusQuotaSnapshot::from_session(&session);
        let json = serde_json::to_value(&snapshot).unwrap();
        assert!(json["providers"][0].get("rate_limit_resets").is_none());
    }

    #[test]
    fn dbus_snapshot_round_trip_json() {
        let _g = setup_locale();
        use crate::models::test_helpers::make_test_provider;
        use crate::models::{AppSettings, ConnectionStatus, ProviderId, ProviderKind};

        // 构建一个带 1 个 provider 的 AppSession，并启用该 provider
        let mut settings = AppSettings::default();
        settings
            .provider
            .set_enabled(&ProviderId::BuiltIn(ProviderKind::Claude), true);
        let provider = make_test_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        let session = AppSession::new(settings, vec![provider]);

        let snapshot = DBusQuotaSnapshot::from_session(&session);

        // 至少有 1 个 provider
        assert_eq!(snapshot.schema_version, DBUS_QUOTA_SCHEMA_VERSION);
        assert!(!snapshot.providers.is_empty());

        // JSON 序列化 → 反序列化不丢失
        let json = serde_json::to_string(&snapshot).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["schema_version"].as_u64(), Some(1));
        assert!(parsed.get("providers").is_some());
        assert!(parsed.get("header").is_some());
        assert!(!parsed["providers"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dbus_header_includes_elapsed_secs_for_stale_snapshot() {
        let _g = setup_locale();
        use crate::models::test_helpers::make_test_provider;
        use crate::models::{AppSettings, ConnectionStatus, ProviderId, ProviderKind};

        let mut settings = AppSettings::default();
        settings
            .provider
            .set_enabled(&ProviderId::BuiltIn(ProviderKind::Claude), true);

        let mut provider = make_test_provider(ProviderKind::Claude, ConnectionStatus::Connected);
        provider.last_refreshed_instant = Some(std::time::Instant::now() - Duration::from_secs(90));

        let session = AppSession::new(settings, vec![provider]);
        let snapshot = DBusQuotaSnapshot::from_session(&session);

        assert_eq!(snapshot.header.status_kind, "Stale");
        assert_eq!(snapshot.header.status_text, "1 min ago");
        let elapsed = snapshot
            .header
            .elapsed_secs
            .expect("elapsed_secs should exist");
        assert!((89..=91).contains(&elapsed));
    }

    #[test]
    fn header_status_kind_wire_values_match_schema_v1_golden() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../gnome-shell-extension/tests/fixtures/dbus-v1-wire.json"
        ))
        .unwrap();
        let expected: Vec<&str> = fixture["header_status_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        let actual = [
            HeaderStatusKind::Synced,
            HeaderStatusKind::Syncing,
            HeaderStatusKind::Stale,
            HeaderStatusKind::Offline,
        ]
        .map(format_header_status_kind);

        assert_eq!(fixture["schema_version"].as_u64(), Some(1));
        assert_eq!(
            DBUS_HEADER_STATUS_KIND_WIRE_VALUES.as_slice(),
            expected.as_slice()
        );
        assert_eq!(actual.as_slice(), expected.as_slice());
    }
}
