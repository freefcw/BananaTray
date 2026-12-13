use log::{debug, info};

use crate::application::{
    AppEffect, ContextEffect, DebugEffect, NotificationEffect, QuotaObservation, RefreshEffect,
    SettingsEffect,
};
use crate::models::{NavTab, ProviderId};
use crate::refresh::{RefreshEvent, RefreshReason, RefreshRequest, RefreshResult};

use super::super::state::AppSession;
use super::shared::{
    build_config_sync_request, provider_supports_refresh, sync_dynamic_icon_if_needed,
};

pub(super) fn refresh_all_providers(session: &mut AppSession, effects: &mut Vec<AppEffect>) {
    let enabled_ids = session
        .provider_store
        .refreshable_provider_ids(&session.settings);

    if enabled_ids.is_empty() {
        return;
    }

    for id in &enabled_ids {
        session.provider_store.mark_refreshing_by_id(id);
    }

    effects.push(
        RefreshEffect::SendRequest(RefreshRequest::RefreshAll {
            ids: enabled_ids,
            reason: RefreshReason::Manual,
        })
        .into(),
    );
    effects.push(ContextEffect::Render.into());
}

pub(super) fn request_provider_refresh(
    session: &mut AppSession,
    id: ProviderId,
    reason: RefreshReason,
    effects: &mut Vec<AppEffect>,
) {
    if !session.settings.provider.is_enabled(&id) {
        debug!(
            target: "refresh",
            "ignoring refresh request for disabled provider {}",
            id
        );
        return;
    }

    if !provider_supports_refresh(session, &id) {
        debug!(
            target: "refresh",
            "ignoring refresh request for non-monitorable provider {}",
            id
        );
        return;
    }

    session.provider_store.mark_refreshing_by_id(&id);
    effects.push(RefreshEffect::SendRequest(RefreshRequest::RefreshOne { id, reason }).into());
    effects.push(ContextEffect::Render.into());
}

