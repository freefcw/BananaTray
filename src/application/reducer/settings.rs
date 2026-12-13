use crate::application::{
    AppEffect, ContextEffect, NotificationEffect, RefreshEffect, SettingChange, SettingsEffect,
    TrayIconRequest,
};
use crate::models::{NavTab, ProviderId, QuotaRules, TrayIconStyle};
use std::collections::HashMap;

use super::super::state::{AppSession, ProviderDetailTab, SettingsModalState, SettingsTab};
use super::shared::{
    build_config_sync_request, resolve_tray_icon_request, sync_dynamic_icon_if_needed,
};

pub(super) fn select_nav_tab(
    session: &mut AppSession,
    tab: NavTab,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    session.nav.switch_to(tab);
    effects.push(ContextEffect::Render.into());
    super::history::begin_popup_history_load(session, now_ms, effects);
}

pub(super) fn settings_window_opened(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    session.settings_ui.token_input_query.window_open = true;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    effects.push(ContextEffect::Render.into());
}

pub(super) fn toggle_overview_expanded(
    session: &mut AppSession,
    provider_id: ProviderId,
    effects: &mut Vec<AppEffect>,
) {
    session.toggle_overview_expanded(&provider_id);
    effects.push(ContextEffect::Render.into());
}

pub(super) fn toggle_history_chart_expanded(
    session: &mut AppSession,
    provider_id: ProviderId,
    quota_key: String,
    effects: &mut Vec<AppEffect>,
) {
    session.toggle_history_chart_expanded(&provider_id, &quota_key);
    effects.push(ContextEffect::Render.into());
}

pub(super) fn set_settings_tab(
    session: &mut AppSession,
    tab: SettingsTab,
    effects: &mut Vec<AppEffect>,
) {
    session.settings_ui.active_tab = tab;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    // 历史清空确认画在某一个标签上。切走后按钮消失，但确认还挂着会挡住另一个清空。
    // NewAPI / 脚本表单和删除确认仍留在 Providers，切回来可以继续。
    if session.settings_ui.modal.is_account_modal()
        || session.settings_ui.modal.is_adding_provider()
        || session
            .settings_ui
            .modal
            .is_confirming_clear_provider_history()
        || session.settings_ui.modal.is_confirming_clear_all_history()
    {
        session.settings_ui.modal = SettingsModalState::Idle;
    }
    effects.push(ContextEffect::Render.into());
}

pub(super) fn toggle_cadence_dropdown(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    session.settings_ui.cadence_dropdown_open = !session.settings_ui.cadence_dropdown_open;
    if session.settings_ui.cadence_dropdown_open {
        session.settings_ui.history_retention_dropdown_open = false;
    }
    effects.push(ContextEffect::Render.into());
}

/// Provider 详情「额度样式」覆盖下拉开合（历史保留时长在另一子页签，切换子页签时会统一关闭）。
pub(super) fn toggle_provider_quota_card_style_dropdown(
    session: &mut AppSession,
    effects: &mut Vec<AppEffect>,
) {
    session.settings_ui.provider_quota_card_style_dropdown_open =
        !session.settings_ui.provider_quota_card_style_dropdown_open;
    effects.push(ContextEffect::Render.into());
}

pub(super) fn save_global_hotkey(
    session: &mut AppSession,
    hotkey: String,
    effects: &mut Vec<AppEffect>,
) {
    session.settings_ui.clear_global_hotkey_error();
    effects.push(ContextEffect::ApplyGlobalHotkey(hotkey).into());
    effects.push(ContextEffect::Render.into());
}

pub(super) fn save_tray_popup_position(
    session: &mut AppSession,
    position: crate::models::SavedWindowPosition,
    effects: &mut Vec<AppEffect>,
) {
    if session.settings.display.tray_popup.linux_last_position == Some(position) {
        return;
    }
    session.settings.display.tray_popup.linux_last_position = Some(position);
    effects.push(SettingsEffect::PersistSettings.into());
}

pub(super) fn finish_global_hotkey_apply(
    session: &mut AppSession,
    requested: String,
    result: Result<String, super::super::state::GlobalHotkeyError>,
    effects: &mut Vec<AppEffect>,
) {
    match result {
        Ok(persisted) => {
            session.settings.system.global_hotkey = persisted;
            session.settings_ui.clear_global_hotkey_error();
        }
        Err(error) => session
            .settings_ui
            .record_global_hotkey_error(requested, error),
    }
    effects.push(ContextEffect::Render.into());
}

