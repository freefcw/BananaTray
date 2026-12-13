use log::debug;

use crate::application::{
    AppEffect, ContextEffect, RefreshEffect, SettingsEffect, TrayIconRequest,
};
use crate::models::{NavTab, ProviderId, SettingsCapability, TrayIconStyle};
use crate::refresh::RefreshReason;

use super::super::state::{AppSession, ProviderDetailTab, SettingsModalState};
use super::refresh::request_provider_refresh;
use super::shared::{build_config_sync_request, provider_supports_refresh};

pub(super) fn select_settings_provider(
    session: &mut AppSession,
    id: ProviderId,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    // 中转站表单打开时忽略侧栏点击：
    // 避免 selected_provider 与表单编辑目标不一致的分叉状态
    if session.settings_ui.modal.is_newapi_form()
        || session.settings_ui.modal.is_script_provider_form()
    {
        return;
    }
    session.settings_ui.selected_provider = id;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    // 侧栏点选总是归位到配置子页签，避免把上一个服务商的「用量与历史」带到下一个
    session.settings_ui.provider_detail_tab = ProviderDetailTab::Settings;
    // 点选已有服务商时退出 picker / 取消正在确认中的二次状态
    session.settings_ui.modal = SettingsModalState::Idle;
    super::history::begin_history_load(session, now_ms, effects);
}

pub(super) fn set_provider_detail_tab(
    session: &mut AppSession,
    tab: ProviderDetailTab,
    effects: &mut Vec<AppEffect>,
) {
    if session.settings_ui.provider_detail_tab == tab {
        return;
    }
    session.settings_ui.provider_detail_tab = tab;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    if matches!(
        session.settings_ui.modal,
        SettingsModalState::ConfirmingClearProviderHistory
            | SettingsModalState::ConfirmingDeleteNewApi
            | SettingsModalState::ConfirmingDeleteScriptProvider
            | SettingsModalState::ConfirmingDeleteAccount { .. }
    ) {
        session.settings_ui.modal = SettingsModalState::Idle;
    }
    effects.push(ContextEffect::Render.into());
}

pub(super) fn set_token_editing(
    session: &mut AppSession,
    provider_id: ProviderId,
    editing: bool,
    effects: &mut Vec<AppEffect>,
) {
    session.settings_ui.token_editing_provider = if editing { Some(provider_id) } else { None };
    effects.push(ContextEffect::Render.into());
}

pub(super) fn save_provider_token(
    session: &mut AppSession,
    provider_id: ProviderId,
    token: String,
    effects: &mut Vec<AppEffect>,
) {
    let token = token.trim().to_string();
    if !token.is_empty() {
        // 从 ProviderStatus 获取 credential_key，通用化 token 存储
        let credential_key = session
            .provider_store
            .find_by_id(&provider_id)
            .and_then(|p| match &p.settings_capability {
                SettingsCapability::TokenInput(config) => Some(config.credential_key),
                _ => None,
            });
        if let Some(key) = credential_key {
            if session.settings.provider.credentials.get_credential(key) != Some(token.as_str()) {
                session.alert_engine.reset_usage(&provider_id);
            }
            session
                .settings
                .provider
                .credentials
                .set_credential(key, token);
            effects.push(SettingsEffect::PersistSettings.into());
            effects.push(RefreshEffect::SendRequest(build_config_sync_request(session)).into());
        }
    }
    session.settings_ui.token_editing_provider = None;
    effects.push(ContextEffect::Render.into());
}

