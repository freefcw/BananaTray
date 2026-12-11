use super::common::{has_effect, has_render, make_session, pid};
use crate::application::{
    reduce, AppAction, AppEffect, CommonEffect, ContextEffect, GlobalHotkeyError,
    NotificationEffect, RefreshEffect, SettingChange, SettingsEffect, TrayIconRequest,
};
use crate::models::{
    NavTab, ProviderId, ProviderKind, QuotaCardHistoryRange, QuotaCardStyle, RefreshData,
};
use crate::refresh::{RefreshEvent, RefreshOutcome, RefreshResult};

// ── Cadence Dropdown ────────────────────────────────

#[test]
fn toggle_cadence_dropdown_flips_state() {
    let mut session = make_session();
    assert!(!session.settings_ui.cadence_dropdown_open);

    let effects = reduce(&mut session, AppAction::ToggleCadenceDropdown);

    assert!(session.settings_ui.cadence_dropdown_open);
    assert!(has_render(&effects));

    reduce(&mut session, AppAction::ToggleCadenceDropdown);
    assert!(!session.settings_ui.cadence_dropdown_open);
}

#[test]
fn update_refresh_cadence_applies_setting_and_closes_dropdown() {
    let mut session = make_session();
    session.settings_ui.cadence_dropdown_open = true;

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::RefreshCadence(Some(15))),
    );

    assert_eq!(session.settings.system.refresh_interval_mins, 15);
    assert!(!session.settings_ui.cadence_dropdown_open);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(_)))
    )));
    assert!(has_render(&effects));
}

#[test]
fn save_global_hotkey_emits_runtime_effect_and_clears_error() {
    let mut session = make_session();
    session.settings_ui.global_hotkey_error = Some(GlobalHotkeyError::InvalidFormat);
    session.settings_ui.global_hotkey_error_candidate = Some("cmd-shift-j".to_string());

    let effects = reduce(
        &mut session,
        AppAction::SaveGlobalHotkey("Cmd+Shift+K".to_string()),
    );

    assert!(session.settings_ui.global_hotkey_error.is_none());
    assert!(session.settings_ui.global_hotkey_error_candidate.is_none());
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Context(ContextEffect::ApplyGlobalHotkey(hotkey))
            if hotkey == "Cmd+Shift+K"
    )));
    assert!(has_render(&effects));
}

#[test]
fn global_hotkey_completion_commits_persisted_value() {
    let mut session = make_session();
    let previous = session.settings.system.global_hotkey.clone();

    let effects = reduce(
        &mut session,
        AppAction::GlobalHotkeyApplyFinished {
            requested: "Cmd+Shift+K".to_string(),
            result: Ok("cmd-shift-k".to_string()),
        },
    );

    assert_ne!(session.settings.system.global_hotkey, previous);
    assert_eq!(session.settings.system.global_hotkey, "cmd-shift-k");
    assert!(session.settings_ui.global_hotkey_error.is_none());
    assert!(has_render(&effects));
}

#[test]
fn global_hotkey_completion_failure_preserves_previous_value() {
    let mut session = make_session();
    let previous = session.settings.system.global_hotkey.clone();

    let effects = reduce(
        &mut session,
        AppAction::GlobalHotkeyApplyFinished {
            requested: "cmd-shift-k".to_string(),
            result: Err(GlobalHotkeyError::PersistenceFailed),
        },
    );

    assert_eq!(session.settings.system.global_hotkey, previous);
    assert_eq!(
        session.settings_ui.global_hotkey_error,
        Some(GlobalHotkeyError::PersistenceFailed)
    );
    assert_eq!(
        session.settings_ui.global_hotkey_error_candidate.as_deref(),
        Some("cmd-shift-k")
    );
    assert!(has_render(&effects));
}