pub(super) fn apply_setting_change(
    session: &mut AppSession,
    change: SettingChange,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    match change {
        SettingChange::ToggleAutoHideWindow => {
            session.settings.system.auto_hide_window = !session.settings.system.auto_hide_window;
        }
        SettingChange::ToggleStartAtLogin => {
            let new_val = !session.settings.system.start_at_login;
            session.settings.system.start_at_login = new_val;
            effects.push(SettingsEffect::SyncAutoLaunch(new_val).into());
            effects.push(NotificationEffect::AutoLaunchToggled { enabled: new_val }.into());
        }
        SettingChange::ToggleSessionQuotaNotifications => {
            session.settings.notification.session_quota_notifications =
                !session.settings.notification.session_quota_notifications;
            session.alert_engine.reset_all_usage();
        }
        SettingChange::ToggleNotificationSound => {
            session.settings.notification.notification_sound =
                !session.settings.notification.notification_sound;
        }
        SettingChange::ToggleShowDashboardButton => {
            session.settings.display.show_dashboard_button =
                !session.settings.display.show_dashboard_button;
        }
        SettingChange::ToggleShowRefreshButton => {
            session.settings.display.show_refresh_button =
                !session.settings.display.show_refresh_button;
        }
        SettingChange::ToggleShowDebugTab => {
            let new_val = !session.settings.display.show_debug_tab;
            session.settings.display.show_debug_tab = new_val;
            if !new_val && session.settings_ui.active_tab == SettingsTab::Debug {
                session.settings_ui.active_tab = SettingsTab::General;
            }
        }
        SettingChange::ToggleShowAccountInfo => {
            session.settings.display.show_account_info =
                !session.settings.display.show_account_info;
        }
        SettingChange::ToggleShowOverview => {
            let new_val = !session.settings.display.show_overview;
            session.settings.display.show_overview = new_val;
            // 关闭 Overview 时，如果当前在 Overview tab，则切换到第一个 Provider
            if !new_val && session.nav.active_tab == NavTab::Overview {
                if let Some(tab) = session.default_provider_tab() {
                    session.nav.switch_to(tab);
                }
            }
        }
        SettingChange::Theme(theme) => {
            session.settings.display.theme = theme;
        }
        SettingChange::Language(language) => {
            session.settings.display.language = language.clone();
            effects.push(SettingsEffect::ApplyLocale(language).into());
        }
        SettingChange::RefreshCadence(mins) => {
            session.settings.system.refresh_interval_mins = mins.unwrap_or(0);
            session.settings_ui.cadence_dropdown_open = false;
            effects.push(RefreshEffect::SendRequest(build_config_sync_request(session)).into());
        }
        SettingChange::SetHistoryRetentionDays(days) => {
            if !super::history::set_global_retention(session, days, now_ms, effects) {
                return;
            }
        }
        SettingChange::SetProviderHistoryRetentionDays { provider_id, days } => {
            if !super::history::set_provider_retention(session, provider_id, days, now_ms, effects)
            {
                return;
            }
        }
        SettingChange::SetTrayIconStyle(style) => {
            session.settings.display.tray_icon_style = style;
            effects.push(
                ContextEffect::ApplyTrayIcon(resolve_tray_icon_request(session, style)).into(),
            );
        }
        SettingChange::SetQuotaDisplayMode(mode) => {
            session.settings.display.quota_display_mode = mode;
        }
        SettingChange::SetQuotaCardStyle(style) => {
            session.settings.display.quota_card_style = style;
        }
        SettingChange::SetQuotaCardHistoryRange(range) => {
            session.settings.display.quota_card_history_range = range;
            // 时间范围变了：弹窗里的配额卡折线要按新范围重载。
            super::history::begin_popup_history_load(session, now_ms, effects);
        }
        SettingChange::SetNavTabStyle(style) => {
            session.settings.display.nav_tab_style = style;
        }
        SettingChange::ToggleNavStatusDots => {
            session.settings.display.nav_status_dots = !session.settings.display.nav_status_dots;
        }
        SettingChange::ToggleMergeHistoryCharts => {
            session.settings.display.merge_history_charts =
                !session.settings.display.merge_history_charts;
        }
        SettingChange::ToggleQuotaVisibility {
            provider_id,
            quota_key,
        } => {
            let prev_status = session.worst_enabled_provider_status();
            session
                .settings
                .provider
                .toggle_quota_visibility(&provider_id, quota_key);
            // 参与告警的配额集合变了：重建基线，避免把显隐切换误报成耗尽 / 恢复 / 用量下降。
            session.alert_engine.remove(&provider_id);
            // 隐藏的配额不参与状态颜色：托盘图标和 D-Bus 快照要跟着变。
            sync_dynamic_icon_if_needed(session, prev_status, effects);
            effects.push(ContextEffect::PublishQuotaSnapshot.into());
        }
        SettingChange::TogglePrimaryQuota {
            provider_id,
            quota_key,
        } => {
            // 主额度只影响总览折叠态展示，不参与状态颜色与告警，无需重建基线。
            session
                .settings
                .provider
                .toggle_primary_quota(&provider_id, quota_key);
        }
        SettingChange::SetQuotaUsageStep(step_pct) => {
            let old_step = session.settings.notification.quota_usage_step_pct;
            let new_step = step_pct.min(100);
            session.settings.notification.quota_usage_step_pct = new_step;
            if old_step != new_step {
                let inherited_ids: Vec<ProviderId> = session
                    .provider_store
                    .providers
                    .iter()
                    .map(|p| p.provider_id.clone())
                    .filter(|id| session.settings.provider.quota_usage_step(id).is_none())
                    .collect();
                for id in inherited_ids {
                    session.alert_engine.reset_usage(&id);
                }
            }
        }
        SettingChange::SetProviderQuotaUsageStep {
            provider_id,
            step_pct,
        } => {
            let global_step = session.settings.notification.quota_usage_step_pct;
            let old_effective = session
                .settings
                .provider
                .effective_quota_usage_step(&provider_id, global_step);
            session
                .settings
                .provider
                .set_quota_usage_step(&provider_id, step_pct);
            let new_effective = session
                .settings
                .provider
                .effective_quota_usage_step(&provider_id, global_step);
            if old_effective != new_effective {
                session.alert_engine.reset_usage(&provider_id);
            }
        }
        SettingChange::SetProviderQuotaCardStyle { provider_id, style } => {
            session
                .settings
                .provider
                .set_quota_card_style_override(&provider_id, style);
            session.settings_ui.provider_quota_card_style_dropdown_open = false;
        }
        SettingChange::SetGlobalQuotaThresholds { unit, thresholds } => {
            if thresholds.validate(unit).is_err() {
                return;
            }
            let prev_status = session.worst_enabled_provider_status();
            let prev_rules = snapshot_effective_quota_rules(session);
            session.settings.quota.set(unit, thresholds);
            rebaseline_quota_alert_changes(session, &prev_rules);
            sync_dynamic_icon_if_needed(session, prev_status, effects);
            effects.push(ContextEffect::PublishQuotaSnapshot.into());
        }
        SettingChange::SetProviderQuotaThresholds {
            provider_id,
            unit,
            thresholds,
        } => {
            if thresholds.is_some_and(|t| t.validate(unit).is_err()) {
                return;
            }
            let prev_status = session.worst_enabled_provider_status();
            let mut prev_rules = HashMap::new();
            prev_rules.insert(
                provider_id.clone(),
                session.settings.effective_quota_rules(&provider_id),
            );
            session
                .settings
                .provider
                .set_quota_threshold_override(&provider_id, unit, thresholds);
            rebaseline_quota_alert_changes(session, &prev_rules);
            sync_dynamic_icon_if_needed(session, prev_status, effects);
            effects.push(ContextEffect::PublishQuotaSnapshot.into());
        }
    }

    effects.push(SettingsEffect::PersistSettings.into());
    effects.push(ContextEffect::Render.into());
}

