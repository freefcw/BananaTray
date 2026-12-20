use crate::application::{
    AccountError, AccountOAuthPayload, AccountSubmission, AccountWrite, AppEffect, ContextEffect,
    RefreshEffect, SettingsEffect,
};
use crate::models::{
    AuthMethod, AuthSource, ProviderAccount, ProviderId, ProviderKind, ProviderStatus,
};
use crate::oauth::{CpaOAuthRecord, OAuthFlowError};
use crate::refresh::RefreshReason;

use super::super::state::{AppSession, ProviderDetailTab, SettingsModalState as Modal};

pub(super) fn begin_add(s: &mut AppSession, kind: ProviderKind, effects: &mut Vec<AppEffect>) {
    if s.account_write_pending {
        return;
    }
    if s.provider_store
        .find_by_id(&ProviderId::BuiltIn(kind))
        .is_some_and(|p| !p.extra_auth_methods.is_empty())
    {
        s.settings_ui.close_dropdowns();
        s.settings_ui.token_editing_provider = None;
        s.settings_ui.modal = Modal::AccountForm {
            kind,
            id: None,
            from_picker: s.settings_ui.modal.is_adding_provider(),
            saving: false,
            oauth_login_request_id: None,
            oauth_login_label: String::new(),
            oauth_login_url: None,
            error: None,
        };
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn begin_edit(s: &mut AppSession, id: ProviderId, effects: &mut Vec<AppEffect>) {
    if s.account_write_pending {
        return;
    }
    if s.settings.provider.account_by_id(&id).is_some() {
        s.settings_ui.close_dropdowns();
        s.settings_ui.token_editing_provider = None;
        s.settings_ui.modal = Modal::AccountForm {
            kind: id.kind(),
            id: Some(id),
            from_picker: false,
            saving: false,
            oauth_login_request_id: None,
            oauth_login_label: String::new(),
            oauth_login_url: None,
            error: None,
        };
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn cancel_form(s: &mut AppSession, effects: &mut Vec<AppEffect>) {
    if let Modal::AccountForm {
        from_picker,
        saving: false,
        ..
    } = s.settings_ui.modal
    {
        s.settings_ui.modal = if from_picker {
            Modal::AddingProvider
        } else {
            Modal::Idle
        };
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn start_oauth_login(s: &mut AppSession, label: String, effects: &mut Vec<AppEffect>) {
    if s.account_write_pending {
        return;
    }
    let Modal::AccountForm {
        kind,
        ref id,
        saving: false,
        oauth_login_request_id: None,
        ..
    } = s.settings_ui.modal
    else {
        return;
    };
    let oauth_allowed = match id {
        Some(existing_id) => s
            .settings
            .provider
            .account_by_id(existing_id)
            .is_some_and(|account| matches!(account.source, AuthSource::OAuth)),
        None => s
            .provider_store
            .find_by_id(&ProviderId::BuiltIn(kind))
            .is_some_and(|provider| provider.extra_auth_methods.contains(&AuthMethod::OAuth)),
    };
    if !oauth_allowed {
        return;
    }
    s.settings_ui.oauth_login_request_id = s.settings_ui.oauth_login_request_id.wrapping_add(1);
    let request_id = s.settings_ui.oauth_login_request_id;
    if let Modal::AccountForm {
        oauth_login_request_id,
        oauth_login_label,
        oauth_login_url,
        error,
        ..
    } = &mut s.settings_ui.modal
    {
        *oauth_login_request_id = Some(request_id);
        *oauth_login_label = label;
        *oauth_login_url = None;
        *error = None;
    }
    effects.push(SettingsEffect::StartOAuthLogin { request_id, kind }.into());
    effects.push(ContextEffect::Render.into());
}

pub(super) fn oauth_login_url_ready(
    s: &mut AppSession,
    request_id: u64,
    auth_url: String,
    effects: &mut Vec<AppEffect>,
) {
    if let Modal::AccountForm {
        oauth_login_request_id: Some(active_id),
        oauth_login_url,
        ..
    } = &mut s.settings_ui.modal
    {
        if *active_id == request_id {
            *oauth_login_url = Some(auth_url);
            effects.push(ContextEffect::Render.into());
        }
    }
}

pub(super) fn cancel_oauth_login(s: &mut AppSession, effects: &mut Vec<AppEffect>) {
    if let Modal::AccountForm {
        oauth_login_request_id: slot @ Some(_),
        oauth_login_url,
        ..
    } = &mut s.settings_ui.modal
    {
        *slot = None;
        *oauth_login_url = None;
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn oauth_login_finished(
    s: &mut AppSession,
    request_id: u64,
    result: Result<Box<CpaOAuthRecord>, OAuthFlowError>,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    if s.account_write_pending {
        return;
    }
    let Modal::AccountForm {
        kind,
        ref id,
        saving: false,
        oauth_login_request_id: Some(active_id),
        ref oauth_login_label,
        ..
    } = s.settings_ui.modal
    else {
        return;
    };
    if active_id != request_id {
        return;
    }
    let id = id.clone();
    let label_input = oauth_login_label.clone();

    match result {
        Err(OAuthFlowError::Cancelled) => {
            if let Modal::AccountForm {
                oauth_login_request_id,
                oauth_login_url,
                ..
            } = &mut s.settings_ui.modal
            {
                *oauth_login_request_id = None;
                *oauth_login_url = None;
            }
            effects.push(ContextEffect::Render.into());
        }
        Err(err) => {
            let account_err = match err {
                OAuthFlowError::PortBusy => AccountError::OAuthPortBusy,
                OAuthFlowError::GeminiClientConfig => AccountError::GeminiClientConfig,
                _ => AccountError::OAuthFailed,
            };
            if let Modal::AccountForm {
                oauth_login_request_id,
                oauth_login_url,
                error,
                ..
            } = &mut s.settings_ui.modal
            {
                *oauth_login_request_id = None;
                *oauth_login_url = None;
                *error = Some(account_err);
            }
            effects.push(ContextEffect::Render.into());
        }
        Ok(record) => {
            let write = prepare_oauth_record(s, kind, id.as_ref(), &label_input, record, now_ms);
            if let Modal::AccountForm {
                saving,
                oauth_login_request_id,
                oauth_login_url,
                error,
                ..
            } = &mut s.settings_ui.modal
            {
                *oauth_login_request_id = None;
                *oauth_login_url = None;
                match write {
                    Ok(write) => {
                        *error = None;
                        *saving = true;
                        s.account_write_pending = true;
                        effects.push(SettingsEffect::WriteAccount(Box::new(write)).into());
                    }
                    Err(e) => *error = Some(e),
                }
            }
            effects.push(ContextEffect::Render.into());
        }
    }
}

pub(super) fn submit(
    s: &mut AppSession,
    input: AccountSubmission,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    if s.account_write_pending {
        return;
    }
    let Modal::AccountForm {
        kind,
        ref id,
        saving: false,
        oauth_login_request_id: None,
        ..
    } = s.settings_ui.modal
    else {
        return;
    };
    let write = prepare(s, kind, id.as_ref(), input, now_ms);
    if let Modal::AccountForm { saving, error, .. } = &mut s.settings_ui.modal {
        match write {
            Ok(write) => {
                *error = None;
                *saving = true;
                s.account_write_pending = true;
                effects.push(SettingsEffect::WriteAccount(Box::new(write)).into());
            }
            Err(e) => *error = Some(e),
        }
    }
    effects.push(ContextEffect::Render.into());
}

fn next_account_slug(s: &AppSession, kind: ProviderKind, now_ms: i64) -> String {
    (1..)
        .map(|n| format!("account-{now_ms}-{n}"))
        .find(|slug| {
            s.settings
                .provider
                .account_by_id(&ProviderId::Account(kind, slug.clone()))
                .is_none()
        })
        .expect("有限的账号列表")
}

fn prepare_oauth_record(
    s: &AppSession,
    kind: ProviderKind,
    id: Option<&ProviderId>,
    label_input: &str,
    record: Box<CpaOAuthRecord>,
    now_ms: i64,
) -> Result<AccountWrite, AccountError> {
    let config = &s.settings.provider;
    let creating = id.is_none();
    let trimmed_label = label_input.trim();
    let account = if let Some(existing_id) = id {
        let mut account = config
            .account_by_id(existing_id)
            .cloned()
            .ok_or(AccountError::Invalid)?;
        if !matches!(account.source, AuthSource::OAuth) {
            return Err(AccountError::Invalid);
        }
        if !trimmed_label.is_empty() {
            account.label = Some(trimmed_label.to_string());
        } else if account.label.is_none() {
            account.label = record.email.clone();
        }
        account
    } else {
        let builtin = s
            .provider_store
            .find_by_id(&ProviderId::BuiltIn(kind))
            .ok_or(AccountError::Invalid)?;
        if !builtin.extra_auth_methods.contains(&AuthMethod::OAuth) {
            return Err(AccountError::Invalid);
        }
        let label = if !trimmed_label.is_empty() {
            Some(trimmed_label.to_string())
        } else {
            record.email.clone()
        };
        ProviderAccount {
            id: next_account_slug(s, kind, now_ms),
            provider: kind.id_key().to_string(),
            label,
            source: AuthSource::OAuth,
        }
    };
    Ok(AccountWrite::Save {
        account,
        creating,
        token: None,
        oauth: Some(AccountOAuthPayload::Record(record)),
    })
}

fn prepare(
    s: &AppSession,
    kind: ProviderKind,
    id: Option<&ProviderId>,
    input: AccountSubmission,
    now_ms: i64,
) -> Result<AccountWrite, AccountError> {
    let label = input.label.trim();
    let config = &s.settings.provider;
    let creating = id.is_none();
    let mut account = if let Some(id) = id {
        if label.is_empty() {
            return Err(AccountError::Invalid);
        }
        config
            .account_by_id(id)
            .cloned()
            .ok_or(AccountError::Invalid)?
    } else {
        let builtin = s
            .provider_store
            .find_by_id(&ProviderId::BuiltIn(kind))
            .ok_or(AccountError::Invalid)?;
        if !builtin.extra_auth_methods.contains(&input.source.method()) {
            return Err(AccountError::Invalid);
        }
        // Key 账号要求填写名称；OAuth/CPA 导入允许留空，由导入 JSON 中的 email 自动补全。
        if matches!(input.source, AuthSource::Key) && label.is_empty() {
            return Err(AccountError::Invalid);
        }
        ProviderAccount {
            id: next_account_slug(s, kind, now_ms),
            provider: kind.id_key().to_string(),
            label: None,
            source: input.source,
        }
    };
    if !label.is_empty() {
        account.label = Some(label.to_string());
    }
    let (token, oauth) = match account.source {
        AuthSource::Key => {
            let token = input
                .token
                .map(|token| token.trim().to_owned())
                .filter(|t| !t.is_empty());
            if token.is_none() && s.account_credentials.token_for(&account.id_key()).is_none() {
                return Err(AccountError::Token);
            }
            (token, None)
        }
        AuthSource::OAuth => {
            let import = input
                .oauth_import
                .map(|raw| raw.trim().to_owned())
                .filter(|raw| !raw.is_empty());
            if creating && import.is_none() {
                return Err(AccountError::OAuthImport);
            }
            (None, import.map(AccountOAuthPayload::CpaImport))
        }
    };
    Ok(AccountWrite::Save {
        account,
        creating,
        token,
        oauth,
    })
}

pub(super) fn begin_delete(s: &mut AppSession, id: ProviderId, effects: &mut Vec<AppEffect>) {
    if s.account_write_pending {
        return;
    }
    if s.settings_ui.selected_provider == id && s.settings.provider.account_by_id(&id).is_some() {
        s.settings_ui.close_dropdowns();
        s.settings_ui.token_editing_provider = None;
        s.settings_ui.modal = Modal::ConfirmingDeleteAccount {
            id,
            deleting: false,
            error: None,
        };
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn cancel_delete(s: &mut AppSession, effects: &mut Vec<AppEffect>) {
    if matches!(
        s.settings_ui.modal,
        Modal::ConfirmingDeleteAccount {
            deleting: false,
            ..
        }
    ) {
        s.settings_ui.modal = Modal::Idle;
        effects.push(ContextEffect::Render.into());
    }
}

pub(super) fn delete(s: &mut AppSession, id: ProviderId, effects: &mut Vec<AppEffect>) {
    if s.account_write_pending {
        return;
    }
    if !matches!(
        &s.settings_ui.modal,
        Modal::ConfirmingDeleteAccount {
            id: target,
            deleting: false,
            ..
        } if target == &id
    ) || s.settings.provider.account_by_id(&id).is_none()
    {
        return;
    }
    if let Modal::ConfirmingDeleteAccount {
        deleting, error, ..
    } = &mut s.settings_ui.modal
    {
        *deleting = true;
        *error = None;
    }
    s.account_write_pending = true;
    effects.push(SettingsEffect::WriteAccount(Box::new(AccountWrite::Delete(id))).into());
    effects.push(ContextEffect::Render.into());
}

pub(super) fn finish(
    s: &mut AppSession,
    write: AccountWrite,
    result: Result<(), AccountError>,
    now_ms: i64,
    effects: &mut Vec<AppEffect>,
) {
    if !std::mem::take(&mut s.account_write_pending) {
        return;
    }
    let show_result = match &write {
        AccountWrite::Save { .. } => {
            matches!(s.settings_ui.modal, Modal::AccountForm { saving: true, .. })
        }
        AccountWrite::Delete(id) => matches!(
            &s.settings_ui.modal,
            Modal::ConfirmingDeleteAccount {
                id: target,
                deleting: true,
                ..
            } if target == id
        ),
    };
    if let Err(error) = result {
        if !show_result {
            // 表单或删除确认已被切走/关闭时无从展示错误，改发系统通知。
            super::shared::notify_plain_i18n(
                effects,
                "provider.accounts.change_failed_title",
                error.message_key(),
            );
            return;
        }
        match write {
            AccountWrite::Delete(_) => {
                if let Modal::ConfirmingDeleteAccount {
                    deleting,
                    error: delete_error,
                    ..
                } = &mut s.settings_ui.modal
                {
                    *deleting = false;
                    *delete_error = Some(error);
                }
            }
            AccountWrite::Save { .. } => {
                if let Modal::AccountForm {
                    saving,
                    error: form_error,
                    ..
                } = &mut s.settings_ui.modal
                {
                    *saving = false;
                    *form_error = Some(error);
                }
            }
        }
        effects.push(ContextEffect::Render.into());
        return;
    }
    let previous_status = s.worst_enabled_provider_status();
    let credentials_changed = match &write {
        AccountWrite::Save {
            account,
            creating: false,
            token: Some(next),
            ..
        } => s.account_credentials.token_for(&account.id_key()) != Some(next.as_str()),
        AccountWrite::Save {
            creating: false,
            oauth: Some(_),
            ..
        } => true,
        _ => false,
    };
    write.apply_settings(&mut s.settings);
    write.apply_credentials(&mut s.account_credentials);
    effects.push(SettingsEffect::AccountSettingsApplied.into());
    if show_result {
        s.settings_ui.modal = Modal::Idle;
    }
    match write {
        AccountWrite::Save {
            account,
            creating,
            token,
            oauth,
        } => {
            if let Some(id) = account.provider_id() {
                let label = Some(account.display_label());
                if let Some(status) = s.provider_store.find_by_id_mut(&id) {
                    status.account_label = label;
                } else if let Some(builtin) =
                    s.provider_store.find_by_id(&ProviderId::BuiltIn(id.kind()))
                {
                    let mut status = ProviderStatus::new(id.clone(), builtin.metadata.clone());
                    status.provider_capability = builtin.provider_capability;
                    status.account_label = label;
                    s.provider_store.providers.push(status);
                }
                if credentials_changed {
                    // 凭证已替换：清掉旧基线，避免新凭证首次刷新相对旧快照误报告警。
                    s.alert_engine.remove(&id);
                }
                if show_result {
                    s.settings_ui.selected_provider = id.clone();
                    s.settings_ui.provider_detail_tab = ProviderDetailTab::Settings;
                }
                if creating || token.is_some() || oauth.is_some() {
                    effects.push(
                        RefreshEffect::SendRequest(super::shared::build_config_sync_request(s))
                            .into(),
                    );
                    if s.settings.provider.is_enabled(&id) {
                        super::refresh::request_provider_refresh(
                            s,
                            id,
                            RefreshReason::Manual,
                            effects,
                        );
                    }
                }
                if show_result {
                    super::history::begin_history_load(s, now_ms, effects);
                }
            }
        }
        AccountWrite::Delete(id) => {
            let popup_on_deleted = s.nav.active_tab == crate::models::NavTab::Provider(id.clone());
            s.provider_store
                .providers
                .retain(|status| status.provider_id != id);
            s.alert_engine.remove(&id);
            super::refresh::cleanup_dangling_refs(s);
            let custom_ids = s.provider_store.custom_provider_ids();
            if s.settings
                .provider
                .sidebar_provider_ids(&custom_ids)
                .is_empty()
                && matches!(s.settings_ui.modal, Modal::Idle)
            {
                s.settings_ui.modal = Modal::AddingProvider;
            }
            if popup_on_deleted {
                super::history::begin_popup_history_load(s, now_ms, effects);
            }
            super::history::note_deleted_provider(s, &id, now_ms, effects);
            effects.push(
                RefreshEffect::SendRequest(super::shared::build_config_sync_request(s)).into(),
            );
        }
    }
    super::shared::sync_dynamic_icon_if_needed(s, previous_status, effects);
    effects.push(ContextEffect::PublishQuotaSnapshot.into());
    effects.push(ContextEffect::Render.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::{reduce, AppAction, CommonEffect};
    use crate::history::HistoryJob;
    use crate::models::{
        test_helpers::make_test_provider, AppSettings, AuthMethod, ConnectionStatus,
    };
    use crate::refresh::{RefreshEvent, RefreshRequest};

    fn session() -> AppSession {
        let mut codex = make_test_provider(ProviderKind::Codex, ConnectionStatus::Disconnected);
        codex.extra_auth_methods = vec![AuthMethod::OAuth];
        let mut kimi = make_test_provider(ProviderKind::Kimi, ConnectionStatus::Disconnected);
        kimi.extra_auth_methods = vec![AuthMethod::Key];
        AppSession::new(AppSettings::default(), vec![codex, kimi])
    }

    fn pending(effects: Vec<AppEffect>) -> Box<AccountWrite> {
        effects
            .into_iter()
            .find_map(|effect| match effect {
                AppEffect::Common(CommonEffect::Settings(SettingsEffect::WriteAccount(write))) => {
                    Some(write)
                }
                _ => None,
            })
            .expect("account write")
    }

    #[test]
    fn new_key_account_is_published_only_after_success_and_syncs_before_refresh() {
        let mut s = session();
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Kimi));
        let write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "工作".into(),
                source: AuthSource::Key,
                token: Some("test-account-key".into()),
                oauth_import: None,
            }),
        ));
        assert!(s.settings.provider.accounts.is_empty());
        let effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Ok(()),
            },
        );
        let id = s.settings_ui.selected_provider.clone();
        assert!(id.is_account());
        assert!(s.settings.provider.is_enabled(&id));
        assert_eq!(
            s.account_credentials.token_for(&id.id_key()),
            Some("test-account-key")
        );
        assert!(s
            .settings
            .provider
            .credentials
            .get_credential(&id.credential_key())
            .is_none());
        let mut refreshes = effects.iter().filter_map(|effect| match effect {
            AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(request))) => {
                Some(request)
            }
            _ => None,
        });
        assert!(
            matches!(refreshes.next(), Some(RefreshRequest::UpdateConfig { enabled, provider_credentials, .. })
            if enabled.contains(&id) && provider_credentials.get_credential(&id.credential_key()) == Some("test-account-key"))
        );
        assert!(
            matches!(refreshes.next(), Some(RefreshRequest::RefreshOne { id: target, .. }) if target == &id)
        );
        assert!(!format!("{effects:?}").contains("test-account-key"));
    }

    #[test]
    fn failed_write_preserves_form_and_cancel_returns_to_picker() {
        let mut s = session();
        reduce(&mut s, AppAction::EnterAddProvider);
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Codex));
        let write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "工作".into(),
                source: AuthSource::OAuth,
                token: None,
                oauth_import: Some(r#"{"type":"codex","access_token":"at"}"#.into()),
            }),
        ));
        reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Err(AccountError::OAuthImport),
            },
        );
        assert!(s.settings.provider.accounts.is_empty());
        assert!(matches!(
            s.settings_ui.modal,
            Modal::AccountForm {
                error: Some(AccountError::OAuthImport),
                saving: false,
                ..
            }
        ));
        reduce(&mut s, AppAction::CancelAccountForm);
        assert!(matches!(s.settings_ui.modal, Modal::AddingProvider));
    }

    #[test]
    fn oauth_browser_login_starts_saves_with_email_fallback_and_cancels_when_leaving_form() {
        let mut s = session();
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Codex));
        let effects = reduce(
            &mut s,
            AppAction::StartOAuthLogin {
                label: String::new(),
            },
        );
        let request_id = effects
            .iter()
            .find_map(|effect| match effect {
                AppEffect::Common(CommonEffect::Settings(SettingsEffect::StartOAuthLogin {
                    request_id,
                    kind: ProviderKind::Codex,
                })) => Some(*request_id),
                _ => None,
            })
            .expect("start oauth effect");

        // 离开标签页必须立即发出 CancelOAuthLogin 释放固定端口。
        let leave_effects = reduce(
            &mut s,
            AppAction::SetSettingsTab(crate::application::SettingsTab::Display),
        );
        assert!(leave_effects.iter().any(|effect| matches!(
            effect,
            AppEffect::Common(CommonEffect::Settings(SettingsEffect::CancelOAuthLogin))
        )));

        // 旧请求迟到结果必须被丢弃。
        let stale_record = CpaOAuthRecord {
            provider_type: "codex".into(),
            email: Some("stale@example.com".into()),
            access_token: "stale-token".into(),
            refresh_token: Some("stale-rt".into()),
            id_token: None,
            account_id: None,
            plan_type: None,
            project_id: None,
            token_type: None,
            expired: None,
            expiry: None,
            last_refresh: None,
            client_id: None,
            client_secret: None,
            oidc_issuer: None,
            oidc_client_id: None,
            extra: Default::default(),
        };
        assert!(reduce(
            &mut s,
            AppAction::OAuthLoginFinished {
                request_id,
                result: Ok(Box::new(stale_record.clone())),
            },
        )
        .is_empty());

        // 重新发起并正常完成：名称留空时自动回填 record.email。
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Codex));
        let start_effects = reduce(
            &mut s,
            AppAction::StartOAuthLogin {
                label: String::new(),
            },
        );
        let req2 = start_effects
            .iter()
            .find_map(|effect| match effect {
                AppEffect::Common(CommonEffect::Settings(SettingsEffect::StartOAuthLogin {
                    request_id,
                    ..
                })) => Some(*request_id),
                _ => None,
            })
            .expect("second oauth start");
        let mut record = stale_record;
        record.email = Some("alice@example.com".into());
        let write = pending(reduce(
            &mut s,
            AppAction::OAuthLoginFinished {
                request_id: req2,
                result: Ok(Box::new(record)),
            },
        ));
        let effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Ok(()),
            },
        );
        assert_eq!(s.settings.provider.accounts.len(), 1);
        assert_eq!(
            s.settings.provider.accounts[0].label.as_deref(),
            Some("alice@example.com")
        );
        assert!(effects.iter().any(|effect| matches!(
            effect,
            AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(
                RefreshRequest::RefreshOne { .. }
            )))
        )));
    }

    #[test]
    fn failed_write_after_leaving_form_notifies_instead_of_form_error() {
        use crate::application::NotificationEffect;
        let mut s = session();
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Kimi));
        let write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "工作".into(),
                source: AuthSource::Key,
                token: Some("test-token".into()),
                oauth_import: None,
            }),
        ));
        reduce(
            &mut s,
            AppAction::SetSettingsTab(crate::application::SettingsTab::Display),
        );
        let effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Err(AccountError::Save),
            },
        );
        assert!(!s.account_write_pending);
        assert!(s.settings.provider.accounts.is_empty());
        assert!(matches!(s.settings_ui.modal, Modal::Idle));
        assert!(effects.iter().any(|effect| matches!(
            effect,
            AppEffect::Common(CommonEffect::Notification(NotificationEffect::PlainI18n {
                title_key: "provider.accounts.change_failed_title",
                body_key: "provider.accounts.error_save",
            }))
        )));
    }

    #[test]
    fn deleting_account_is_scoped_and_old_reload_cannot_restore_it() {
        let mut s = session();
        for label in ["工作", "个人"] {
            reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Kimi));
            let write = pending(reduce(
                &mut s,
                AppAction::SubmitAccount(AccountSubmission {
                    label: label.into(),
                    source: AuthSource::Key,
                    token: Some(format!("test-{label}")),
                    oauth_import: None,
                }),
            ));
            reduce(
                &mut s,
                AppAction::AccountWriteFinished {
                    write,
                    result: Ok(()),
                },
            );
        }
        let stale_statuses = s.provider_store.providers.clone();
        let id = s.settings_ui.selected_provider.clone();
        reduce(&mut s, AppAction::BeginDeleteAccount(id.clone()));
        let write = pending(reduce(&mut s, AppAction::ConfirmDeleteAccount(id.clone())));
        let effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Ok(()),
            },
        );
        assert_eq!(s.settings.provider.accounts.len(), 1);
        assert_eq!(
            s.account_credentials
                .token_for(&s.settings.provider.accounts[0].id_key()),
            Some("test-工作")
        );
        assert!(s.account_credentials.token_for(&id.id_key()).is_none());
        assert!(effects.iter().any(|effect| matches!(effect, AppEffect::Common(CommonEffect::History(HistoryJob::PurgeProvider { provider_id })) if provider_id == &id.id_key())));
        // 删除账号必须同步协调器的 accounts 快照，否则继续调度已删实例。
        assert!(effects.iter().any(|effect| matches!(
            effect,
            AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(
                RefreshRequest::UpdateConfig { accounts, .. }
            ))) if accounts.len() == 1 && accounts.iter().all(|a| a.id_key() != id.id_key())
        )));
        reduce(
            &mut s,
            AppAction::RefreshEventReceived(RefreshEvent::ProvidersReloaded {
                statuses: stale_statuses,
            }),
        );
        assert!(s.provider_store.find_by_id(&id).is_none());
    }

    fn add_kimi_account(s: &mut AppSession, label: &str, token: &str) -> ProviderId {
        reduce(s, AppAction::BeginAddAccount(ProviderKind::Kimi));
        let write = pending(reduce(
            s,
            AppAction::SubmitAccount(AccountSubmission {
                label: label.into(),
                source: AuthSource::Key,
                token: Some(token.into()),
                oauth_import: None,
            }),
        ));
        reduce(
            s,
            AppAction::AccountWriteFinished {
                write,
                result: Ok(()),
            },
        );
        s.settings_ui.selected_provider.clone()
    }

    #[test]
    fn switching_detail_tab_clears_delete_confirmation_so_clear_history_works() {
        let mut s = session();
        let id = add_kimi_account(&mut s, "工作", "test-key");
        reduce(&mut s, AppAction::BeginDeleteAccount(id.clone()));
        assert!(matches!(
            s.settings_ui.modal,
            Modal::ConfirmingDeleteAccount {
                deleting: false,
                error: None,
                ..
            }
        ));
        reduce(
            &mut s,
            AppAction::SetProviderDetailTab(ProviderDetailTab::UsageHistory),
        );
        assert_eq!(s.settings_ui.modal, Modal::Idle);
        reduce(&mut s, AppAction::BeginClearProviderHistory);
        assert_eq!(s.settings_ui.modal, Modal::ConfirmingClearProviderHistory);
    }

    #[test]
    fn in_flight_delete_blocks_cancel_and_surfaces_retryable_error() {
        let mut s = session();
        let id = add_kimi_account(&mut s, "工作", "test-key");
        reduce(&mut s, AppAction::BeginDeleteAccount(id.clone()));
        let effects = reduce(&mut s, AppAction::ConfirmDeleteAccount(id.clone()));
        assert!(effects
            .iter()
            .any(|e| matches!(e, AppEffect::Context(ContextEffect::Render))));
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::ConfirmingDeleteAccount {
                id: target,
                deleting: true,
                error: None,
            } if target == &id
        ));
        let write = pending(effects);
        // 删除进行中点取消不得收起确认态。
        reduce(&mut s, AppAction::CancelDeleteAccount);
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::ConfirmingDeleteAccount { deleting: true, .. }
        ));
        reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Err(AccountError::Save),
            },
        );
        assert!(!s.account_write_pending);
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::ConfirmingDeleteAccount {
                id: target,
                deleting: false,
                error: Some(AccountError::Save),
            } if target == &id
        ));
        reduce(&mut s, AppAction::CancelDeleteAccount);
        assert_eq!(s.settings_ui.modal, Modal::Idle);
    }

    #[test]
    fn deleting_last_sidebar_provider_opens_provider_picker() {
        let mut s = session();
        s.settings.provider.provider_layout.clear();
        let id = add_kimi_account(&mut s, "唯一", "test-key");
        assert_eq!(s.settings.provider.provider_layout.len(), 1);
        reduce(&mut s, AppAction::BeginDeleteAccount(id.clone()));
        let write = pending(reduce(&mut s, AppAction::ConfirmDeleteAccount(id)));
        reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write,
                result: Ok(()),
            },
        );
        assert_eq!(s.settings_ui.modal, Modal::AddingProvider);
    }

    #[test]
    fn replacing_key_resets_alert_baseline_while_renaming_preserves_it() {
        use crate::application::QuotaObservation;
        use crate::models::{QuotaInfo, QuotaRules};

        let mut s = session();
        let id = add_kimi_account(&mut s, "工作", "old-key");
        let rules = QuotaRules::default();
        let exhausted = vec![QuotaInfo::new("Session", 100.0, 100.0)];
        // 首次观测建立基线（Exhausted）。
        assert!(s
            .alert_engine
            .evaluate(QuotaObservation {
                provider_id: &id,
                provider_name: "Kimi · 工作",
                quotas: &exhausted,
                rules: &rules,
                usage_step_pct: 20,
            })
            .is_empty());

        // 仅改名（不改密钥）：保留告警基线，不触发 UpdateConfig。
        reduce(&mut s, AppAction::BeginEditAccount(id.clone()));
        let rename_write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "团队".into(),
                source: AuthSource::Key,
                token: None,
                oauth_import: None,
            }),
        ));
        let rename_effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write: rename_write,
                result: Ok(()),
            },
        );
        assert!(!rename_effects.iter().any(|e| matches!(
            e,
            AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(
                RefreshRequest::UpdateConfig { .. }
            )))
        )));

        // 替换密钥：清除旧告警基线，下一次以正常额度刷新时不会相对旧密钥误报 Recovered。
        reduce(&mut s, AppAction::BeginEditAccount(id.clone()));
        let rekey_write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "团队".into(),
                source: AuthSource::Key,
                token: Some("new-key".into()),
                oauth_import: None,
            }),
        ));
        reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write: rekey_write,
                result: Ok(()),
            },
        );
        let healthy = vec![QuotaInfo::new("Session", 5.0, 100.0)];
        assert!(s
            .alert_engine
            .evaluate(QuotaObservation {
                provider_id: &id,
                provider_name: "Kimi · 团队",
                quotas: &healthy,
                rules: &rules,
                usage_step_pct: 20,
            })
            .is_empty());
    }

    #[test]
    fn entering_account_modals_closes_dropdowns_and_clears_token_editing() {
        let mut s = session();
        let id = add_kimi_account(&mut s, "工作", "test-key");
        s.settings_ui.provider_quota_card_style_dropdown_open = true;
        s.settings_ui.token_editing_provider = Some(ProviderId::BuiltIn(ProviderKind::Kimi));

        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Kimi));
        assert!(!s.settings_ui.provider_quota_card_style_dropdown_open);
        assert!(s.settings_ui.token_editing_provider.is_none());
        reduce(&mut s, AppAction::CancelAccountForm);

        s.settings_ui.provider_quota_card_style_dropdown_open = true;
        s.settings_ui.token_editing_provider = Some(ProviderId::BuiltIn(ProviderKind::Kimi));
        reduce(&mut s, AppAction::BeginEditAccount(id.clone()));
        assert!(!s.settings_ui.provider_quota_card_style_dropdown_open);
        assert!(s.settings_ui.token_editing_provider.is_none());
        reduce(&mut s, AppAction::CancelAccountForm);

        s.settings_ui.provider_quota_card_style_dropdown_open = true;
        s.settings_ui.token_editing_provider = Some(ProviderId::BuiltIn(ProviderKind::Kimi));
        reduce(&mut s, AppAction::BeginDeleteAccount(id));
        assert!(!s.settings_ui.provider_quota_card_style_dropdown_open);
        assert!(s.settings_ui.token_editing_provider.is_none());
    }

    #[test]
    fn gemini_client_config_error_clears_oauth_waiting_state_and_url() {
        let mut gemini = make_test_provider(ProviderKind::Gemini, ConnectionStatus::Disconnected);
        gemini.extra_auth_methods = vec![AuthMethod::OAuth];
        let mut s = AppSession::new(AppSettings::default(), vec![gemini]);
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Gemini));
        reduce(
            &mut s,
            AppAction::StartOAuthLogin {
                label: "工作".into(),
            },
        );
        let request_id = s.settings_ui.oauth_login_request_id;
        reduce(
            &mut s,
            AppAction::OAuthLoginUrlReady {
                request_id,
                auth_url: "https://example.test/authorize".into(),
            },
        );
        reduce(
            &mut s,
            AppAction::OAuthLoginFinished {
                request_id,
                result: Err(OAuthFlowError::GeminiClientConfig),
            },
        );
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::AccountForm {
                oauth_login_request_id: None,
                oauth_login_url: None,
                saving: false,
                error: Some(AccountError::GeminiClientConfig),
                ..
            }
        ));
    }

    #[test]
    fn oauth_url_ready_matches_active_request_and_maps_port_busy_and_timeout_errors() {
        let mut s = session();
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Codex));
        let start_effects = reduce(
            &mut s,
            AppAction::StartOAuthLogin {
                label: "主号".into(),
            },
        );
        let req_id = start_effects
            .iter()
            .find_map(|effect| match effect {
                AppEffect::Common(CommonEffect::Settings(SettingsEffect::StartOAuthLogin {
                    request_id,
                    ..
                })) => Some(*request_id),
                _ => None,
            })
            .expect("request id");

        // 不匹配的请求号不能写入 URL。
        assert!(reduce(
            &mut s,
            AppAction::OAuthLoginUrlReady {
                request_id: req_id + 99,
                auth_url: "https://stale.example".into(),
            },
        )
        .is_empty());
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::AccountForm {
                oauth_login_url: None,
                ..
            }
        ));

        // 匹配的请求号回填授权链接，且不触发 CancelOAuthLogin。
        let url_effects = reduce(
            &mut s,
            AppAction::OAuthLoginUrlReady {
                request_id: req_id,
                auth_url: "https://auth.openai.com/oauth/authorize?state=abc".into(),
            },
        );
        assert!(!url_effects.iter().any(|e| matches!(
            e,
            AppEffect::Common(CommonEffect::Settings(SettingsEffect::CancelOAuthLogin))
        )));
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::AccountForm {
                oauth_login_url: Some(url),
                ..
            } if url == "https://auth.openai.com/oauth/authorize?state=abc"
        ));

        // 端口被占映射到 OAuthPortBusy 并清理等待态与 URL。
        reduce(
            &mut s,
            AppAction::OAuthLoginFinished {
                request_id: req_id,
                result: Err(OAuthFlowError::PortBusy),
            },
        );
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::AccountForm {
                oauth_login_request_id: None,
                oauth_login_url: None,
                error: Some(AccountError::OAuthPortBusy),
                ..
            }
        ));

        // 超时映射到 OAuthFailed。
        let req2 = reduce(
            &mut s,
            AppAction::StartOAuthLogin {
                label: "主号".into(),
            },
        )
        .iter()
        .find_map(|e| match e {
            AppEffect::Common(CommonEffect::Settings(SettingsEffect::StartOAuthLogin {
                request_id,
                ..
            })) => Some(*request_id),
            _ => None,
        })
        .unwrap();
        reduce(
            &mut s,
            AppAction::OAuthLoginFinished {
                request_id: req2,
                result: Err(OAuthFlowError::TimedOut),
            },
        );
        assert!(matches!(
            &s.settings_ui.modal,
            Modal::AccountForm {
                oauth_login_request_id: None,
                error: Some(AccountError::OAuthFailed),
                ..
            }
        ));
    }

    #[test]
    fn editing_oauth_account_rename_preserves_alerts_while_reimport_resets_and_refreshes() {
        use crate::application::QuotaObservation;
        use crate::models::{QuotaInfo, QuotaRules};

        let mut s = session();
        reduce(&mut s, AppAction::BeginAddAccount(ProviderKind::Codex));
        let create_write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "工作".into(),
                source: AuthSource::OAuth,
                token: None,
                oauth_import: Some(r#"{"type":"codex","access_token":"at-1"}"#.into()),
            }),
        ));
        reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write: create_write,
                result: Ok(()),
            },
        );
        let id = s.settings_ui.selected_provider.clone();

        let rules = QuotaRules::default();
        let exhausted = vec![QuotaInfo::new("Session", 100.0, 100.0)];
        assert!(s
            .alert_engine
            .evaluate(QuotaObservation {
                provider_id: &id,
                provider_name: "Codex · 工作",
                quotas: &exhausted,
                rules: &rules,
                usage_step_pct: 20,
            })
            .is_empty());

        // 仅改名（oauth_import = None）：不触发 UpdateConfig / RefreshOne，保留基线。
        reduce(&mut s, AppAction::BeginEditAccount(id.clone()));
        let rename_write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "团队".into(),
                source: AuthSource::OAuth,
                token: None,
                oauth_import: None,
            }),
        ));
        let rename_effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write: rename_write,
                result: Ok(()),
            },
        );
        assert!(!rename_effects.iter().any(|e| matches!(
            e,
            AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(_)))
        )));

        // 替换 CPA JSON：清除旧基线并同步刷新。
        reduce(&mut s, AppAction::BeginEditAccount(id.clone()));
        let reimport_write = pending(reduce(
            &mut s,
            AppAction::SubmitAccount(AccountSubmission {
                label: "团队".into(),
                source: AuthSource::OAuth,
                token: None,
                oauth_import: Some(r#"{"type":"codex","access_token":"at-2"}"#.into()),
            }),
        ));
        let reimport_effects = reduce(
            &mut s,
            AppAction::AccountWriteFinished {
                write: reimport_write,
                result: Ok(()),
            },
        );
        assert!(reimport_effects.iter().any(|e| matches!(
            e,
            AppEffect::Common(CommonEffect::Refresh(RefreshEffect::SendRequest(
                RefreshRequest::RefreshOne { id: target, .. }
            ))) if target == &id
        )));
        let healthy = vec![QuotaInfo::new("Session", 5.0, 100.0)];
        assert!(s
            .alert_engine
            .evaluate(QuotaObservation {
                provider_id: &id,
                provider_name: "Codex · 团队",
                quotas: &healthy,
                rules: &rules,
                usage_step_pct: 20,
            })
            .is_empty());
    }
}
