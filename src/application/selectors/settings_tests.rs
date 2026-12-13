#![allow(deprecated)]
use super::*;
use crate::application::FormIdentity;
use crate::models::test_helpers::{
    make_test_provider as make_provider, setup_test_locale as setup_locale,
};
use crate::models::{
    AppSettings, ConnectionStatus, FailureReason, ProviderFailure, ProviderKind, ProviderStatus,
    QuotaInfo, QuotaLabelSpec, SettingsCapability, UpdateStatus,
};

fn pid(kind: ProviderKind) -> ProviderId {
    ProviderId::BuiltIn(kind)
}

fn make_session(
    settings: AppSettings,
    selected_provider: ProviderId,
    providers: Vec<ProviderStatus>,
) -> AppSession {
    let mut session = AppSession::new(settings, providers);
    session.settings_ui.selected_provider = selected_provider;
    session
}

fn test_failure(message: &str) -> ProviderFailure {
    ProviderFailure {
        reason: FailureReason::FetchFailed,
        advice: None,
        raw_detail: Some(message.to_string()),
    }
}

fn detail_snapshot(session: &AppSession) -> SettingsProviderDetailViewState {
    settings_providers_tab_view_state(session).detail
}

fn assert_detail_confirmation_flags(
    session: &AppSession,
    remove: bool,
    delete_newapi: bool,
    delete_script_provider: bool,
) {
    let detail = detail_snapshot(session);
    assert_eq!(detail.confirming_remove, remove);
    assert_eq!(detail.confirming_delete_newapi, delete_newapi);
    assert_eq!(
        detail.confirming_delete_script_provider,
        delete_script_provider
    );
}

fn detail_quota_visible(session: &AppSession, quota_key: &str) -> bool {
    detail_snapshot(session)
        .quota_visibility
        .iter()
        .find(|item| item.quota_key == quota_key)
        .unwrap_or_else(|| panic!("missing quota visibility item for key {quota_key}"))
        .visible
}

fn detail_quota_primary(session: &AppSession, quota_key: &str) -> bool {
    detail_snapshot(session)
        .quota_visibility
        .iter()
        .find(|item| item.quota_key == quota_key)
        .unwrap_or_else(|| panic!("missing quota visibility item for key {quota_key}"))
        .is_primary
}

#[test]
fn settings_providers_tab_respects_order_and_selection() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings {
        provider: crate::models::ProviderConfig {
            provider_layout: vec![
                crate::models::ProviderLayoutItem::new("gemini", true, false),
                crate::models::ProviderLayoutItem::new("claude", true, false),
                crate::models::ProviderLayoutItem::new("copilot", true, false),
            ],
            ..Default::default()
        },
        ..Default::default()
    };
    settings
        .provider
        .set_provider_enabled(ProviderKind::Gemini, true);
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);
    settings
        .provider
        .set_provider_enabled(ProviderKind::Copilot, true);

    let session = make_session(
        settings,
        pid(ProviderKind::Claude),
        vec![
            make_provider(ProviderKind::Gemini, ConnectionStatus::Connected),
            make_provider(ProviderKind::Claude, ConnectionStatus::Connected),
            make_provider(ProviderKind::Copilot, ConnectionStatus::Connected),
        ],
    );

    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(view_state.items[0].id, pid(ProviderKind::Gemini));
    assert!(!view_state.items[0].is_selected);
    assert_eq!(view_state.items[1].id, pid(ProviderKind::Claude));
    assert!(view_state.items[1].is_selected);
    assert_eq!(view_state.items[2].id, pid(ProviderKind::Copilot));
    assert!(!view_state.items[2].is_selected);
}

#[test]
fn settings_providers_tab_right_pane_defaults_to_detail() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(
        view_state.right_pane,
        SettingsProviderRightPaneViewState::Detail
    );
}

#[test]
fn settings_providers_tab_right_pane_reports_provider_picker() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    session.settings_ui.modal = SettingsModalState::AddingProvider;

    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(
        view_state.right_pane,
        SettingsProviderRightPaneViewState::ProviderPicker
    );
}

