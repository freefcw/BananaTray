//! Settings 窗口的 selector 函数
//!
//! 将 AppSession → Settings ViewModel 的转换逻辑集中于此。

use super::super::state::{AppSession, HistoryLoadState, SettingsModalState, TokenInputLoadState};
use super::format::{
    format_non_monitoring_message, format_provider_updated_at, format_quota_label,
    format_relative_refresh_age, format_user_failure_message, provider_source_label,
    quota_display_view_state,
};
use super::*;
use crate::history::HistoryReadyState;
use crate::models::{
    ConnectionStatus, ProviderCapability, ProviderId, ProviderKind, ProviderStatus, UpdateStatus,
};
use rust_i18n::t;

pub fn settings_providers_tab_view_state(session: &AppSession) -> SettingsProvidersTabViewState {
    let custom_ids = session.provider_store.custom_provider_ids();
    // 核心变更：仅展示 sidebar 中的 Provider（动态子集）
    let ordered = session.settings.provider.sidebar_provider_ids(&custom_ids);
    let selected = &session.settings_ui.selected_provider;

    let items = ordered
        .iter()
        .map(|id| {
            let provider = session.provider_store.find_by_id(id);
            SettingsProviderListItemViewState {
                id: id.clone(),
                icon: provider
                    .map(|provider| provider.icon_asset().to_string())
                    .unwrap_or_else(|| "src/icons/provider-unknown.svg".to_string()),
                display_name: provider
                    .map(|provider| provider.display_label().to_string())
                    .unwrap_or_else(|| format!("{}", id)),
                is_selected: id == selected,
                is_enabled: session.settings.provider.is_enabled(id),
            }
        })
        .collect();

    // 计算可添加的 Provider 列表
    let manager_metadata = |kind: ProviderKind| -> (String, String) {
        session
            .provider_store
            .providers
            .iter()
            .find(|p| p.provider_id == ProviderId::BuiltIn(kind))
            .map(|p| (p.icon_asset().to_string(), p.display_label().to_string()))
            .unwrap_or_else(|| {
                (
                    "src/icons/provider-unknown.svg".to_string(),
                    format!("{:?}", kind),
                )
            })
    };

    let available_providers = session
        .settings
        .provider
        .addable_provider_kinds()
        .into_iter()
        .map(|kind| {
            let (icon, display_name) = manager_metadata(kind);
            AvailableProviderItem {
                id: ProviderId::BuiltIn(kind),
                icon,
                display_name,
            }
        })
        .collect();

    let account_providers = session
        .provider_store
        .providers
        .iter()
        .filter(|p| p.provider_id.is_builtin() && !p.extra_auth_methods.is_empty())
        .map(account_picker_item)
        .collect();
    let hidden_accounts = session
        .provider_store
        .providers
        .iter()
        .filter(|p| {
            p.provider_id.is_account() && !session.settings.provider.is_in_sidebar(&p.provider_id)
        })
        .map(account_picker_item)
        .collect();

    SettingsProvidersTabViewState {
        account_providers,
        hidden_accounts,
        account_write_pending: session.account_write_pending,
        items,
        detail: settings_provider_detail_view_state(session, selected),
        right_pane: settings_provider_right_pane_view_state(session),
        available_providers,
    }
}

// ── 内部 Helper ─────────────────────────────────────────────

fn account_picker_item(provider: &ProviderStatus) -> AvailableProviderItem {
    AvailableProviderItem {
        id: provider.provider_id.clone(),
        icon: provider.icon_asset().to_string(),
        display_name: provider.display_label().to_string(),
    }
}

