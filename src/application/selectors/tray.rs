//! Tray 弹出窗口的 selector 函数
//!
//! 将 AppSession → Tray ViewModel 的转换逻辑集中于此。

use super::super::state::{
    overview_provider_renders_quotas, provider_panel_flags, AppSession, HistoryLoadState,
};
use super::format::{
    format_non_monitoring_message, format_overview_quota_label, format_provider_updated_at,
    format_quota_card_display_text, format_quota_card_has_unit, format_user_failure_message,
    provider_source_label, quota_display_view_state, rate_limit_reset_section, split_stale_age,
    StaleAgeUnit,
};
use super::*;
use crate::models::{
    AppSettings, ConnectionStatus, ErrorKind, NavTab, ProviderCapability, ProviderId,
    ProviderStatus, StatusLevel, UpdateStatus,
};
use rust_i18n::t;

pub fn header_view_state(session: &AppSession) -> HeaderViewState {
    let (status_kind, elapsed) = session.header_status_text();
    let status_text = match status_kind {
        HeaderStatusKind::Synced => t!("header.synced").to_string(),
        HeaderStatusKind::Syncing => t!("header.syncing").to_string(),
        HeaderStatusKind::Offline => t!("header.offline").to_string(),
        HeaderStatusKind::Stale => match split_stale_age(elapsed.unwrap_or(0)) {
            (value, StaleAgeUnit::Minutes) => t!("header.minutes_ago", n = value).to_string(),
            (value, StaleAgeUnit::Hours) => t!("header.hours_ago", n = value).to_string(),
        },
    };
    let failure_hint = match &session.nav.active_tab {
        NavTab::Provider(id) => session
            .provider_store
            .find_by_id(id)
            .and_then(stale_failure_hint),
        _ => None,
    };
    HeaderViewState {
        status_text,
        status_kind,
        failure_hint,
    }
}

pub fn tray_global_actions_view_state(session: &AppSession) -> GlobalActionsViewState {
    let target = match &session.nav.active_tab {
        NavTab::Provider(id) => session
            .provider_store
            .find_by_id(id)
            .filter(|provider| provider.supports_refresh())
            .map(|_| RefreshTarget::One(id.clone())),
        NavTab::Overview => session
            .provider_store
            .providers
            .iter()
            .any(|p| session.settings.provider.is_enabled(&p.provider_id) && p.supports_refresh())
            .then_some(RefreshTarget::All),
    };

    let is_refreshing = match &target {
        Some(RefreshTarget::All) => {
            // Overview 模式：任何一个已启用 Provider 正在刷新即视为 refreshing
            session.provider_store.providers.iter().any(|p| {
                session.settings.provider.is_enabled(&p.provider_id)
                    && p.connection == ConnectionStatus::Refreshing
            })
        }
        Some(RefreshTarget::One(id)) => session
            .provider_store
            .find_by_id(id)
            .is_some_and(|p| p.connection == ConnectionStatus::Refreshing),
        None => false,
    };

    let label = if is_refreshing {
        t!("provider.status.refreshing").to_string()
    } else {
        t!("tooltip.refresh").to_string()
    };

    GlobalActionsViewState {
        show_refresh: session.settings.display.show_refresh_button && target.is_some(),
        refresh: RefreshButtonViewState {
            target,
            is_refreshing,
            label,
        },
    }
}