#[test]
fn settings_providers_tab_right_pane_reports_newapi_form() {
    use crate::models::NewApiEditData;

    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    let edit_data = NewApiEditData {
        display_name: "Relay".to_string(),
        base_url: "https://relay.example.com".to_string(),
        cookie: "c=1".to_string(),
        user_id: None,
        divisor: None,
        original_filename: "relay.yaml".to_string(),
        original_id: "relay-example-com:newapi".to_string(),
    };
    session.settings_ui.modal = SettingsModalState::EditingNewApi(edit_data.clone());

    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(
        view_state.right_pane,
        SettingsProviderRightPaneViewState::NewApiForm {
            identity: FormIdentity::NewApiEdit {
                original_filename: "relay.yaml".into()
            },
            edit_data: Some(edit_data)
        }
    );
}

#[test]
fn settings_providers_tab_right_pane_reports_add_form_identity() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    session.settings_ui.modal = SettingsModalState::AddingNewApi;

    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(
        view_state.right_pane,
        SettingsProviderRightPaneViewState::NewApiForm {
            identity: FormIdentity::NewApiAdd,
            edit_data: None,
        }
    );
}

#[test]
fn settings_providers_tab_right_pane_reports_script_form_identity() {
    use crate::models::ScriptProviderEditData;

    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    let edit_data = ScriptProviderEditData {
        display_name: "Script".to_string(),
        provider_id: "script:script".to_string(),
        interpreter: "python3".to_string(),
        timeout_ms: 12_000,
        script: "print(1)".to_string(),
        original_yaml_filename: "script.yaml".to_string(),
        original_script_filename: "script.py".to_string(),
    };
    session.settings_ui.modal = SettingsModalState::EditingScriptProvider(edit_data.clone());

    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(
        view_state.right_pane,
        SettingsProviderRightPaneViewState::ScriptProviderForm {
            identity: FormIdentity::ScriptProviderEdit {
                original_yaml_filename: "script.yaml".into(),
                original_script_filename: "script.py".into(),
            },
            edit_data: Some(edit_data),
            testing: false,
            test_result: None,
        }
    );
}

#[test]
fn settings_provider_detail_reports_disabled_usage() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, false);

    let session = make_session(
        settings,
        pid(ProviderKind::Claude),
        vec![make_provider(
            ProviderKind::Claude,
            ConnectionStatus::Disconnected,
        )],
    );

    let view_state = settings_providers_tab_view_state(&session);

    assert!(!view_state.detail.is_enabled);
    assert_eq!(view_state.detail.info.state_text, "Disabled");
    assert_eq!(view_state.detail.info.summary_text, "Disabled · Custom");
    assert!(matches!(
        view_state.detail.usage,
        SettingsProviderUsageViewState::Disabled { .. }
    ));
}

#[test]
fn settings_provider_detail_reports_confirming_actions() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    session.settings_ui.modal = SettingsModalState::ConfirmingRemoveProvider;
    assert_detail_confirmation_flags(&session, true, false, false);

    session.settings_ui.modal = SettingsModalState::ConfirmingDeleteNewApi;
    assert_detail_confirmation_flags(&session, false, true, false);

    session.settings_ui.modal = SettingsModalState::ConfirmingDeleteScriptProvider;
    assert_detail_confirmation_flags(&session, false, false, true);
}

#[test]
fn settings_provider_detail_confirmation_flags_track_reducer_actions() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    assert_detail_confirmation_flags(&session, false, false, false);

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::ConfirmRemoveProvider,
    );
    assert_detail_confirmation_flags(&session, true, false, false);

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::CancelRemoveProvider,
    );
    assert_detail_confirmation_flags(&session, false, false, false);

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::ConfirmDeleteNewApi,
    );
    assert_detail_confirmation_flags(&session, false, true, false);

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::CancelDeleteNewApi,
    );
    assert_detail_confirmation_flags(&session, false, false, false);

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::ConfirmDeleteScriptProvider,
    );
    assert_detail_confirmation_flags(&session, false, false, true);

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::CancelDeleteScriptProvider,
    );
    assert_detail_confirmation_flags(&session, false, false, false);
}