fn process_refresh_outcome(
    session: &mut AppSession,
    outcome_id: &ProviderId,
    reason: Option<RefreshReason>,
    result: RefreshResult,
    time: super::ReductionTime,
    effects: &mut Vec<AppEffect>,
) {
    if session.provider_store.find_by_id(outcome_id).is_none() {
        return;
    }
    if !session.settings.provider.is_enabled(outcome_id) {
        // 用户禁用后到达的旧结果不再更新 quota、错误或通知，也不写入历史。
        if let Some(provider) = session.provider_store.find_by_id_mut(outcome_id) {
            if provider.mark_skipped() {
                effects.push(ContextEffect::Render.into());
            }
        }
        return;
    }

    // 身份守卫：观测身份与绑定基线不一致的样本属于另一个账号，
    // 不进历史、不触发配额告警——否则两条账号的数据会写进同一条折线。
    let identity_switched = match &result {
        RefreshResult::Success { data } => session
            .provider_store
            .find_by_id(outcome_id)
            .is_some_and(|provider| provider.identity_would_switch(data)),
        _ => false,
    };

    if !identity_switched {
        super::history::record_adopted_refresh(
            session,
            outcome_id,
            reason,
            &result,
            time.wall_ms,
            effects,
        );
    }

    match result {
        RefreshResult::Success { data } => {
            let provider_name = session
                .provider_store
                .find_by_id(outcome_id)
                .map(|provider| provider.display_label().to_string())
                .unwrap_or_else(|| format!("{}", outcome_id));
            if identity_switched {
                // 扣留：卡片照常更新，样本不进历史/告警；首次切换通知一次。
                let already_flagged = session
                    .provider_store
                    .find_by_id(outcome_id)
                    .is_some_and(|provider| provider.identity_switched);
                if let Some(provider) = session.provider_store.find_by_id_mut(outcome_id) {
                    provider.mark_refresh_succeeded(data, time.monotonic);
                }
                if !already_flagged {
                    log::warn!(
                        target: "providers",
                        "identity switched on {}: new samples withheld from history and alerts",
                        outcome_id
                    );
                    effects.push(NotificationEffect::IdentitySwitched { provider_name }.into());
                }
                effects.push(ContextEffect::Render.into());
                return;
            }
            let usage_step_pct = if session.settings.notification.session_quota_notifications {
                session.settings.provider.effective_quota_usage_step(
                    outcome_id,
                    session.settings.notification.quota_usage_step_pct,
                )
            } else {
                0
            };
            if session
                .settings
                .provider
                .reveal_positive_extra_usage(outcome_id, &data.quotas)
            {
                effects.push(SettingsEffect::PersistSettings.into());
            }
            // 用户隐藏的配额不参与告警。
            let visible_quotas: Vec<_> = session
                .settings
                .provider
                .visible_quotas(outcome_id, &data.quotas)
                .into_iter()
                .cloned()
                .collect();
            let quota_rules = session.settings.effective_quota_rules(outcome_id);
            let events = session.alert_engine.evaluate(QuotaObservation {
                provider_id: outcome_id,
                provider_name: &provider_name,
                quotas: &visible_quotas,
                rules: &quota_rules,
                usage_step_pct,
            });
            if session.settings.notification.session_quota_notifications {
                for event in events {
                    effects.push(
                        NotificationEffect::Quota {
                            event,
                            with_sound: session.settings.notification.notification_sound,
                        }
                        .into(),
                    );
                }
            }
            if let Some(provider) = session.provider_store.find_by_id_mut(outcome_id) {
                provider.mark_refresh_succeeded(data, time.monotonic);
                effects.push(ContextEffect::Render.into());
            }
        }
        RefreshResult::Unavailable { failure } => {
            debug!(
                target: "providers",
                "provider {} unavailable: {:?}",
                outcome_id,
                failure
            );
            if let Some(provider) = session.provider_store.find_by_id_mut(outcome_id) {
                provider.mark_unavailable(failure);
                effects.push(ContextEffect::Render.into());
            }
        }
        RefreshResult::Failed {
            failure,
            error_kind,
        } => {
            if let Some(provider) = session.provider_store.find_by_id_mut(outcome_id) {
                provider.mark_refresh_failed(failure, error_kind);
                effects.push(ContextEffect::Render.into());
            }
        }
        RefreshResult::SkippedCooldown
        | RefreshResult::SkippedInFlight
        | RefreshResult::SkippedDisabled
        | RefreshResult::SkippedStale => {
            // coordinator 判定跳过（未实际刷新）：若前台乐观标记了 Refreshing，
            // 由 ProviderStatus::mark_skipped 收敛回可展示状态，避免 UI 永久卡住。
            if let Some(provider) = session.provider_store.find_by_id_mut(outcome_id) {
                if provider.mark_skipped() {
                    effects.push(ContextEffect::Render.into());
                }
            }
        }
    }
}