pub(super) fn move_provider_to_index(
    session: &mut AppSession,
    id: ProviderId,
    target_index: usize,
    effects: &mut Vec<AppEffect>,
) {
    let custom_ids = session.provider_store.custom_provider_ids();
    let moved = session
        .settings
        .provider
        .move_provider_to_index(&id, target_index, &custom_ids);
    if moved {
        effects.push(SettingsEffect::PersistSettings.into());
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn toggle_provider(
    session: &mut AppSession,
    id: ProviderId,
    effects: &mut Vec<AppEffect>,
) {
    let new_val = !session.settings.provider.is_enabled(&id);
    debug!(
        target: "providers",
        "toggling provider {} from {} to {}",
        id,
        !new_val,
        new_val
    );
    session.settings.provider.set_enabled(&id, new_val);

    if new_val {
        session.nav.switch_to(NavTab::Provider(id.clone()));
    } else {
        session.alert_engine.reset_usage(&id);
        let providers = &session.provider_store.providers;
        session
            .nav
            .fallback_on_disable(&id, providers, &session.settings);
    }

    effects.push(SettingsEffect::PersistSettings.into());
    effects.push(RefreshEffect::SendRequest(build_config_sync_request(session)).into());
    if new_val {
        if provider_supports_refresh(session, &id) {
            request_provider_refresh(session, id, RefreshReason::ProviderToggled, effects);
        } else {
            effects.push(ContextEffect::Render.into());
        }
    } else {
        // Provider 被禁用后需重新计算动态图标（禁用项退出综合状态）
        if session.settings.display.tray_icon_style == TrayIconStyle::Dynamic
            && !session.popup_visible
        {
            let status = session.worst_enabled_provider_status();
            effects
                .push(ContextEffect::ApplyTrayIcon(TrayIconRequest::DynamicStatus(status)).into());
        }
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn open_dashboard(session: &AppSession, id: ProviderId, effects: &mut Vec<AppEffect>) {
    if let Some(provider) = session.provider_store.find_by_id(&id) {
        let url = provider.dashboard_url().trim();
        if !url.is_empty() {
            effects.push(ContextEffect::OpenUrl(url.to_string()).into());
        }
    }
}

pub(super) fn enter_add_provider(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    // 进入 picker 自动覆盖其他模态（含 NewAPI / 脚本表单和正在确认的二次态）
    session.settings_ui.modal = SettingsModalState::AddingProvider;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    effects.push(ContextEffect::Render.into());
}

pub(super) fn cancel_add_provider(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    if session.settings_ui.modal.is_adding_provider() {
        session.settings_ui.modal = SettingsModalState::Idle;
    }
    session.settings_ui.token_editing_provider = None;
    effects.push(ContextEffect::Render.into());
}

pub(super) fn add_provider_to_sidebar(
    session: &mut AppSession,
    id: ProviderId,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    if session.settings.provider.add_to_sidebar(&id) {
        effects.push(SettingsEffect::PersistSettings.into());
    }
    session.settings_ui.modal = SettingsModalState::Idle;
    session.settings_ui.selected_provider = id;
    session.settings_ui.provider_detail_tab = ProviderDetailTab::Settings;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    super::history::begin_history_load(session, now_ms, effects);
    effects.push(ContextEffect::Render.into());
}

pub(super) fn remove_provider_from_sidebar(
    session: &mut AppSession,
    id: ProviderId,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    // 先离开二次确认态，无论 sidebar 操作是否成功
    if session.settings_ui.modal.is_confirming_remove_provider() {
        session.settings_ui.modal = SettingsModalState::Idle;
    }
    if session.settings.provider.remove_from_sidebar(&id) {
        // remove_from_sidebar 已在模型层同时置 enabled = false，无需重复调用 set_enabled
        session.alert_engine.reset_usage(&id);
        // 导航回退
        let providers = &session.provider_store.providers;
        session
            .nav
            .fallback_on_disable(&id, providers, &session.settings);
        // 选中下一个可用项
        let custom_ids = session.provider_store.custom_provider_ids();
        let remaining = session.settings.provider.sidebar_provider_ids(&custom_ids);
        if remaining.is_empty() {
            session.settings_ui.modal = SettingsModalState::AddingProvider;
        } else {
            session.settings_ui.selected_provider = session.first_sidebar_provider();
            session.settings_ui.provider_detail_tab = ProviderDetailTab::Settings;
            super::history::begin_history_load(session, now_ms, effects);
        }
        effects.push(SettingsEffect::PersistSettings.into());
        effects.push(RefreshEffect::SendRequest(build_config_sync_request(session)).into());
    }
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    effects.push(ContextEffect::Render.into());
}

pub(super) fn confirm_remove_provider(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    session.settings_ui.modal = SettingsModalState::ConfirmingRemoveProvider;
    session.settings_ui.token_editing_provider = None;
    session.settings_ui.close_dropdowns();
    effects.push(ContextEffect::Render.into());
}

pub(super) fn cancel_remove_provider(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    if session.settings_ui.modal.is_confirming_remove_provider() {
        session.settings_ui.modal = SettingsModalState::Idle;
    }
    session.settings_ui.token_editing_provider = None;
    effects.push(ContextEffect::Render.into());
}