#[test]
fn settings_provider_subtitle_uses_display_source_label() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Copilot, true);

    let mut provider = make_provider(ProviderKind::Copilot, ConnectionStatus::Connected);
    provider.runtime_source_label = Some("github api".to_string());
    provider.last_refreshed_instant = Some(std::time::Instant::now());

    let session = make_session(settings, pid(ProviderKind::Copilot), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(view_state.detail.subtitle, "GitHub");
    assert!(!view_state.detail.subtitle.contains("github api"));
}

#[test]
fn settings_provider_detail_reports_error_usage() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Copilot, true);

    let mut provider = make_provider(ProviderKind::Copilot, ConnectionStatus::Error);
    provider.last_failure = Some(test_failure("boom"));

    let session = make_session(settings, pid(ProviderKind::Copilot), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);

    assert!(matches!(
        view_state.detail.settings_capability,
        SettingsCapability::TokenInput(_)
    ));
    assert_eq!(
        view_state.detail.info.status_kind,
        SettingsProviderStatusKind::Error
    );
    assert!(matches!(
        view_state.detail.usage,
        SettingsProviderUsageViewState::Error { .. }
    ));
}

#[test]
fn settings_status_row_marks_stale_refresh_failure() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Copilot, true);

    // 刷新失败但保留旧数据（mark_refresh_failed 有旧配额的分支）：
    // 连接仍是 Connected，状态行必须降为错误而不是绿色「运行中」
    let mut provider = make_provider(ProviderKind::Copilot, ConnectionStatus::Connected);
    provider.quotas = vec![QuotaInfo::new("test", 50.0, 100.0)];
    provider.last_refreshed_instant = Some(std::time::Instant::now());
    provider.update_status = Some(UpdateStatus::Failed);
    provider.last_failure = Some(test_failure("parse error"));

    let session = make_session(settings, pid(ProviderKind::Copilot), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(view_state.detail.info.status_text, "Last refresh failed");
    assert_eq!(
        view_state.detail.info.status_kind,
        SettingsProviderStatusKind::Error
    );
    // 更新时间列同步明示失败，不冒充正常相对时间
    assert_eq!(
        view_state.detail.info.updated_text,
        "Update failed · data just now"
    );
    assert_eq!(view_state.detail.info.summary_text, "Custom · just now");
}

#[test]
fn settings_provider_detail_marks_non_monitorable_provider() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Kilo, true);

    let provider = make_provider(ProviderKind::Kilo, ConnectionStatus::Disconnected);
    let session = make_session(settings, pid(ProviderKind::Kilo), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);

    assert!(!view_state.detail.can_refresh);
    assert!(!view_state.detail.show_quota_visibility);
    assert_eq!(view_state.detail.info.source_text, "Reference");
    assert_eq!(view_state.detail.info.updated_text, "Not applicable");
    assert_eq!(view_state.detail.info.status_text, "Not monitorable");
    assert!(matches!(
        view_state.detail.usage,
        SettingsProviderUsageViewState::Empty { .. }
    ));
}

// ── quota_visibility 构建 ────────────────────────────

#[test]
fn settings_detail_builds_quota_visibility_from_stable_key() {
    use crate::models::{QuotaInfo, QuotaType};

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);
    // 隐藏 session 类型配额
    settings
        .provider
        .toggle_quota_visibility(&pid(ProviderKind::Claude), "session".to_string());

    let mut provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    provider.quotas = vec![
        QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            30.0,
            100.0,
            QuotaType::Session,
            None,
        ),
        QuotaInfo::with_details(QuotaLabelSpec::Weekly, 50.0, 100.0, QuotaType::Weekly, None),
    ];

    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);

    assert_eq!(view_state.detail.quota_visibility.len(), 2);
    // Session 应被标记为不可见（使用 stable_key 匹配，不依赖 label）
    assert_eq!(view_state.detail.quota_visibility[0].quota_key, "session");
    assert!(!view_state.detail.quota_visibility[0].visible);
    // Weekly 应仍可见
    assert_eq!(view_state.detail.quota_visibility[1].quota_key, "weekly");
    assert!(view_state.detail.quota_visibility[1].visible);
}