pub(super) fn apply_refresh_event(
    session: &mut AppSession,
    event: RefreshEvent,
    time: super::ReductionTime,
    effects: &mut Vec<AppEffect>,
) {
    match event {
        RefreshEvent::Started { id } => {
            if session.settings.provider.is_enabled(&id) {
                session.provider_store.mark_refreshing_by_id(&id);
                effects.push(ContextEffect::Render.into());
            }
        }
        RefreshEvent::Finished(outcome) => {
            let is_debug_target = session.debug_ui.refresh_active
                && session.debug_ui.active_refresh_provider.as_ref() == Some(&outcome.id);

            // 快照刷新前的综合状态等级，用于判断刷新后是否需要更新图标
            let prev_status = session.worst_enabled_provider_status();
            let outcome_id = outcome.id.clone();

            process_refresh_outcome(
                session,
                &outcome_id,
                outcome.reason,
                outcome.result,
                time,
                effects,
            );

            // 动态图标：任一已启用 Provider 的综合状态变化都会反映到图标
            sync_dynamic_icon_if_needed(session, prev_status, effects);

            if is_debug_target {
                session.debug_ui.refresh_active = false;
                session.debug_ui.active_refresh_provider = None;
                if let Some(prev_level) = session.debug_ui.prev_log_level.take() {
                    effects.push(DebugEffect::RestoreLogLevel(prev_level).into());
                }
                effects.push(ContextEffect::Render.into());
            }
        }
        RefreshEvent::ProvidersReloaded { statuses } => {
            info!(target: "providers", "providers reloaded: {} statuses", statuses.len());

            let known_before: Vec<ProviderId> = session
                .provider_store
                .providers
                .iter()
                .map(|p| p.provider_id.clone())
                .collect();
            // YAML 回包可能携带旧账号快照；账号由设置写入回执管理。
            let mut statuses = statuses;
            statuses.retain(|status| !status.provider_id.is_account());
            statuses.extend(
                session
                    .provider_store
                    .providers
                    .iter()
                    .filter(|status| status.provider_id.is_account())
                    .cloned(),
            );
            let mut affected = session.provider_store.sync_dynamic_providers(&statuses);
            for id in std::mem::take(&mut session.refresh_after_reload) {
                if session.provider_store.find_by_id(&id).is_none() {
                    continue;
                }
                // 凭证或脚本换了，可能已是另一个账号：旧的用量基线和告警状态都不再适用。
                session.alert_engine.remove(&id);
                if !affected.contains(&id) {
                    affected.push(id);
                }
            }

            for id in known_before
                .into_iter()
                .filter(|id| session.provider_store.find_by_id(id).is_none())
            {
                session.alert_engine.remove(&id);
            }

            // 这里不按本次加载结果 prune settings：YAML 暂时解析失败也会从 statuses 里消失，
            // 按它清理会永久丢掉排序、开关和阈值。应用内删除已由 commit_deleted_provider 清理。

            // 自动启用首次出现的自定义 Provider（热重载发现的新 YAML 文件）
            let auto_registered = session
                .settings
                .provider
                .register_discovered_custom_providers(&affected);
            for id in &auto_registered {
                info!(
                    target: "providers",
                    "auto-enabled new custom provider: {}",
                    id
                );
            }
            if !auto_registered.is_empty() {
                effects.push(SettingsEffect::PersistSettings.into());
            }

            // 清理可能指向已删除 provider 的导航/设置引用
            cleanup_dangling_refs(session);

            // 同步 coordinator 的 enabled 列表
            effects.push(RefreshEffect::SendRequest(build_config_sync_request(session)).into());

            // 对新增/更新的自定义 Provider 立即触发刷新
            for id in &affected {
                if session.settings.provider.is_enabled(id)
                    && session
                        .provider_store
                        .find_by_id(id)
                        .is_some_and(|provider| provider.supports_refresh())
                {
                    session.provider_store.mark_refreshing_by_id(id);
                    effects.push(
                        RefreshEffect::SendRequest(RefreshRequest::RefreshOne {
                            id: id.clone(),
                            reason: RefreshReason::ProviderToggled,
                        })
                        .into(),
                    );
                }
            }

            effects.push(ContextEffect::Render.into());
        }
    }
}

/// 热重载后清理指向已删除 Provider 的引用
pub(super) fn cleanup_dangling_refs(session: &mut AppSession) {
    // 导航：如果当前 active_tab 指向的 provider 已不存在，回退
    if let NavTab::Provider(ref id) = session.nav.active_tab {
        if !provider_exists(session, id) {
            let next_tab = session.default_provider_tab().unwrap_or(NavTab::Overview);
            session.nav.switch_to(next_tab);
        }
    }
    // last_provider_id
    if !provider_exists(session, &session.nav.last_provider_id) {
        if let Some(first) = session
            .provider_store
            .providers
            .iter()
            .find(|p| session.settings.provider.is_enabled(&p.provider_id))
            .map(|p| p.provider_id.clone())
        {
            session.nav.last_provider_id = first;
        }
    }
    // 设置面板选中的 provider：回退到 sidebar 列表第一个
    if !provider_exists(session, &session.settings_ui.selected_provider) {
        session.settings_ui.selected_provider = session.first_sidebar_provider();
    }
    // Debug 面板
    let reset_debug_provider = session
        .debug_ui
        .selected_provider
        .as_ref()
        .is_some_and(|id| !provider_exists(session, id));
    if reset_debug_provider {
        session.debug_ui.selected_provider = None;
    }
}

fn provider_exists(session: &AppSession, id: &ProviderId) -> bool {
    session.provider_store.find_by_id(id).is_some()
}