#[test]
fn save_tray_popup_position_updates_settings_once() {
    let mut session = make_session();
    let position = crate::models::SavedWindowPosition { x: 120.0, y: 80.0 };

    let effects = reduce(&mut session, AppAction::SaveTrayPopupPosition(position));

    assert_eq!(
        session.settings.display.tray_popup.linux_last_position,
        Some(position)
    );
    assert!(has_effect(&effects, |effect| matches!(
        effect,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));

    let effects = reduce(&mut session, AppAction::SaveTrayPopupPosition(position));
    assert!(
        effects.is_empty(),
        "unchanged position should not rewrite settings"
    );
}

// ── ToggleStartAtLogin ───────────────────────────────

#[test]
fn toggle_start_at_login_produces_sync_and_notification() {
    let mut session = make_session();
    assert!(!session.settings.system.start_at_login);

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleStartAtLogin),
    );

    assert!(session.settings.system.start_at_login);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::SyncAutoLaunch(true)))
    )));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Notification(
            NotificationEffect::AutoLaunchToggled { enabled: true }
        ))
    )));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
}

#[test]
fn toggle_start_at_login_round_trip() {
    let mut session = make_session();

    // enable
    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleStartAtLogin),
    );
    assert!(session.settings.system.start_at_login);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::SyncAutoLaunch(true)))
    )));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Notification(
            NotificationEffect::AutoLaunchToggled { enabled: true }
        ))
    )));

    // disable
    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleStartAtLogin),
    );
    assert!(!session.settings.system.start_at_login);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::SyncAutoLaunch(
            false
        )))
    )));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Notification(
            NotificationEffect::AutoLaunchToggled { enabled: false }
        ))
    )));
}

// ── ToggleShowAccountInfo ───────────────────────────

#[test]
fn toggle_show_account_info_flips_setting() {
    let mut session = make_session();
    assert!(session.settings.display.show_account_info); // default = true

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowAccountInfo),
    );

    assert!(!session.settings.display.show_account_info);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
}

#[test]
fn toggle_show_account_info_round_trip() {
    let mut session = make_session();

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowAccountInfo),
    );
    assert!(!session.settings.display.show_account_info);

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowAccountInfo),
    );
    assert!(session.settings.display.show_account_info);
}

// ── ToggleShowOverview ──────────────────────────────

#[test]
fn toggle_show_overview_off_switches_to_first_enabled_provider() {
    let mut session = make_session();
    session
        .settings
        .provider
        .set_enabled(&pid(ProviderKind::Claude), true);
    assert_eq!(session.nav.active_tab, NavTab::Overview);

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowOverview),
    );

    assert!(!session.settings.display.show_overview);
    assert!(matches!(session.nav.active_tab, NavTab::Provider(_)));
}

#[test]
fn toggle_show_overview_off_with_all_disabled_stays_on_overview() {
    let mut session = make_session();
    // 所有 provider 默认禁用，无需额外设置
    session.nav.switch_to(NavTab::Overview);

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowOverview),
    );

    assert!(!session.settings.display.show_overview);
    // default_provider_tab() 返回 None，tab 不切换
    assert_eq!(session.nav.active_tab, NavTab::Overview);
}

#[test]
fn toggle_show_overview_round_trip() {
    let mut session = make_session();
    session
        .settings
        .provider
        .set_enabled(&pid(ProviderKind::Claude), true);
    let initial_tab = session.nav.active_tab.clone();

    // 关闭 Overview
    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowOverview),
    );
    assert!(!session.settings.display.show_overview);
    let tab_after_close = session.nav.active_tab.clone();
    assert_ne!(tab_after_close, initial_tab); // 应该切换了

    // 重新打开 Overview
    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleShowOverview),
    );
    assert!(session.settings.display.show_overview);
    // 打开 Overview 不影响 active_tab
    assert_eq!(session.nav.active_tab, tab_after_close);
}

// ── SetTrayIconStyle ───────────────────────────────

#[test]
fn set_tray_icon_style_updates_setting_and_produces_effects() {
    use crate::models::TrayIconStyle;

    let mut session = make_session();
    assert_eq!(
        session.settings.display.tray_icon_style,
        TrayIconStyle::default()
    );

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetTrayIconStyle(TrayIconStyle::Colorful)),
    );

    assert_eq!(
        session.settings.display.tray_icon_style,
        TrayIconStyle::Colorful
    );
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Context(ContextEffect::ApplyTrayIcon(TrayIconRequest::Static(
            TrayIconStyle::Colorful
        )))
    )));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
}