#[test]
fn settings_detail_quota_visibility_tracks_toggle_action() {
    use crate::models::{QuotaInfo, QuotaType};

    let _locale_guard = setup_locale();
    let provider_id = pid(ProviderKind::Claude);
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);

    let mut provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    provider.quotas = vec![
        QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            30.0,
            100.0,
            QuotaType::Session,
            None,
        ),
        QuotaInfo::with_details(QuotaLabelSpec::Weekly, 50.0, 100.0, QuotaType::Weekly, None),
    ];

    let mut session = make_session(settings, provider_id.clone(), vec![provider]);
    assert!(detail_quota_visible(&session, "session"));

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::UpdateSetting(
            crate::application::SettingChange::ToggleQuotaVisibility {
                provider_id: provider_id.clone(),
                quota_key: "session".to_string(),
            },
        ),
    );
    assert!(!detail_quota_visible(&session, "session"));

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::UpdateSetting(
            crate::application::SettingChange::ToggleQuotaVisibility {
                provider_id,
                quota_key: "session".to_string(),
            },
        ),
    );
    assert!(detail_quota_visible(&session, "session"));
}

#[test]
fn settings_detail_quota_visibility_reports_primary() {
    use crate::models::QuotaType;

    let _locale_guard = setup_locale();
    let provider_id = pid(ProviderKind::Claude);
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);

    let mut provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    provider.quotas = vec![
        QuotaInfo::with_details(
            QuotaLabelSpec::Session,
            30.0,
            100.0,
            QuotaType::Session,
            None,
        ),
        QuotaInfo::with_details(QuotaLabelSpec::Weekly, 50.0, 100.0, QuotaType::Weekly, None),
    ];

    let mut session = make_session(settings, provider_id.clone(), vec![provider]);
    assert!(!detail_quota_primary(&session, "session"));

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::UpdateSetting(
            crate::application::SettingChange::TogglePrimaryQuota {
                provider_id: provider_id.clone(),
                quota_key: "session".to_string(),
            },
        ),
    );
    assert!(detail_quota_primary(&session, "session"));
    assert!(!detail_quota_primary(&session, "weekly"));

    crate::application::reduce(
        &mut session,
        crate::application::AppAction::UpdateSetting(
            crate::application::SettingChange::TogglePrimaryQuota {
                provider_id,
                quota_key: "session".to_string(),
            },
        ),
    );
    assert!(!detail_quota_primary(&session, "session"));
}

#[test]
fn settings_detail_quota_visibility_empty_when_no_quotas() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);

    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);

    assert!(view_state.detail.quota_visibility.is_empty());
}

// ── QuotaDisplayMode 透传 ────────────────────────────

#[test]
fn settings_detail_inherits_quota_display_mode() {
    use crate::models::QuotaDisplayMode;

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);
    settings.display.quota_display_mode = QuotaDisplayMode::Used;

    let session = make_session(
        settings,
        pid(ProviderKind::Claude),
        vec![make_provider(
            ProviderKind::Claude,
            ConnectionStatus::Connected,
        )],
    );

    let view_state = settings_providers_tab_view_state(&session);
    assert_eq!(view_state.detail.quota_display_mode, QuotaDisplayMode::Used);
}

#[test]
fn settings_detail_inherits_quota_card_style() {
    use crate::models::QuotaCardStyle;

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);
    settings.display.quota_card_style = QuotaCardStyle::Ring;

    let session = make_session(
        settings,
        pid(ProviderKind::Claude),
        vec![make_provider(
            ProviderKind::Claude,
            ConnectionStatus::Connected,
        )],
    );

    let view_state = settings_providers_tab_view_state(&session);
    assert_eq!(view_state.detail.quota_card_style, QuotaCardStyle::Ring);
}

#[test]
fn settings_detail_quota_card_style_override_wins() {
    use crate::models::QuotaCardStyle;

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);
    settings.display.quota_card_style = QuotaCardStyle::Bar;
    settings
        .provider
        .set_quota_card_style_override(&pid(ProviderKind::Claude), Some(QuotaCardStyle::Compact));

    let session = make_session(
        settings,
        pid(ProviderKind::Claude),
        vec![make_provider(
            ProviderKind::Claude,
            ConnectionStatus::Connected,
        )],
    );

    let view_state = settings_providers_tab_view_state(&session);
    assert_eq!(view_state.detail.quota_card_style, QuotaCardStyle::Compact);
    assert_eq!(
        view_state.detail.quota_card_style_override,
        Some(QuotaCardStyle::Compact)
    );
    assert_eq!(
        view_state.detail.global_quota_card_style,
        QuotaCardStyle::Bar
    );
}