fn settings_provider_right_pane_view_state(
    session: &AppSession,
) -> SettingsProviderRightPaneViewState {
    let form_identity = session.settings_ui.modal.form_identity();
    match &session.settings_ui.modal {
        SettingsModalState::AccountForm {
            kind,
            id,
            saving,
            oauth_login_request_id,
            oauth_login_url,
            error,
            ..
        } => {
            let account = id
                .as_ref()
                .and_then(|id| session.settings.provider.account_by_id(id));
            SettingsProviderRightPaneViewState::AccountForm(AccountFormViewState {
                kind: *kind,
                id: id.clone(),
                provider_name: session
                    .provider_store
                    .find_by_id(&ProviderId::BuiltIn(*kind))
                    .map(|provider| provider.display_label().to_string())
                    .unwrap_or_default(),
                label: account.map(|a| a.display_label()).unwrap_or_default(),
                source: account.map(|a| a.source.clone()),
                methods: account_methods(session, *kind),
                has_token: account
                    .is_some_and(|a| session.account_credentials.token_for(&a.id_key()).is_some()),
                saving: *saving,
                oauth_login_waiting: oauth_login_request_id.is_some(),
                oauth_login_url: oauth_login_url.clone(),
                error: *error,
            })
        }
        SettingsModalState::ConfirmingDeleteAccount { .. } => {
            SettingsProviderRightPaneViewState::Detail
        }
        SettingsModalState::AddingProvider => SettingsProviderRightPaneViewState::ProviderPicker,
        SettingsModalState::AddingNewApi => SettingsProviderRightPaneViewState::NewApiForm {
            identity: form_identity
                .clone()
                .expect("AddingNewApi must have form identity"),
            edit_data: None,
        },
        SettingsModalState::EditingNewApi(data) => SettingsProviderRightPaneViewState::NewApiForm {
            identity: form_identity
                .clone()
                .expect("EditingNewApi must have form identity"),
            edit_data: Some(data.clone()),
        },
        SettingsModalState::AddingScriptProvider => {
            SettingsProviderRightPaneViewState::ScriptProviderForm {
                identity: form_identity
                    .clone()
                    .expect("AddingScriptProvider must have form identity"),
                edit_data: None,
                testing: session.settings_ui.script_provider_testing,
                test_result: session.settings_ui.script_provider_test_result.clone(),
            }
        }
        SettingsModalState::EditingScriptProvider(data) => {
            SettingsProviderRightPaneViewState::ScriptProviderForm {
                identity: form_identity.expect("EditingScriptProvider must have form identity"),
                edit_data: Some(data.clone()),
                testing: session.settings_ui.script_provider_testing,
                test_result: session.settings_ui.script_provider_test_result.clone(),
            }
        }
        SettingsModalState::Idle
        | SettingsModalState::LoadingNewApi(_)
        | SettingsModalState::LoadingScriptProvider(_)
        | SettingsModalState::ConfirmingRemoveProvider
        | SettingsModalState::ConfirmingDeleteNewApi
        | SettingsModalState::ConfirmingDeleteScriptProvider
        | SettingsModalState::ConfirmingClearProviderHistory
        | SettingsModalState::ConfirmingClearAllHistory => {
            SettingsProviderRightPaneViewState::Detail
        }
    }
}