#[test]
fn set_tray_icon_style_round_trip() {
    use crate::models::TrayIconStyle;

    let mut session = make_session();

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetTrayIconStyle(TrayIconStyle::Colorful)),
    );
    assert_eq!(
        session.settings.display.tray_icon_style,
        TrayIconStyle::Colorful
    );

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetTrayIconStyle(TrayIconStyle::Monochrome)),
    );
    assert_eq!(
        session.settings.display.tray_icon_style,
        TrayIconStyle::Monochrome
    );
}

#[test]
fn set_tray_icon_dynamic_produces_dynamic_status_effect() {
    use crate::models::{StatusLevel, TrayIconStyle};

    let mut session = make_session();
    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetTrayIconStyle(TrayIconStyle::Dynamic)),
    );

    assert_eq!(
        session.settings.display.tray_icon_style,
        TrayIconStyle::Dynamic
    );
    // 无已连接 provider → DynamicStatus(Green)
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Context(ContextEffect::ApplyTrayIcon(
            TrayIconRequest::DynamicStatus(StatusLevel::Green)
        ))
    )));
}

// ── PopupVisibilityChanged ────────────────────────────

#[test]
fn popup_closed_syncs_dynamic_icon() {
    use crate::models::{QuotaInfo, StatusLevel, TrayIconStyle};

    let mut session = make_session();
    session.settings.display.tray_icon_style = TrayIconStyle::Dynamic;
    session.popup_visible = true;
    // Claude 需处于启用状态才会计入综合状态
    session
        .settings
        .provider
        .set_enabled(&pid(ProviderKind::Claude), true);

    // 先让 Claude 有 Red 数据（在弹窗打开期间刷新，图标未更新）
    reduce(
        &mut session,
        AppAction::RefreshEventReceived(RefreshEvent::Finished(RefreshOutcome {
            reason: None,
            id: pid(ProviderKind::Claude),
            result: RefreshResult::Success {
                data: RefreshData {
                    quotas: vec![QuotaInfo::new("session", 95.0, 100.0)],
                    account_email: None,
                    account_tier: None,
                    source_label: None,
                    rate_limit_resets: Default::default(),
                },
            },
        })),
    );

    // 关闭弹窗 → 同步图标
    let effects = reduce(&mut session, AppAction::PopupVisibilityChanged(false));

    assert!(!session.popup_visible);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Context(ContextEffect::ApplyTrayIcon(
            TrayIconRequest::DynamicStatus(StatusLevel::Red)
        ))
    )));
}

#[test]
fn popup_opened_sets_flag_no_icon_effect() {
    use crate::models::TrayIconStyle;

    let mut session = make_session();
    session.settings.display.tray_icon_style = TrayIconStyle::Dynamic;

    let effects = reduce(&mut session, AppAction::PopupVisibilityChanged(true));

    assert!(session.popup_visible);
    assert!(!has_effect(&effects, |e| matches!(
        e,
        AppEffect::Context(ContextEffect::ApplyTrayIcon(_))
    )));
}

#[test]
fn popup_closed_in_static_mode_no_icon_effect() {
    use crate::models::TrayIconStyle;

    let mut session = make_session();
    session.settings.display.tray_icon_style = TrayIconStyle::Monochrome;
    session.popup_visible = true;

    let effects = reduce(&mut session, AppAction::PopupVisibilityChanged(false));

    assert!(!session.popup_visible);
    // 非 Dynamic 模式不产出图标更新
    assert!(!has_effect(&effects, |e| matches!(
        e,
        AppEffect::Context(ContextEffect::ApplyTrayIcon(_))
    )));
}

// ── SetQuotaDisplayMode ────────────────────────────

#[test]
fn set_quota_display_mode_updates_setting_and_produces_effects() {
    use crate::models::QuotaDisplayMode;

    let mut session = make_session();
    assert_eq!(
        session.settings.display.quota_display_mode,
        QuotaDisplayMode::Remaining
    );

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetQuotaDisplayMode(QuotaDisplayMode::Used)),
    );

    assert_eq!(
        session.settings.display.quota_display_mode,
        QuotaDisplayMode::Used
    );
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
}

