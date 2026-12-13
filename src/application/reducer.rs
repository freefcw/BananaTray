mod accounts;
mod debug;
mod history;
mod newapi;
mod provider_sidebar;
mod refresh;
mod script_provider;
mod settings;
mod shared;
mod token_input;

use super::state::AppSession;
use crate::application::{AppAction, AppEffect};

pub use shared::build_config_sync_request;

#[derive(Debug, Clone, Copy)]
pub struct ReductionTime {
    pub wall_ms: i64,
    pub monotonic: std::time::Instant,
}

#[cfg(test)]
pub(crate) fn reduce(session: &mut AppSession, action: AppAction) -> Vec<AppEffect> {
    static MONOTONIC: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    reduce_at(
        session,
        action,
        ReductionTime {
            wall_ms: 1_800_000_000_000,
            monotonic: *MONOTONIC.get_or_init(std::time::Instant::now),
        },
    )
}

/// 将 action 穷尽分派到对应领域 reducer。
///
/// 这里直接解构 payload，避免先按家族转发后再用 `unreachable!` 做第二次 match。
/// 新增 `AppAction` 变体时，编译器会要求在此补齐唯一的分派入口。
pub fn reduce_at(
    session: &mut AppSession,
    action: AppAction,
    time: ReductionTime,
) -> Vec<AppEffect> {
    let mut effects = Vec::new();
    let had_active_oauth_login = session.settings_ui.modal.has_active_oauth_login();
    let is_oauth_finished = matches!(action, AppAction::OAuthLoginFinished { .. });
    let token_query_update = match &action {
        AppAction::SettingsWindowOpened
        | AppAction::SaveProviderToken { .. }
        | AppAction::RefreshEventReceived(crate::refresh::RefreshEvent::ProvidersReloaded {
            ..
        }) => token_input::QueryUpdate::Invalidate,
        AppAction::RefreshTokenInputState => token_input::QueryUpdate::Recheck,
        _ => token_input::QueryUpdate::Sync,
    };

    // 后台完成动作不会改变用户正在操作的表单上下文；其余前台动作一旦发生，
    // 迟到的保存失败仍回滚持久状态，但不得再恢复旧表单覆盖新输入。
    if !action.preserves_custom_provider_form_context() {
        session
            .settings_ui
            .invalidate_custom_provider_save_context();
    }

    match action {
        AppAction::BeginAddAccount(kind) => accounts::begin_add(session, kind, &mut effects),
        AppAction::BeginEditAccount(id) => accounts::begin_edit(session, id, &mut effects),
        AppAction::SubmitAccount(submission) => {
            accounts::submit(session, submission, time.wall_ms, &mut effects)
        }
        AppAction::StartOAuthLogin { label } => {
            accounts::start_oauth_login(session, label, &mut effects)
        }
        AppAction::CancelOAuthLogin => accounts::cancel_oauth_login(session, &mut effects),
        AppAction::OAuthLoginUrlReady {
            request_id,
            auth_url,
        } => accounts::oauth_login_url_ready(session, request_id, auth_url, &mut effects),
        AppAction::OAuthLoginFinished { request_id, result } => {
            accounts::oauth_login_finished(session, request_id, result, time.wall_ms, &mut effects)
        }
        AppAction::CancelAccountForm => accounts::cancel_form(session, &mut effects),
        AppAction::BeginDeleteAccount(id) => accounts::begin_delete(session, id, &mut effects),
        AppAction::ConfirmDeleteAccount(id) => accounts::delete(session, id, &mut effects),
        AppAction::CancelDeleteAccount => accounts::cancel_delete(session, &mut effects),
        AppAction::AccountWriteFinished { write, result } => {
            accounts::finish(session, *write, result, time.wall_ms, &mut effects)
        }
        AppAction::SelectNavTab(tab) => {
            settings::select_nav_tab(session, tab, time.wall_ms, &mut effects)
        }
        AppAction::SetSettingsTab(tab) => settings::set_settings_tab(session, tab, &mut effects),
        AppAction::SettingsWindowOpened => settings::settings_window_opened(session, &mut effects),
        AppAction::SettingsWindowClosed => token_input::window_closed(session),
        AppAction::RefreshTokenInputState => {}
        AppAction::TokenInputStateResolved {
            provider_id,
            request_id,
            display,
        } => {
            token_input::apply_resolved(session, provider_id, request_id, display, &mut effects);
        }
        AppAction::DebugRefreshStarted {
            provider_id,
            previous_log_level,
        } => debug::debug_refresh_started(session, provider_id, previous_log_level),
        AppAction::ToggleCadenceDropdown => {
            settings::toggle_cadence_dropdown(session, &mut effects)
        }
        AppAction::ToggleHistoryRetentionDropdown => {
            history::toggle_history_retention_dropdown(session, &mut effects)
        }
        AppAction::ToggleProviderHistoryRetentionDropdown => {
            history::toggle_provider_history_retention_dropdown(session, &mut effects)
        }
        AppAction::ToggleProviderQuotaCardStyleDropdown => {
            settings::toggle_provider_quota_card_style_dropdown(session, &mut effects)
        }
        AppAction::SetHistoryRange(range) => {
            history::set_history_range(session, range, time.wall_ms, &mut effects)
        }
        AppAction::BeginClearProviderHistory => {
            history::begin_clear_provider_history(session, &mut effects)
        }
        AppAction::CancelClearProviderHistory => {
            history::cancel_clear_provider_history(session, &mut effects)
        }
        AppAction::ConfirmClearProviderHistory => {
            history::confirm_clear_provider_history(session, time.wall_ms, &mut effects)
        }
        AppAction::BeginClearAllHistory => history::begin_clear_all_history(session, &mut effects),
        AppAction::CancelClearAllHistory => {
            history::cancel_clear_all_history(session, &mut effects)
        }
        AppAction::ConfirmClearAllHistory => {
            history::confirm_clear_all_history(session, time.wall_ms, &mut effects)
        }
        AppAction::ApplyHistoryRetention => {
            history::push_apply_retention(session, time.wall_ms, &mut effects)
        }
        AppAction::QuotaHistoryLoaded {
            scope,
            request_id,
            provider_id,
            outcome,
        } => history::apply_loaded(
            session,
            scope,
            request_id,
            provider_id,
            outcome,
            &mut effects,
        ),
        AppAction::SaveGlobalHotkey(hotkey) => {
            settings::save_global_hotkey(session, hotkey, &mut effects)
        }
        AppAction::SaveTrayPopupPosition(position) => {
            settings::save_tray_popup_position(session, position, &mut effects)
        }
        AppAction::GlobalHotkeyApplyFinished { requested, result } => {
            settings::finish_global_hotkey_apply(session, requested, result, &mut effects)
        }
        AppAction::UpdateSetting(change) => {
            settings::apply_setting_change(session, change, time.wall_ms, &mut effects)
        }
        AppAction::OpenSettings { provider } => {
            settings::open_settings(session, provider, time.wall_ms, &mut effects)
        }
        AppAction::OpenUrl(url) => settings::open_url(url, &mut effects),
        AppAction::PopupVisibilityChanged(visible) => {
            settings::popup_visibility_changed(session, visible, time.wall_ms, &mut effects)
        }
        AppAction::ToggleOverviewExpanded(id) => {
            settings::toggle_overview_expanded(session, id, &mut effects)
        }
        AppAction::ToggleHistoryChartExpanded {
            provider_id,
            quota_key,
        } => settings::toggle_history_chart_expanded(session, provider_id, quota_key, &mut effects),
        AppAction::QuitApp => settings::quit_app(&mut effects),

        AppAction::RefreshProvider { id, reason } => {
            refresh::request_provider_refresh(session, id, reason, &mut effects)
        }
        AppAction::RefreshAll => refresh::refresh_all_providers(session, &mut effects),
        AppAction::RefreshEventReceived(event) => {
            refresh::apply_refresh_event(session, event, time, &mut effects)
        }

        AppAction::ToggleDebugLogLevelDropdown => {
            debug::toggle_debug_log_level_dropdown(session, &mut effects)
        }
        AppAction::UpdateLogLevel(level) => debug::update_log_level(session, level, &mut effects),
        AppAction::SendDebugNotification(kind) => {
            debug::send_debug_notification(session, kind, &mut effects)
        }
        AppAction::OpenLogDirectory => debug::open_log_directory(&mut effects),
        AppAction::CopyToClipboard(text) => debug::copy_to_clipboard(text, &mut effects),
        AppAction::ToggleDebugProviderDropdown => {
            debug::toggle_debug_provider_dropdown(session, &mut effects)
        }
        AppAction::SelectDebugProvider(id) => {
            debug::select_debug_provider(session, id, &mut effects)
        }
        AppAction::DebugRefreshProvider => debug::debug_refresh_provider(session, &mut effects),
        AppAction::ClearDebugLogs => debug::clear_debug_logs(&mut effects),

        AppAction::SelectSettingsProvider(id) => {
            provider_sidebar::select_settings_provider(session, id, time.wall_ms, &mut effects)
        }
        AppAction::SetProviderDetailTab(tab) => {
            provider_sidebar::set_provider_detail_tab(session, tab, &mut effects)
        }
        AppAction::SetTokenEditing {
            provider_id,
            editing,
        } => provider_sidebar::set_token_editing(session, provider_id, editing, &mut effects),
        AppAction::SaveProviderToken { provider_id, token } => {
            provider_sidebar::save_provider_token(session, provider_id, token, &mut effects)
        }
        AppAction::MoveProviderToIndex { id, target_index } => {
            provider_sidebar::move_provider_to_index(session, id, target_index, &mut effects)
        }
        AppAction::ToggleProvider(id) => {
            provider_sidebar::toggle_provider(session, id, &mut effects)
        }
        AppAction::OpenDashboard(id) => provider_sidebar::open_dashboard(session, id, &mut effects),
        AppAction::EnterAddProvider => provider_sidebar::enter_add_provider(session, &mut effects),
        AppAction::CancelAddProvider => {
            provider_sidebar::cancel_add_provider(session, &mut effects)
        }
        AppAction::AddProviderToSidebar(id) => {
            provider_sidebar::add_provider_to_sidebar(session, id, time.wall_ms, &mut effects)
        }
        AppAction::RemoveProviderFromSidebar(id) => {
            provider_sidebar::remove_provider_from_sidebar(session, id, time.wall_ms, &mut effects)
        }
        AppAction::ConfirmRemoveProvider => {
            provider_sidebar::confirm_remove_provider(session, &mut effects)
        }
        AppAction::CancelRemoveProvider => {
            provider_sidebar::cancel_remove_provider(session, &mut effects)
        }

        AppAction::EnterAddNewApi => newapi::enter_add_newapi(session, &mut effects),
        AppAction::CancelAddNewApi => newapi::cancel_add_newapi(session, &mut effects),
        AppAction::SubmitNewApi(config) => newapi::submit_newapi(session, config, &mut effects),
        AppAction::NewApiSaveFinished {
            request_id,
            config,
            filename,
            original_id,
            is_editing,
            result,
        } => newapi::newapi_save_finished(
            session,
            newapi::NewApiSaveCompletion {
                request_id,
                config,
                filename,
                original_id,
                is_editing,
                result,
            },
            &mut effects,
        ),
        AppAction::EditNewApi { provider_id } => {
            newapi::edit_newapi(session, provider_id, &mut effects)
        }
        AppAction::NewApiLoadFinished {
            provider_id,
            result,
        } => newapi::newapi_load_finished(session, provider_id, result, &mut effects),
        AppAction::DeleteNewApi { provider_id } => {
            newapi::delete_newapi(session, provider_id, &mut effects)
        }
        AppAction::NewApiDeleteFinished {
            request_id,
            provider_id,
            result,
        } => newapi::newapi_delete_finished(
            session,
            request_id,
            provider_id,
            result,
            time.wall_ms,
            &mut effects,
        ),
        AppAction::ConfirmDeleteNewApi => newapi::confirm_delete_newapi(session, &mut effects),
        AppAction::CancelDeleteNewApi => newapi::cancel_delete_newapi(session, &mut effects),

        AppAction::EnterAddScriptProvider => {
            script_provider::enter_add_script_provider(session, &mut effects)
        }
        AppAction::CancelAddScriptProvider => {
            script_provider::cancel_add_script_provider(session, &mut effects)
        }
        AppAction::TestScriptProvider(config) => {
            script_provider::test_script_provider(session, config, &mut effects)
        }
        AppAction::ScriptProviderTestFinished { request_id, result } => {
            script_provider::script_provider_test_finished(
                session,
                request_id,
                result,
                &mut effects,
            )
        }
        AppAction::SubmitScriptProvider(config) => {
            script_provider::submit_script_provider(session, config, &mut effects)
        }
        AppAction::ScriptProviderSaveFinished {
            request_id,
            config,
            yaml_filename,
            script_filename,
            is_editing,
            result,
        } => script_provider::script_provider_save_finished(
            session,
            script_provider::ScriptProviderSaveCompletion {
                request_id,
                config,
                yaml_filename,
                script_filename,
                is_editing,
                result,
            },
            &mut effects,
        ),
        AppAction::EditScriptProvider { provider_id } => {
            script_provider::edit_script_provider(session, provider_id, &mut effects)
        }
        AppAction::ScriptProviderLoadFinished {
            provider_id,
            result,
        } => script_provider::script_provider_load_finished(
            session,
            provider_id,
            result,
            &mut effects,
        ),
        AppAction::DeleteScriptProvider { provider_id } => {
            script_provider::delete_script_provider(session, provider_id, &mut effects)
        }
        AppAction::ScriptProviderDeleteFinished {
            request_id,
            provider_id,
            result,
        } => script_provider::script_provider_delete_finished(
            session,
            request_id,
            provider_id,
            result,
            time.wall_ms,
            &mut effects,
        ),
        AppAction::ConfirmDeleteScriptProvider => {
            script_provider::confirm_delete_script_provider(session, &mut effects)
        }
        AppAction::CancelDeleteScriptProvider => {
            script_provider::cancel_delete_script_provider(session, &mut effects)
        }
    }

    // 任何离开或取消等待中 OAuth 登录表单的路径都必须立即停止本地回调监听，释放固定端口。
    if had_active_oauth_login
        && !is_oauth_finished
        && !session.settings_ui.modal.has_active_oauth_login()
    {
        effects.push(crate::application::SettingsEffect::CancelOAuthLogin.into());
    }

    token_input::sync_query(session, token_query_update, &mut effects);
    effects
}

#[cfg(test)]
#[path = "reducer_tests/mod.rs"]
mod tests;