fn settings_provider_detail_view_state(
    session: &AppSession,
    id: &ProviderId,
) -> SettingsProviderDetailViewState {
    let provider = session.provider_store.find_by_id(id);
    let is_enabled = session.settings.provider.is_enabled(id);

    let (icon, display_name, subtitle) = if let Some(provider) = provider {
        (
            provider.icon_asset().to_string(),
            provider.display_label().to_string(),
            settings_provider_subtitle(provider),
        )
    } else {
        (
            "src/icons/provider-unknown.svg".to_string(),
            format!("{}", id),
            format!("{} · {}", id, t!("provider.not_available")),
        )
    };

    let primary_quota_key = session.settings.provider.primary_quota_key(id);
    let quota_visibility = provider
        .map(|p| {
            p.quotas
                .iter()
                .map(|q| {
                    let visible = session
                        .settings
                        .provider
                        .is_quota_visible(id, &q.stable_key);
                    QuotaVisibilityItem {
                        label: format_quota_label(q),
                        quota_key: q.stable_key.clone(),
                        visible,
                        is_primary: primary_quota_key == Some(q.stable_key.as_str()),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let provider_capability = provider
        .map(|p| p.provider_capability)
        .unwrap_or(ProviderCapability::Monitorable);
    let can_refresh = provider.is_some_and(ProviderStatus::supports_refresh);
    let detail_tab = if can_refresh {
        session.settings_ui.provider_detail_tab
    } else {
        super::super::state::ProviderDetailTab::Settings
    };
    let effective_rules = session.settings.effective_quota_rules(id);
    let quota_thresholds = provider_quota_threshold_units(session, id, provider, &effective_rules);
    let info = settings_provider_info_view_state(provider, is_enabled, &subtitle);

    let methods = if id.is_builtin() || id.is_account() {
        account_methods(session, id.kind())
    } else {
        Vec::new()
    };
    let item = |account_id: ProviderId, label, method| SettingsProviderAccountItem {
        enabled: session.settings.provider.is_enabled(&account_id),
        in_sidebar: session.settings.provider.is_in_sidebar(&account_id),
        id: account_id,
        label,
        method,
    };
    let extra_accounts: Vec<SettingsProviderAccountItem> = if id.is_builtin() || id.is_account() {
        session
            .settings
            .provider
            .accounts
            .iter()
            .filter(|account| account.provider == id.kind().id_key())
            .filter_map(|account| {
                Some(item(
                    account.provider_id()?,
                    account.display_label(),
                    Some(account.source.method()),
                ))
            })
            .collect()
    } else {
        Vec::new()
    };
    let accounts = if methods.is_empty() && extra_accounts.is_empty() {
        Vec::new()
    } else {
        let default = item(
            ProviderId::BuiltIn(id.kind()),
            t!("provider.accounts.default").to_string(),
            None,
        );
        std::iter::once(default).chain(extra_accounts).collect()
    };
    let (confirming_delete_account, deleting_account, account_delete_error) =
        match &session.settings_ui.modal {
            SettingsModalState::ConfirmingDeleteAccount {
                id: target,
                deleting,
                error,
            } if target == id => (true, *deleting, *error),
            _ => (false, false, None),
        };
    SettingsProviderDetailViewState {
        account_methods: methods,
        accounts,
        account_write_pending: session.account_write_pending,
        confirming_delete_account,
        deleting_account,
        account_delete_error,
        id: id.clone(),
        icon,
        display_name,
        subtitle,
        is_enabled,
        can_refresh,
        detail_tab,
        show_quota_visibility: can_refresh,
        confirming_remove: session.settings_ui.modal.is_confirming_remove_provider(),
        confirming_delete_newapi: session.settings_ui.modal.is_confirming_delete_newapi(),
        confirming_delete_script_provider: session
            .settings_ui
            .modal
            .is_confirming_delete_script_provider(),
        provider_capability,
        token_input: token_input_display_state(session, id),
        info,
        usage: settings_provider_usage_view_state(provider, is_enabled, &effective_rules),
        settings_capability: provider
            .map(|p| p.settings_capability.clone())
            .unwrap_or_default(),
        quota_display_mode: session.settings.display.quota_display_mode,
        quota_card_style: session.settings.effective_quota_card_style(id),
        quota_card_style_override: session.settings.provider.quota_card_style_override(id),
        global_quota_card_style: session.settings.display.quota_card_style,
        quota_card_style_dropdown_open: session.settings_ui.provider_quota_card_style_dropdown_open,
        quota_usage_step_pct: session.settings.provider.quota_usage_step(id),
        global_quota_usage_step_pct: session.settings.notification.quota_usage_step_pct,
        show_quota_thresholds: provider_capability == ProviderCapability::Monitorable,
        quota_thresholds,
        quota_visibility,
        history: settings_provider_history_view_state(session, id),
    }
}

fn account_methods(session: &AppSession, kind: ProviderKind) -> Vec<crate::models::AuthMethod> {
    session
        .provider_store
        .find_by_id(&ProviderId::BuiltIn(kind))
        .map(|p| p.extra_auth_methods.clone())
        .unwrap_or_default()
}

fn token_input_display_state(session: &AppSession, id: &ProviderId) -> TokenInputDisplayState {
    let load = &session.settings_ui.token_input_query.load;
    if load.provider_id() == Some(id) {
        match load {
            TokenInputLoadState::Ready { display, .. }
            | TokenInputLoadState::Loading {
                previous: Some(display),
                ..
            } => {
                return TokenInputDisplayState::Ready(display.clone());
            }
            TokenInputLoadState::Unavailable { .. } => {
                if session_has_local_token_override(session, id) {
                    return local_token_input_state();
                }
                return TokenInputDisplayState::Unavailable;
            }
            _ => {}
        }
    }
    if session_has_local_token_override(session, id) {
        return local_token_input_state();
    }
    TokenInputDisplayState::Loading
}

fn session_has_local_token_override(session: &AppSession, id: &ProviderId) -> bool {
    let Some(provider) = session.provider_store.find_by_id(id) else {
        return false;
    };
    let crate::models::SettingsCapability::TokenInput(capability) = &provider.settings_capability
    else {
        return false;
    };
    session
        .settings
        .provider
        .credentials
        .get_credential(capability.credential_key)
        .is_some_and(|value| !value.is_empty())
}

fn local_token_input_state() -> TokenInputDisplayState {
    TokenInputDisplayState::Ready(crate::models::TokenInputState {
        has_token: true,
        masked: None,
        source_i18n_key: None,
        edit_mode: crate::models::TokenEditMode::EditStored,
    })
}

fn settings_provider_history_view_state(
    session: &AppSession,
    id: &ProviderId,
) -> SettingsProviderHistoryViewState {
    SettingsProviderHistoryViewState {
        range: session.history_ui.range,
        retention_override: session.settings.provider.history_retention_days(id),
        effective_days: session.settings.effective_history_retention_days(id),
        dropdown_open: session.settings_ui.provider_history_retention_dropdown_open,
        confirming_clear: session
            .settings_ui
            .modal
            .is_confirming_clear_provider_history(),
        phase: history_phase(session, id),
    }
}

fn history_phase(session: &AppSession, id: &ProviderId) -> SettingsProviderHistoryPhase {
    let ready = match &session.history_ui.load {
        HistoryLoadState::Ready {
            provider_id, ready, ..
        } if provider_id == id => ready,
        HistoryLoadState::Unavailable { provider_id, .. } if provider_id == id => {
            return SettingsProviderHistoryPhase::Message(
                t!("provider.history.unavailable").to_string(),
            );
        }
        _ => {
            return SettingsProviderHistoryPhase::Message(
                t!("provider.history.loading").to_string(),
            );
        }
    };
    match &ready.state {
        HistoryReadyState::Empty => {
            SettingsProviderHistoryPhase::Message(t!("provider.history.empty").to_string())
        }
        HistoryReadyState::OnlyFailures { count } => SettingsProviderHistoryPhase::Message(
            t!("provider.history.only_failures", count = count).to_string(),
        ),
        HistoryReadyState::NoNumeric => {
            SettingsProviderHistoryPhase::Message(t!("provider.history.no_numeric").to_string())
        }
        HistoryReadyState::Charts(_) => {
            let mode = session.settings.display.quota_display_mode;
            let charts = if session.settings.display.merge_history_charts {
                super::history::history_charts_view_merged(ready, mode)
            } else {
                super::history::history_charts_view(ready, mode)
            };
            if charts.is_empty() {
                SettingsProviderHistoryPhase::Message(
                    t!("provider.history.too_few_points").to_string(),
                )
            } else {
                SettingsProviderHistoryPhase::Charts(charts)
            }
        }
    }
}

fn settings_provider_info_view_state(
    provider: Option<&ProviderStatus>,
    is_enabled: bool,
    subtitle: &str,
) -> SettingsProviderInfoViewState {
    let state_text = if is_enabled {
        t!("provider.state.enabled").to_string()
    } else {
        t!("provider.state.disabled").to_string()
    };
    let source_text = provider
        .filter(|provider| !provider.supports_refresh())
        .map(|_| t!("provider.source.reference").to_string())
        .unwrap_or_else(|| t!("provider.source.auto").to_string());
    let updated_text = provider
        .filter(|provider| !provider.supports_refresh())
        .map(|_| t!("provider.not_applicable").to_string())
        .unwrap_or_else(|| {
            provider
                .map(format_provider_updated_at)
                .unwrap_or_else(|| t!("provider.not_fetched").to_string())
        });

    let (status_text, status_kind) = provider
        .map(|provider| {
            if !provider.supports_refresh() {
                let label = match provider.provider_capability {
                    ProviderCapability::Informational => t!("provider.status.reference_only"),
                    ProviderCapability::Placeholder => t!("provider.status.not_monitorable"),
                    ProviderCapability::Monitorable => unreachable!(),
                }
                .to_string();
                return (label, SettingsProviderStatusKind::Neutral);
            }

            match provider.connection {
                ConnectionStatus::Connected
                    if provider.update_status == Some(UpdateStatus::Failed) =>
                {
                    // 数据仍在展示（陈旧旧值），但最近一次刷新失败：
                    // 状态行必须降为错误，不能继续绿色「运行中」冒充正常
                    (
                        t!("provider.status.update_failed").to_string(),
                        SettingsProviderStatusKind::Error,
                    )
                }
                ConnectionStatus::Connected => (
                    t!("provider.status.operational").to_string(),
                    SettingsProviderStatusKind::Success,
                ),
                ConnectionStatus::Disconnected => (
                    t!("provider.status.not_detected").to_string(),
                    SettingsProviderStatusKind::Neutral,
                ),
                ConnectionStatus::Refreshing => (
                    t!("provider.status.refreshing").to_string(),
                    SettingsProviderStatusKind::Neutral,
                ),
                ConnectionStatus::Error => (
                    t!("provider.status.error").to_string(),
                    SettingsProviderStatusKind::Error,
                ),
            }
        })
        .unwrap_or_else(|| {
            (
                t!("provider.status.unknown").to_string(),
                SettingsProviderStatusKind::Neutral,
            )
        });

    let can_refresh = provider.is_some_and(ProviderStatus::supports_refresh);
    let summary_text = if !is_enabled {
        format!("{state_text} · {subtitle}")
    } else if !can_refresh {
        subtitle.to_string()
    } else {
        match status_kind {
            SettingsProviderStatusKind::Success => format!("{subtitle} · {updated_text}"),
            SettingsProviderStatusKind::Error => {
                // 失败已由色点 / status_kind 表达；有陈旧数据时摘要只保留来源 + 相对时间，
                // 避免叠上 updated_text 里的「更新失败 · 数据年龄」。
                if let Some(instant) = provider.and_then(|p| p.last_refreshed_instant) {
                    format!(
                        "{subtitle} · {}",
                        format_relative_refresh_age(instant.elapsed().as_secs())
                    )
                } else {
                    format!("{subtitle} · {status_text}")
                }
            }
            SettingsProviderStatusKind::Neutral => format!("{subtitle} · {status_text}"),
        }
    };

    SettingsProviderInfoViewState {
        summary_text,
        state_text,
        source_text,
        updated_text,
        status_text,
        status_kind,
    }
}

fn settings_provider_usage_view_state(
    provider: Option<&ProviderStatus>,
    is_enabled: bool,
    quota_rules: &crate::models::QuotaRules,
) -> SettingsProviderUsageViewState {
    if !is_enabled {
        return SettingsProviderUsageViewState::Disabled {
            message: t!("provider.enable_tracking").to_string(),
        };
    }

    let Some(provider) = provider else {
        return SettingsProviderUsageViewState::Missing {
            message: t!("provider.not_available").to_string(),
        };
    };

    if !provider.supports_refresh() {
        return SettingsProviderUsageViewState::Empty {
            message: format_non_monitoring_message(provider),
        };
    }

    let resets = super::format::rate_limit_reset_section(&provider.rate_limit_resets);
    if !provider.quotas.is_empty() || resets.is_some() {
        return SettingsProviderUsageViewState::Quotas {
            quotas: provider
                .quotas
                .iter()
                .map(|quota| quota_display_view_state(quota, quota_rules))
                .collect(),
            resets,
        };
    }

    if provider.connection == ConnectionStatus::Error {
        return SettingsProviderUsageViewState::Error {
            title: t!(
                "provider.last_fetch_failed",
                name = provider.display_label()
            )
            .to_string(),
            message: provider
                .last_failure
                .as_ref()
                .map(format_user_failure_message)
                .unwrap_or_else(|| t!("provider.unknown_error").to_string()),
        };
    }

    SettingsProviderUsageViewState::Empty {
        message: t!("provider.no_usage").to_string(),
    }
}

fn provider_quota_threshold_units(
    session: &AppSession,
    id: &ProviderId,
    provider: Option<&ProviderStatus>,
    effective_rules: &crate::models::QuotaRules,
) -> Vec<QuotaThresholdUnitViewState> {
    let has_measured_quotas = provider.is_some_and(|p| {
        p.quotas
            .iter()
            .filter_map(crate::models::QuotaInfo::threshold_measurement)
            .next()
            .is_some()
    });
    QuotaThresholdUnit::ALL
        .iter()
        .copied()
        .filter(|&unit| {
            if !has_measured_quotas {
                return true;
            }
            let in_quotas = provider.is_some_and(|p| {
                p.quotas
                    .iter()
                    .filter_map(crate::models::QuotaInfo::threshold_measurement)
                    .any(|m| m.unit == unit)
            });
            let has_override = session
                .settings
                .provider
                .quota_threshold_override(id, unit)
                .is_some();
            in_quotas || has_override
        })
        .map(|unit| QuotaThresholdUnitViewState {
            unit,
            override_thresholds: session.settings.provider.quota_threshold_override(id, unit),
            effective: effective_rules.thresholds(unit),
        })
        .collect()
}

fn settings_provider_subtitle(provider: &ProviderStatus) -> String {
    if !provider.supports_refresh() {
        return match provider.provider_capability {
            ProviderCapability::Informational => t!("provider.detail.reference_only").to_string(),
            ProviderCapability::Placeholder => t!("provider.detail.not_monitorable").to_string(),
            ProviderCapability::Monitorable => unreachable!(),
        };
    }

    provider_source_label(provider)
}
#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