#[test]
fn set_quota_display_mode_round_trip() {
    use crate::models::QuotaDisplayMode;

    let mut session = make_session();

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetQuotaDisplayMode(QuotaDisplayMode::Used)),
    );
    assert_eq!(
        session.settings.display.quota_display_mode,
        QuotaDisplayMode::Used
    );

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetQuotaDisplayMode(
            QuotaDisplayMode::Remaining,
        )),
    );
    assert_eq!(
        session.settings.display.quota_display_mode,
        QuotaDisplayMode::Remaining
    );
}

#[test]
fn set_quota_card_style_persists() {
    let mut session = make_session();
    assert_eq!(
        session.settings.display.quota_card_style,
        QuotaCardStyle::Bar
    );

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetQuotaCardStyle(QuotaCardStyle::Ring)),
    );

    assert_eq!(
        session.settings.display.quota_card_style,
        QuotaCardStyle::Ring
    );
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
}

#[test]
fn set_provider_quota_card_style_sets_and_clears_override() {
    let mut session = make_session();
    let claude = ProviderId::BuiltIn(ProviderKind::Claude);
    assert_eq!(
        session.settings.provider.quota_card_style_override(&claude),
        None
    );

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetProviderQuotaCardStyle {
            provider_id: claude.clone(),
            style: Some(QuotaCardStyle::Compact),
        }),
    );

    assert_eq!(
        session.settings.provider.quota_card_style_override(&claude),
        Some(QuotaCardStyle::Compact)
    );
    assert_eq!(
        session.settings.effective_quota_card_style(&claude),
        QuotaCardStyle::Compact
    );
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetProviderQuotaCardStyle {
            provider_id: claude.clone(),
            style: None,
        }),
    );
    assert_eq!(
        session.settings.provider.quota_card_style_override(&claude),
        None
    );
    assert_eq!(
        session.settings.effective_quota_card_style(&claude),
        session.settings.display.quota_card_style
    );
}

#[test]
fn provider_quota_card_style_dropdown_closes_on_navigation_and_window_transitions() {
    use crate::application::{ProviderDetailTab, SettingsTab};

    type SessionMutation = Box<dyn Fn(&mut crate::application::AppSession)>;
    let transitions: Vec<(&str, SessionMutation)> = vec![
        (
            "SetSettingsTab",
            Box::new(|s| {
                reduce(s, AppAction::SetSettingsTab(SettingsTab::Display));
            }),
        ),
        (
            "SettingsWindowOpened",
            Box::new(|s| {
                reduce(s, AppAction::SettingsWindowOpened);
            }),
        ),
        (
            "SettingsWindowClosed",
            Box::new(|s| {
                reduce(s, AppAction::SettingsWindowClosed);
            }),
        ),
        (
            "OpenSettings",
            Box::new(|s| {
                reduce(
                    s,
                    AppAction::OpenSettings {
                        provider: Some(pid(ProviderKind::Gemini)),
                    },
                );
            }),
        ),
        (
            "SelectSettingsProvider",
            Box::new(|s| {
                reduce(
                    s,
                    AppAction::SelectSettingsProvider(pid(ProviderKind::Gemini)),
                );
            }),
        ),
        (
            "SetProviderDetailTab",
            Box::new(|s| {
                reduce(
                    s,
                    AppAction::SetProviderDetailTab(ProviderDetailTab::UsageHistory),
                );
            }),
        ),
        (
            "EnterAddProvider",
            Box::new(|s| {
                reduce(s, AppAction::EnterAddProvider);
            }),
        ),
        (
            "AddProviderToSidebar",
            Box::new(|s| {
                reduce(
                    s,
                    AppAction::AddProviderToSidebar(pid(ProviderKind::Gemini)),
                );
            }),
        ),
        (
            "RemoveProviderFromSidebar",
            Box::new(|s| {
                reduce(
                    s,
                    AppAction::RemoveProviderFromSidebar(pid(ProviderKind::Claude)),
                );
            }),
        ),
        (
            "ConfirmRemoveProvider",
            Box::new(|s| {
                reduce(s, AppAction::ConfirmRemoveProvider);
            }),
        ),
        (
            "EnterAddNewApi",
            Box::new(|s| {
                reduce(s, AppAction::EnterAddNewApi);
            }),
        ),
        (
            "EnterAddScriptProvider",
            Box::new(|s| {
                reduce(s, AppAction::EnterAddScriptProvider);
            }),
        ),
    ];

    let mut session = make_session();
    let effects = reduce(
        &mut session,
        AppAction::ToggleProviderQuotaCardStyleDropdown,
    );
    assert!(session.settings_ui.provider_quota_card_style_dropdown_open);
    assert!(has_render(&effects));

    reduce(
        &mut session,
        AppAction::ToggleProviderQuotaCardStyleDropdown,
    );
    assert!(!session.settings_ui.provider_quota_card_style_dropdown_open);

    for (name, trigger) in transitions {
        let mut session = make_session();
        session.settings_ui.cadence_dropdown_open = true;
        session.settings_ui.history_retention_dropdown_open = true;
        session.settings_ui.provider_history_retention_dropdown_open = true;
        session.settings_ui.provider_quota_card_style_dropdown_open = true;
        trigger(&mut session);
        assert!(
            !session.settings_ui.provider_quota_card_style_dropdown_open,
            "{name} 应关闭样式覆盖下拉"
        );
        assert!(
            !session.settings_ui.cadence_dropdown_open
                && !session.settings_ui.history_retention_dropdown_open
                && !session.settings_ui.provider_history_retention_dropdown_open,
            "{name} 应一并关闭其余下拉"
        );
    }
}