// ── settings_capability 透传 ────────────────────────────

#[test]
fn settings_capability_none_for_plain_builtin() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);
    assert_eq!(
        view_state.detail.settings_capability,
        SettingsCapability::None
    );
}

#[test]
fn settings_capability_token_input_for_copilot() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Copilot, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Copilot), vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);
    assert!(matches!(
        view_state.detail.settings_capability,
        SettingsCapability::TokenInput(_)
    ));
}

#[test]
fn settings_capability_newapi_editable_for_custom_newapi() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let id = ProviderId::Custom("my-site:newapi".to_string());
    let metadata = crate::models::test_helpers::make_test_metadata(ProviderKind::Custom);
    let mut provider = ProviderStatus::new(id.clone(), metadata);
    provider.settings_capability = SettingsCapability::NewApiEditable {
        base_url: "https://my-site.com".to_string(),
    };
    let session = make_session(settings, id, vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);
    // 站点地址要原样带到详情视图，设置卡片靠它标明这张卡管的是哪个中转站
    assert_eq!(
        view_state.detail.settings_capability,
        SettingsCapability::NewApiEditable {
            base_url: "https://my-site.com".to_string()
        }
    );
}

#[test]
fn settings_capability_script_editable_for_custom_script() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let id = ProviderId::Custom("my-script:script".to_string());
    let metadata = crate::models::test_helpers::make_test_metadata(ProviderKind::Custom);
    let mut provider = ProviderStatus::new(id.clone(), metadata);
    provider.settings_capability = SettingsCapability::ScriptEditable {
        interpreter: "python3".to_string(),
    };
    let session = make_session(settings, id, vec![provider]);
    let view_state = settings_providers_tab_view_state(&session);
    assert_eq!(
        view_state.detail.settings_capability,
        SettingsCapability::ScriptEditable {
            interpreter: "python3".to_string()
        }
    );
}

#[test]
fn settings_capability_defaults_when_provider_missing() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    // 没有 provider 数据，capability 应为默认值 None
    let session = make_session(settings, pid(ProviderKind::Claude), vec![]);
    let view_state = settings_providers_tab_view_state(&session);
    assert_eq!(
        view_state.detail.settings_capability,
        SettingsCapability::None
    );
}

#[test]
fn settings_detail_reports_quota_usage_snapshot() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Claude, true);
    settings.notification.quota_usage_step_pct = 5;
    settings
        .provider
        .set_quota_usage_step(&pid(ProviderKind::Claude), Some(10));

    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    let detail = detail_snapshot(&session);

    assert_eq!(detail.quota_usage_step_pct, Some(10));
    assert_eq!(detail.global_quota_usage_step_pct, 5);
    assert!(detail.can_refresh);
}

#[test]
fn settings_detail_quota_usage_defaults_to_inherit() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    let detail = detail_snapshot(&session);

    assert_eq!(detail.quota_usage_step_pct, None);
    assert_eq!(detail.global_quota_usage_step_pct, 0);
}

#[test]
fn settings_detail_quota_usage_hidden_for_non_monitorable() {
    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Kilo, true);

    let provider = make_provider(ProviderKind::Kilo, ConnectionStatus::Disconnected);
    let session = make_session(settings, pid(ProviderKind::Kilo), vec![provider]);

    let detail = detail_snapshot(&session);

    assert!(!detail.can_refresh);
}