pub fn provider_detail_view_state(
    session: &AppSession,
    id: &ProviderId,
) -> ProviderDetailViewState {
    let is_enabled = session.settings.provider.is_enabled(id);
    let provider = session.provider_store.find_by_id(id).cloned();

    if !is_enabled {
        let (icon, display_name) = if let Some(provider) = provider {
            (
                provider.icon_asset().to_string(),
                provider.display_label().to_string(),
            )
        } else {
            (
                "src/icons/provider-unknown.svg".to_string(),
                format!("{}", id),
            )
        };

        return ProviderDetailViewState::Disabled(DisabledProviderViewState {
            id: id.clone(),
            icon,
            title: t!("provider.not_enabled", name = display_name).to_string(),
            hint: t!("provider.enable_hint").to_string(),
        });
    }

    let Some(provider) = provider else {
        return ProviderDetailViewState::Missing {
            message: t!("provider.not_found").to_string(),
        };
    };

    let flags = provider_panel_flags(&session.settings, &provider);

    let account = if flags.show_account_info {
        provider.account_email.as_ref().map(|email| {
            Box::new(AccountInfoViewState {
                email: email.clone(),
                tier: provider.account_tier.clone(),
                source_text: provider_source_label(&provider),
                updated_text: format_provider_updated_at(&provider),
                failure_hint: stale_failure_hint(&provider),
                dashboard_url: flags
                    .has_dashboard_url
                    .then(|| provider.dashboard_url().to_string()),
            })
        })
    } else {
        None
    };

    let stale_failure = if account.is_none() && provider.update_status == Some(UpdateStatus::Failed)
    {
        Some(Box::new(StaleFailureViewState {
            updated_text: format_provider_updated_at(&provider),
            failure_hint: stale_failure_hint(&provider),
        }))
    } else {
        None
    };

    let show_dashboard = flags.show_dashboard_row;

    let body = provider_body_view_state(&session.settings, session.nav.generation, &provider);

    let quota_card_style = session.settings.effective_quota_card_style(id);

    let history_charts = if matches!(
        quota_card_style,
        crate::models::QuotaCardStyle::Bar | crate::models::QuotaCardStyle::Ring
    ) {
        match &session.popup_history_ui.load {
            HistoryLoadState::Ready {
                provider_id, ready, ..
            } if provider_id == id => super::history::history_charts_view(
                ready,
                session.settings.display.quota_display_mode,
            ),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };

    ProviderDetailViewState::Panel(ProviderPanelViewState {
        id: id.clone(),
        show_dashboard,
        account,
        stale_failure,
        body,
        quota_display_mode: session.settings.display.quota_display_mode,
        quota_card_style,
        history_charts,
        expanded_history_keys: session
            .expanded_history_charts
            .iter()
            .filter(|(provider_key, _)| provider_key == &id.id_key())
            .map(|(_, quota_key)| quota_key.clone())
            .collect(),
        resets: rate_limit_reset_section(&provider.rate_limit_resets).map(Box::new),
    })
}

// ── 内部 Helper ─────────────────────────────────────────────

/// Provider body 区域的状态判定
///
/// 优先级：
/// 1. 错误且无缓存配额 → Empty（展示错误信息）
/// 2. 正在刷新 → Refreshing
/// 3. 有可见配额（含错误时的缓存配额）→ Quotas
/// 4. 兜底 → Empty
fn provider_body_view_state(
    settings: &AppSettings,
    generation: u64,
    provider: &ProviderStatus,
) -> ProviderBodyViewState {
    match provider.connection {
        ConnectionStatus::Error if provider.quotas.is_empty() => {
            ProviderBodyViewState::Empty(provider_empty_view_state(provider))
        }
        ConnectionStatus::Refreshing => ProviderBodyViewState::Refreshing {
            provider_name: provider.display_label().to_string(),
        },
        _ => {
            let visible: Vec<_> = settings
                .provider
                .visible_quotas(&provider.provider_id, &provider.quotas)
                .into_iter()
                .cloned()
                .collect();
            if visible.is_empty() {
                ProviderBodyViewState::Empty(provider_empty_view_state(provider))
            } else {
                let rules = settings.effective_quota_rules(&provider.provider_id);
                ProviderBodyViewState::Quotas {
                    quotas: visible
                        .into_iter()
                        .map(|quota| quota_display_view_state(&quota, &rules))
                        .collect(),
                    generation,
                }
            }
        }
    }
}

fn provider_empty_view_state(provider: &ProviderStatus) -> ProviderEmptyViewState {
    if !provider.supports_refresh() {
        let title = match provider.provider_capability {
            ProviderCapability::Informational => t!("provider.informational.title").to_string(),
            ProviderCapability::Placeholder => t!("provider.placeholder.title").to_string(),
            ProviderCapability::Monitorable => unreachable!(),
        };
        return ProviderEmptyViewState {
            id: provider.provider_id.clone(),
            title,
            message: format_non_monitoring_message(provider),
            is_error: false,
            action: None,
        };
    }

    let is_error = provider.connection == ConnectionStatus::Error;
    let is_config_error = matches!(
        provider.error_kind,
        ErrorKind::ConfigMissing | ErrorKind::AuthRequired
    );

    let (title, message) = if is_error {
        (
            t!("provider.refresh_failed").to_string(),
            provider
                .last_failure
                .as_ref()
                .map(format_user_failure_message)
                .unwrap_or_default(),
        )
    } else {
        let title = match provider.connection {
            ConnectionStatus::Connected => t!("provider.waiting").to_string(),
            ConnectionStatus::Refreshing => t!("provider.status.refreshing").to_string(),
            ConnectionStatus::Disconnected => t!("provider.connection_required").to_string(),
            ConnectionStatus::Error => unreachable!(),
        };
        (title, provider_empty_message(provider))
    };

    let action = match provider.connection {
        ConnectionStatus::Error | ConnectionStatus::Disconnected => {
            if is_config_error {
                Some(ProviderEmptyAction::OpenSettings)
            } else {
                Some(ProviderEmptyAction::RetryRefresh)
            }
        }
        _ => None,
    };

    ProviderEmptyViewState {
        id: provider.provider_id.clone(),
        title,
        message,
        is_error,
        action,
    }
}

fn provider_empty_message(provider: &ProviderStatus) -> String {
    if !provider.supports_refresh() {
        return format_non_monitoring_message(provider);
    }

    if let Some(failure) = &provider.last_failure {
        return format_user_failure_message(failure);
    }

    match provider.connection {
        ConnectionStatus::Error => {
            t!("provider.cannot_refresh", name = provider.display_label()).to_string()
        }
        ConnectionStatus::Refreshing => {
            t!("provider.fetching", name = provider.display_label()).to_string()
        }
        ConnectionStatus::Disconnected => {
            t!("provider.connect_to_track", name = provider.display_label()).to_string()
        }
        ConnectionStatus::Connected => t!("provider.no_usage_details").to_string(),
    }
}

// ── 顶部导航栏状态点与 Overview 总览 ─────────────────────────

/// 单个已启用 Provider 在顶部导航栏中的异常提示等级（正常/刷新中/未连接返回 `None`）。
///
/// 仅当 `display.nav_status_dots` 开启时由视图层读取：配额偏低/刷新错误为红色，
/// 配额注意或展示陈旧数据（上次刷新失败）为黄色。
/// 直接复用领域层 `ProviderConfig::visible_worst_status`，确保与托盘主图标、Overview 状态点保持单一事实来源。
pub fn provider_nav_alert_level(
    settings: &AppSettings,
    provider: &ProviderStatus,
) -> Option<StatusLevel> {
    if !provider.supports_refresh() {
        return Some(StatusLevel::Red);
    }

    if overview_provider_renders_quotas(provider) {
        let visible = settings
            .provider
            .visible_quotas(&provider.provider_id, &provider.quotas);
        if visible.is_empty() {
            return None;
        }
        let rules = settings.effective_quota_rules(&provider.provider_id);
        let worst =
            settings
                .provider
                .visible_worst_status(&provider.provider_id, &provider.quotas, &rules);
        match worst {
            StatusLevel::Red => Some(StatusLevel::Red),
            StatusLevel::Yellow => Some(StatusLevel::Yellow),
            StatusLevel::Green if provider.update_status == Some(UpdateStatus::Failed) => {
                Some(StatusLevel::Yellow)
            }
            StatusLevel::Green => None,
        }
    } else if provider.connection == ConnectionStatus::Error {
        Some(StatusLevel::Red)
    } else {
        None
    }
}

pub fn overview_view_state(session: &AppSession) -> OverviewViewState {
    let display_mode = session.settings.display.quota_display_mode;

    let items: Vec<OverviewItemViewState> = session
        .provider_store
        .enabled_providers(&session.settings)
        .map(|provider| {
            let icon = provider.icon_asset().to_string();
            let display_name = provider.display_label().to_string();

            if !provider.supports_refresh() {
                return OverviewItemViewState {
                    id: provider.provider_id.clone(),
                    icon,
                    display_name,
                    status: OverviewItemStatus::Error {
                        message: format_non_monitoring_message(provider),
                    },
                    refresh_failed: false,
                    failure_hint: None,
                };
            }

            let status = if overview_provider_renders_quotas(provider) {
                let visible = session
                    .settings
                    .provider
                    .visible_quotas(&provider.provider_id, &provider.quotas);
                if visible.is_empty() {
                    OverviewItemStatus::Disconnected
                } else {
                    let rules = session
                        .settings
                        .effective_quota_rules(&provider.provider_id);
                    // 收集所有可见配额，按 status_level 降序（最差在前），同状态等级下计量配额优先于纯余额项
                    let mut quota_items: Vec<OverviewQuotaItem> = visible
                        .iter()
                        .map(|q| {
                            let sl = q.status_level(&rules);
                            OverviewQuotaItem {
                                quota_key: q.stable_key.clone(),
                                label: format_overview_quota_label(q),
                                display_text: compact_quota_display_text(q, display_mode),
                                bar_ratio: compact_quota_bar_ratio(q, sl, display_mode),
                                is_balance_only: q.is_balance_only(),
                                status_level: sl,
                            }
                        })
                        .collect();
                    quota_items.sort_by_key(|item| {
                        (std::cmp::Reverse(item.status_level), item.is_balance_only)
                    });
                    let worst = session.settings.provider.visible_worst_status(
                        &provider.provider_id,
                        &provider.quotas,
                        &rules,
                    );
                    // 用户指定的主额度挪到最前：折叠态展示它而非最差配额。
                    if let Some(primary_key) = session
                        .settings
                        .provider
                        .primary_quota_key(&provider.provider_id)
                    {
                        if let Some(pos) = quota_items
                            .iter()
                            .position(|item| item.quota_key == primary_key)
                        {
                            let item = quota_items.remove(pos);
                            quota_items.insert(0, item);
                        }
                    }
                    OverviewItemStatus::Quota {
                        status_level: worst,
                        quotas: quota_items,
                        expanded: session.is_overview_expanded(&provider.provider_id),
                    }
                }
            } else {
                match provider.connection {
                    ConnectionStatus::Refreshing => OverviewItemStatus::Refreshing,
                    ConnectionStatus::Error => OverviewItemStatus::Error {
                        message: provider
                            .last_failure
                            .as_ref()
                            .map(format_user_failure_message)
                            .unwrap_or_else(|| t!("provider.refresh_failed").to_string()),
                    },
                    ConnectionStatus::Connected | ConnectionStatus::Disconnected => {
                        OverviewItemStatus::Disconnected
                    }
                }
            };

            OverviewItemViewState {
                id: provider.provider_id.clone(),
                icon,
                display_name,
                status,
                refresh_failed: provider.update_status == Some(UpdateStatus::Failed),
                failure_hint: stale_failure_hint(provider),
            }
        })
        .collect();

    OverviewViewState { items }
}

/// 陈旧失败提示：刷新失败但保留旧数据展示时，把失败原因本地化成 tooltip 文案。
/// 账户行 tooltip 与 overview 徽标 tooltip 共用。
fn stale_failure_hint(provider: &ProviderStatus) -> Option<String> {
    (provider.update_status == Some(UpdateStatus::Failed))
        .then(|| {
            provider
                .last_failure
                .as_ref()
                .map(format_user_failure_message)
        })
        .flatten()
}

/// Overview 紧凑显示文本：根据 display_mode 选择 Remaining/Used 模式
pub(crate) fn compact_quota_display_text(
    quota: &crate::models::QuotaInfo,
    display_mode: crate::models::QuotaDisplayMode,
) -> String {
    let value = format_quota_card_display_text(quota, display_mode);
    if format_quota_card_has_unit(quota) {
        format!("{value}%")
    } else {
        value
    }
}

/// Overview 紧凑进度条比例 [0.0, 1.0]
///
/// Remaining 模式：进度条表示剩余比例（满→空）
/// Used 模式：进度条表示已用比例（空→满），与文本语义一致
pub(crate) fn compact_quota_bar_ratio(
    quota: &crate::models::QuotaInfo,
    level: crate::models::StatusLevel,
    display_mode: crate::models::QuotaDisplayMode,
) -> f32 {
    use crate::models::{QuotaDisplayMode, StatusLevel};

    if quota.is_balance_only() {
        // 余额模式无进度条意义，用状态等级粗略映射
        match level {
            StatusLevel::Green => 0.8,
            StatusLevel::Yellow => 0.4,
            StatusLevel::Red => 0.1,
        }
    } else {
        match display_mode {
            QuotaDisplayMode::Remaining => {
                let pct = quota.percent_remaining().clamp(0.0, 100.0);
                pct as f32 / 100.0
            }
            QuotaDisplayMode::Used => {
                let pct = quota.percentage().clamp(0.0, 100.0);
                pct as f32 / 100.0
            }
        }
    }
}

#[cfg(test)]
#[path = "tray_tests.rs"]
mod tests;