#[test]
fn toggle_merge_history_charts_flips_and_persists() {
    let mut session = make_session();
    assert!(session.settings.display.merge_history_charts);

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleMergeHistoryCharts),
    );
    assert!(!session.settings.display.merge_history_charts);
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleMergeHistoryCharts),
    );
    assert!(session.settings.display.merge_history_charts);
}

// ── ToggleQuotaVisibility ──────────────────────────

#[test]
fn toggle_quota_visibility_updates_setting_and_produces_effects() {
    let mut session = make_session();
    let provider_id = pid(ProviderKind::Claude);
    assert!(session
        .settings
        .provider
        .is_quota_visible(&provider_id, "session"));

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleQuotaVisibility {
            provider_id: provider_id.clone(),
            quota_key: "session".to_string(),
        }),
    );

    assert!(!session
        .settings
        .provider
        .is_quota_visible(&provider_id, "session"));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
}

#[test]
fn toggle_quota_visibility_round_trip() {
    let mut session = make_session();
    let provider_id = pid(ProviderKind::Claude);

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleQuotaVisibility {
            provider_id: provider_id.clone(),
            quota_key: "weekly".to_string(),
        }),
    );
    assert!(!session
        .settings
        .provider
        .is_quota_visible(&provider_id, "weekly"));

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleQuotaVisibility {
            provider_id,
            quota_key: "weekly".to_string(),
        }),
    );
    assert!(session
        .settings
        .provider
        .is_quota_visible(&pid(ProviderKind::Claude), "weekly"));
}

// ── ToggleOverviewExpanded ─────────────────────────

/// 展开记忆只活在进程内，不写 settings.json
#[test]
fn toggle_overview_expanded_flips_session_state_without_persisting() {
    let mut session = make_session();
    let provider_id = pid(ProviderKind::Claude);
    assert!(!session.is_overview_expanded(&provider_id));

    let effects = reduce(
        &mut session,
        AppAction::ToggleOverviewExpanded(provider_id.clone()),
    );

    assert!(session.is_overview_expanded(&provider_id));
    assert!(has_render(&effects));
    assert!(!has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));

    reduce(
        &mut session,
        AppAction::ToggleOverviewExpanded(provider_id.clone()),
    );
    assert!(!session.is_overview_expanded(&provider_id));
}