#[test]
fn settings_detail_quota_thresholds_expose_overrides_and_effective() {
    let _locale_guard = setup_locale();
    let custom_currency = crate::models::QuotaThresholds {
        warning: 20.0,
        critical: 5.0,
        notify: 2.0,
    };
    let mut settings = AppSettings::default();
    settings.provider.set_quota_threshold_override(
        &pid(ProviderKind::Claude),
        crate::models::QuotaThresholdUnit::Currency,
        Some(custom_currency),
    );

    let provider = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    let detail = detail_snapshot(&session);

    assert!(detail.show_quota_thresholds);
    assert_eq!(detail.quota_thresholds.len(), 3);

    let currency = detail
        .quota_thresholds
        .iter()
        .find(|u| u.unit == crate::models::QuotaThresholdUnit::Currency)
        .expect("currency unit entry");
    assert_eq!(currency.override_thresholds, Some(custom_currency));
    assert_eq!(currency.effective, custom_currency);

    let percentage = detail
        .quota_thresholds
        .iter()
        .find(|u| u.unit == crate::models::QuotaThresholdUnit::Percentage)
        .expect("percentage unit entry");
    assert_eq!(percentage.override_thresholds, None);
    assert_eq!(
        percentage.effective,
        crate::models::QuotaThresholds::DEFAULT_PERCENTAGE
    );
}

#[test]
fn settings_detail_quota_thresholds_shown_without_quota_data() {
    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let mut provider = make_provider(ProviderKind::Claude, ConnectionStatus::Disconnected);
    provider.quotas.clear();
    let session = make_session(settings, pid(ProviderKind::Claude), vec![provider]);

    let detail = detail_snapshot(&session);
    assert!(detail.show_quota_thresholds);
    assert_eq!(detail.quota_thresholds.len(), 3);
}

#[test]
fn settings_detail_quota_thresholds_filters_to_active_and_overridden_units() {
    use crate::models::{QuotaThresholdUnit, QuotaThresholds, QuotaType};

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    let mut provider = make_provider(ProviderKind::Codex, ConnectionStatus::Connected);
    provider.quotas = vec![
        QuotaInfo::with_details(QuotaLabelSpec::Weekly, 1.0, 100.0, QuotaType::Weekly, None),
        QuotaInfo::balance_only(
            QuotaLabelSpec::Credits,
            62500.0,
            None,
            QuotaType::Points,
            None,
        ),
    ];
    let session = make_session(
        settings.clone(),
        pid(ProviderKind::Codex),
        vec![provider.clone()],
    );
    let units: Vec<QuotaThresholdUnit> = detail_snapshot(&session)
        .quota_thresholds
        .into_iter()
        .map(|u| u.unit)
        .collect();
    assert_eq!(
        units,
        vec![QuotaThresholdUnit::Percentage, QuotaThresholdUnit::Amount]
    );

    // 若用户显式设置了货币阈值覆盖，即使当前配额无货币项也保留展示以便查看和恢复
    settings.provider.set_quota_threshold_override(
        &pid(ProviderKind::Codex),
        QuotaThresholdUnit::Currency,
        Some(QuotaThresholds::DEFAULT_CURRENCY),
    );
    let session_with_override = make_session(settings, pid(ProviderKind::Codex), vec![provider]);
    assert_eq!(
        detail_snapshot(&session_with_override)
            .quota_thresholds
            .len(),
        3
    );
}

#[test]
fn settings_detail_quota_thresholds_hidden_for_non_monitorable() {
    let _locale_guard = setup_locale();
    for kind in [ProviderKind::VertexAi, ProviderKind::Kilo] {
        let mut settings = AppSettings::default();
        settings.provider.set_provider_enabled(kind, true);
        let provider = make_provider(kind, ConnectionStatus::Disconnected);
        let session = make_session(settings, pid(kind), vec![provider]);

        assert!(
            !detail_snapshot(&session).show_quota_thresholds,
            "{kind:?} 不应显示阈值设置"
        );
    }
}

