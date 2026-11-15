use std::cell::RefCell;
use std::rc::Rc;

use log::info;

use crate::application::{AppAction, SettingsEffect};

use super::super::AppState;

pub(super) fn run(state: &Rc<RefCell<AppState>>, effect: SettingsEffect) -> Vec<AppAction> {
    match effect {
        SettingsEffect::PersistSettings => {
            let s = state.borrow();
            s.settings_writer.schedule(s.session.settings.clone());
        }
        SettingsEffect::PersistCredentials => {
            let s = state.borrow();
            let path = crate::credentials_store::credentials_path();
            if let Err(err) = crate::credentials_store::save(&path, &s.session.account_credentials)
            {
                log::warn!(target: "settings", "credentials.json 保存失败: {}", err);
            }
        }
        SettingsEffect::SyncAutoLaunch(enabled) => {
            crate::platform::auto_launch::schedule_sync(enabled);
        }
        SettingsEffect::ApplyLocale(language) => {
            crate::i18n::apply_locale(&language);
        }
        SettingsEffect::UpdateLogLevel(level) => {
            update_log_level(&level);
        }
        SettingsEffect::ResolveTokenInputState {
            provider_id,
            request_id,
        } => {
            return super::token_input::run(state, provider_id, request_id);
        }
    }
    Vec::new()
}

fn update_log_level(level: &str) {
    if let Some(filter) = parse_log_level(level) {
        log::set_max_level(filter);
        info!(target: "settings", "log level changed to: {}", level);
    }
}

fn parse_log_level(value: &str) -> Option<log::LevelFilter> {
    match value.to_lowercase().as_str() {
        "error" => Some(log::LevelFilter::Error),
        "warn" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" => Some(log::LevelFilter::Trace),
        _ => None,
    }
}