#[test]
fn opening_settings_window_clears_previous_token_editor_without_changing_preferences() {
    let mut session = make_session();
    session.settings_ui.token_editing_provider = Some(pid(ProviderKind::Claude));
    session.settings_ui.modal = crate::application::SettingsModalState::AddingNewApi;
    session.settings_ui.pending_custom_provider_save_request_id = Some(7);
    let before = session.settings.clone();
    let effects = reduce(&mut session, AppAction::SettingsWindowOpened);
    assert!(session.settings_ui.token_editing_provider.is_none());
    assert_eq!(
        session.settings_ui.pending_custom_provider_save_request_id,
        Some(7)
    );
    assert_eq!(
        session.settings_ui.modal,
        crate::application::SettingsModalState::AddingNewApi
    );
    assert_eq!(
        session.settings.system.refresh_interval_mins,
        before.system.refresh_interval_mins
    );
    assert_eq!(session.settings.display.theme, before.display.theme);
    assert!(has_render(&effects));
}

#[test]
fn toggle_session_quota_notifications_resets_usage_baselines() {
    use crate::models::{QuotaInfo, RefreshData};

    let mut session = make_session();
    session.settings.notification.quota_usage_step_pct = 5;
    let claude = pid(ProviderKind::Claude);
    session.settings.provider.set_enabled(&claude, true);

    reduce(
        &mut session,
        AppAction::RefreshEventReceived(RefreshEvent::Finished(RefreshOutcome {
            reason: None,
            id: claude.clone(),
            result: RefreshResult::Success {
                data: RefreshData {
                    quotas: vec![QuotaInfo::new("session", 17.0, 100.0)],
                    account_email: None,
                    account_tier: None,
                    source_label: None,
                    rate_limit_resets: Default::default(),
                },
            },
        })),
    );

    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleSessionQuotaNotifications),
    );
    reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::ToggleSessionQuotaNotifications),
    );

    let effects = reduce(
        &mut session,
        AppAction::RefreshEventReceived(RefreshEvent::Finished(RefreshOutcome {
            reason: None,
            id: claude,
            result: RefreshResult::Success {
                data: RefreshData {
                    quotas: vec![QuotaInfo::new("session", 22.0, 100.0)],
                    account_email: None,
                    account_tier: None,
                    source_label: None,
                    rate_limit_resets: Default::default(),
                },
            },
        })),
    );
    assert!(!has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Notification(NotificationEffect::Quota { .. }))
    )));
}

#[test]
fn set_quota_card_history_range_persists_and_reloads_popup() {
    let mut session = make_session();
    assert_eq!(
        session.settings.display.quota_card_history_range,
        QuotaCardHistoryRange::Last24Hours
    );
    // 弹窗停在某个 provider 页时，改范围要重载配额卡折线。
    session
        .nav
        .switch_to(NavTab::Provider(pid(ProviderKind::Claude)));

    let effects = reduce(
        &mut session,
        AppAction::UpdateSetting(SettingChange::SetQuotaCardHistoryRange(
            QuotaCardHistoryRange::CurrentPeriod,
        )),
    );

    assert_eq!(
        session.settings.display.quota_card_history_range,
        QuotaCardHistoryRange::CurrentPeriod
    );
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));
    assert!(has_render(&effects));
    assert!(has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::History(crate::history::HistoryJob::Load(_)))
    )));
}

#[test]
fn toggle_history_chart_expanded_is_session_only() {
    let mut session = make_session();
    let id = pid(ProviderKind::Claude);

    let effects = reduce(
        &mut session,
        AppAction::ToggleHistoryChartExpanded {
            provider_id: id.clone(),
            quota_key: "session".to_string(),
        },
    );
    assert!(session.is_history_chart_expanded(&id, "session"));
    assert!(has_render(&effects));
    // 进程内记忆，不落盘。
    assert!(!has_effect(&effects, |e| matches!(
        e,
        AppEffect::Common(CommonEffect::Settings(SettingsEffect::PersistSettings))
    )));

    // 另一个 key 的放大互不影响。
    reduce(
        &mut session,
        AppAction::ToggleHistoryChartExpanded {
            provider_id: id.clone(),
            quota_key: "weekly".to_string(),
        },
    );
    assert!(session.is_history_chart_expanded(&id, "session"));
    assert!(session.is_history_chart_expanded(&id, "weekly"));

    reduce(
        &mut session,
        AppAction::ToggleHistoryChartExpanded {
            provider_id: id.clone(),
            quota_key: "session".to_string(),
        },
    );
    assert!(!session.is_history_chart_expanded(&id, "session"));
    assert!(session.is_history_chart_expanded(&id, "weekly"));
}