#[test]
fn custom_percentage_thresholds_apply_across_all_surfaces() {
    use crate::models::{QuotaDisplayMode, QuotaThresholdUnit, QuotaThresholds, StatusLevel};

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Gemini, true);
    settings.display.show_overview = true;
    settings.quota.set(
        QuotaThresholdUnit::Percentage,
        QuotaThresholds {
            warning: 80.0,
            critical: 40.0,
            notify: 30.0,
        },
    );

    let mut provider = make_provider(ProviderKind::Gemini, ConnectionStatus::Connected);
    provider.quotas = vec![QuotaInfo::new("session", 70.0, 100.0)];
    let mut session = make_session(settings, pid(ProviderKind::Gemini), vec![provider]);

    let assert_panel_red = |session: &AppSession| match provider_detail_view_state(
        session,
        &pid(ProviderKind::Gemini),
    ) {
        ProviderDetailViewState::Panel(panel) => match panel.body {
            ProviderBodyViewState::Quotas { quotas, .. } => {
                assert_eq!(quotas[0].status_level, StatusLevel::Red);
            }
            other => panic!("expected Quotas body, got {:?}", other),
        },
        other => panic!("expected Panel variant, got {:?}", other),
    };

    assert_panel_red(&session);

    match detail_snapshot(&session).usage {
        SettingsProviderUsageViewState::Quotas { quotas, .. } => {
            assert_eq!(quotas[0].status_level, StatusLevel::Red);
        }
        other => panic!("expected Quotas usage, got {:?}", other),
    }

    match &overview_view_state(&session).items[0].status {
        OverviewItemStatus::Quota { status_level, .. } => {
            assert_eq!(*status_level, StatusLevel::Red);
        }
        other => panic!("expected Quota status, got {:?}", other),
    }

    assert_eq!(session.worst_enabled_provider_status(), StatusLevel::Red);

    let snapshot = DBusQuotaSnapshot::from_session(&session);
    assert_eq!(snapshot.providers[0].worst_status, "Red");
    assert_eq!(snapshot.providers[0].quotas[0].status_level, "Red");

    session.settings.display.quota_display_mode = QuotaDisplayMode::Used;
    assert_panel_red(&session);
    assert_eq!(session.worst_enabled_provider_status(), StatusLevel::Red);
}

#[test]
fn currency_override_uses_native_remaining_for_status() {
    use crate::models::{QuotaThresholdUnit, QuotaThresholds, QuotaType, StatusLevel};

    let _locale_guard = setup_locale();
    let mut settings = AppSettings::default();
    settings
        .provider
        .set_provider_enabled(ProviderKind::Gemini, true);
    settings.provider.set_quota_threshold_override(
        &pid(ProviderKind::Gemini),
        QuotaThresholdUnit::Currency,
        Some(QuotaThresholds {
            warning: 20.0,
            critical: 5.0,
            notify: 2.0,
        }),
    );

    let mut provider = make_provider(ProviderKind::Gemini, ConnectionStatus::Connected);
    provider.quotas = vec![QuotaInfo::with_details(
        "credits",
        85.0,
        100.0,
        QuotaType::Credit,
        None,
    )];
    let session = make_session(settings, pid(ProviderKind::Gemini), vec![provider]);

    match provider_detail_view_state(&session, &pid(ProviderKind::Gemini)) {
        ProviderDetailViewState::Panel(panel) => match panel.body {
            ProviderBodyViewState::Quotas { quotas, .. } => {
                assert_eq!(quotas[0].status_level, StatusLevel::Yellow);
            }
            other => panic!("expected Quotas body, got {:?}", other),
        },
        other => panic!("expected Panel variant, got {:?}", other),
    }
}