fn snapshot_effective_quota_rules(session: &AppSession) -> HashMap<ProviderId, QuotaRules> {
    session
        .provider_store
        .providers
        .iter()
        .map(|p| {
            (
                p.provider_id.clone(),
                session.settings.effective_quota_rules(&p.provider_id),
            )
        })
        .collect()
}

fn rebaseline_quota_alert_changes(
    session: &mut AppSession,
    prev_rules: &HashMap<ProviderId, QuotaRules>,
) {
    for provider in &session.provider_store.providers {
        let id = &provider.provider_id;
        let Some(old_rules) = prev_rules.get(id) else {
            continue;
        };
        let new_rules = session.settings.effective_quota_rules(id);
        let visible: Vec<_> = session
            .settings
            .provider
            .visible_quotas(id, &provider.quotas)
            .into_iter()
            .cloned()
            .collect();
        let notify_changed = visible
            .iter()
            .filter_map(|quota| quota.threshold_measurement())
            .any(|measurement| {
                old_rules.thresholds(measurement.unit).notify
                    != new_rules.thresholds(measurement.unit).notify
            });
        if notify_changed {
            session
                .alert_engine
                .rebaseline_alerts(id, &visible, &new_rules);
        }
    }
}

pub(super) fn open_settings(
    session: &mut AppSession,
    provider: Option<ProviderId>,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    session.settings_ui.close_dropdowns();
    if let Some(id) = provider {
        session.settings_ui.selected_provider = id;
        session.settings_ui.active_tab = SettingsTab::Providers;
        session.settings_ui.provider_detail_tab = ProviderDetailTab::Settings;
    }
    super::history::begin_history_load(session, now_ms, effects);
    effects.push(ContextEffect::OpenSettingsWindow.into());
}

pub(super) fn open_url(url: String, effects: &mut Vec<AppEffect>) {
    effects.push(ContextEffect::OpenUrl(url).into());
}

pub(super) fn popup_visibility_changed(
    session: &mut AppSession,
    visible: bool,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    session.popup_visible = visible;
    if visible {
        super::history::begin_popup_history_load(session, now_ms, effects);
    } else {
        // 弹窗关闭时同步图标为已启用 Provider 的综合状态
        if session.settings.display.tray_icon_style == TrayIconStyle::Dynamic {
            effects.push(
                ContextEffect::ApplyTrayIcon(TrayIconRequest::DynamicStatus(
                    session.worst_enabled_provider_status(),
                ))
                .into(),
            );
        }
    }
}

pub(super) fn quit_app(effects: &mut Vec<AppEffect>) {
    effects.push(ContextEffect::QuitApp.into());
}