#[test]
fn settings_provider_detail_tab_switches_and_normalizes_for_non_monitorable() {
    use crate::application::{reduce, AppAction, ProviderDetailTab};

    let _locale_guard = setup_locale();
    let settings = AppSettings::default();
    let claude = make_provider(ProviderKind::Claude, ConnectionStatus::Connected);
    let kilo = make_provider(ProviderKind::Kilo, ConnectionStatus::Disconnected);
    let mut session = make_session(settings, pid(ProviderKind::Claude), vec![claude, kilo]);

    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::Settings
    );

    session.settings_ui.token_editing_provider = Some(pid(ProviderKind::Claude));
    session.settings_ui.modal = SettingsModalState::ConfirmingClearProviderHistory;
    reduce(
        &mut session,
        AppAction::SetProviderDetailTab(ProviderDetailTab::UsageHistory),
    );
    assert_eq!(
        session.settings_ui.provider_detail_tab,
        ProviderDetailTab::UsageHistory
    );
    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::UsageHistory
    );
    assert!(session.settings_ui.token_editing_provider.is_none());
    assert_eq!(session.settings_ui.modal, SettingsModalState::Idle);

    // 侧栏点选把 session 子页签写回 Settings，不只是 selector 展示层归一化
    reduce(
        &mut session,
        AppAction::SelectSettingsProvider(pid(ProviderKind::Kilo)),
    );
    assert_eq!(
        session.settings_ui.provider_detail_tab,
        ProviderDetailTab::Settings
    );
    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::Settings
    );

    reduce(
        &mut session,
        AppAction::SetProviderDetailTab(ProviderDetailTab::UsageHistory),
    );
    assert_eq!(
        session.settings_ui.provider_detail_tab,
        ProviderDetailTab::UsageHistory
    );
    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::Settings
    );

    reduce(
        &mut session,
        AppAction::SelectSettingsProvider(pid(ProviderKind::Claude)),
    );
    assert_eq!(
        session.settings_ui.provider_detail_tab,
        ProviderDetailTab::Settings
    );
    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::Settings
    );

    // 从托盘打开指定 provider 设置或新添加 provider 到侧栏时，自动归位到 Settings 子页签
    reduce(
        &mut session,
        AppAction::SetProviderDetailTab(ProviderDetailTab::UsageHistory),
    );
    reduce(
        &mut session,
        AppAction::OpenSettings {
            provider: Some(pid(ProviderKind::Claude)),
        },
    );
    assert_eq!(
        session.settings_ui.provider_detail_tab,
        ProviderDetailTab::Settings
    );
    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::Settings
    );

    reduce(
        &mut session,
        AppAction::SetProviderDetailTab(ProviderDetailTab::UsageHistory),
    );
    reduce(
        &mut session,
        AppAction::AddProviderToSidebar(pid(ProviderKind::Copilot)),
    );
    assert_eq!(
        session.settings_ui.provider_detail_tab,
        ProviderDetailTab::Settings
    );
    assert_eq!(
        detail_snapshot(&session).detail_tab,
        ProviderDetailTab::Settings
    );
}

#[test]
fn settings_accounts_selector_exposes_picker_delete_state_and_legacy_accounts() {
    use crate::application::{AccountError, SettingsModalState};
    use crate::models::{AuthMethod, AuthSource, ProviderAccount};

    let mut settings = AppSettings::default();
    let legacy_id = ProviderId::Account(ProviderKind::Amp, "legacy".into());
    settings.provider.accounts.push(ProviderAccount {
        id: "legacy".into(),
        provider: "amp".into(),
        label: Some("Legacy".into()),
        source: AuthSource::Key,
    });
    settings.provider.register_discovered_accounts();
    settings.provider.remove_from_sidebar(&legacy_id);

    let mut codex = make_provider(ProviderKind::Codex, ConnectionStatus::Disconnected);
    codex.extra_auth_methods = vec![AuthMethod::OAuth];
    let amp = make_provider(ProviderKind::Amp, ConnectionStatus::Disconnected);
    let legacy_status = ProviderStatus::new(legacy_id.clone(), amp.metadata.clone());

    let mut session = AppSession::new(settings, vec![codex, amp, legacy_status]);
    session.account_write_pending = true;
    session.settings_ui.selected_provider = legacy_id.clone();
    session.settings_ui.modal = SettingsModalState::ConfirmingDeleteAccount {
        id: legacy_id.clone(),
        deleting: true,
        error: Some(AccountError::Save),
    };

    let tab = settings_providers_tab_view_state(&session);
    assert!(tab.account_write_pending);
    assert_eq!(tab.account_providers.len(), 1);
    assert_eq!(tab.account_providers[0].id, pid(ProviderKind::Codex));
    assert_eq!(tab.hidden_accounts.len(), 1);
    assert_eq!(tab.hidden_accounts[0].id, legacy_id);

    // 即使 Provider 自身 extra_auth_methods 为空，已有遗留账号仍须出现在 detail.accounts 中。
    assert!(tab.detail.account_methods.is_empty());
    assert_eq!(tab.detail.accounts.len(), 2);
    assert_eq!(tab.detail.accounts[1].id, legacy_id);
    assert!(tab.detail.account_write_pending);
    assert!(tab.detail.confirming_delete_account);
    assert!(tab.detail.deleting_account);
    assert_eq!(tab.detail.account_delete_error, Some(AccountError::Save));
}
