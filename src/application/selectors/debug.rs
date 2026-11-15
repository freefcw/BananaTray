//! Debug Tab 的 ViewModel 选择器
//!
//! 将 AppSession + DebugContext 转换为 Debug Tab 所需的 ViewState。
//! selector 是纯函数：`(AppSession, DebugContext) → DebugTabViewState`
//! 所有 I/O 和环境变量读取都由 runtime 层收集后通过 DebugContext 注入。

use super::super::state::AppSession;
use super::format::{
    format_failure_diagnostic, format_refresh_status, format_relative_refresh_age,
};
use crate::models::{ConnectionStatus, ProviderId};
use crate::utils::log_capture::LogEntry;
use rust_i18n::t;
use std::path::PathBuf;

// ============================================================================
// 运行时上下文（在调用 selector 之前由 runtime/ui infrastructure 构造）
// ============================================================================

/// Debug Tab 所需的运行时信息。
/// Selector 不直接读取副作用来源，而是从此结构中获取已收集的数据。
#[derive(Debug, Clone)]
pub struct DebugContext {
    /// 当前日志级别 (RUST_LOG)
    pub log_level: String,
    /// 日志文件路径
    pub log_path: Option<PathBuf>,
    /// 日志文件大小（若文件存在）
    pub log_file_size: Option<u64>,
    /// 操作系统版本信息
    pub os_info: String,
    /// 当前 locale
    pub locale: String,
    /// 配置文件路径
    pub settings_path: String,
    /// 应用版本号
    pub app_version: String,
    /// 调试控制台捕获的日志条目（从 LogCapture 读取）
    pub captured_logs: Vec<LogEntry>,
}

// ============================================================================
// ViewState 类型定义
// ============================================================================

/// Debug Tab 整体 ViewState
#[derive(Debug, Clone)]
pub struct DebugTabViewState {
    pub log: LogViewState,
    pub providers: Vec<ProviderDiagnosticItem>,
    pub environment: EnvironmentViewState,
    pub console: DebugConsoleViewState,
}

/// 调试控制台区域
#[derive(Debug, Clone)]
pub struct DebugConsoleViewState {
    /// 可选择的 Provider 列表（已启用的）
    pub available_providers: Vec<(ProviderId, String)>,
    /// 当前选中的 Provider
    pub selected_provider: Option<ProviderId>,
    /// Provider 下拉是否展开（无可选项时始终为 false）
    pub provider_dropdown_open: bool,
    /// 是否正在调试刷新中
    pub refresh_active: bool,
    /// 捕获的日志条目
    pub log_entries: Vec<CapturedLogEntry>,
    /// 日志条目数量（用于显示计数）
    pub log_count: usize,
}

/// 单条捕获的日志（用于 UI 渲染）
#[derive(Debug, Clone)]
pub struct CapturedLogEntry {
    pub timestamp: String,
    pub level: String,
    pub level_color: LogLevelColor,
    pub target: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
pub enum LogLevelColor {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

/// 日志区域
#[derive(Debug, Clone)]
pub struct LogViewState {
    pub current_level: String,
    pub dropdown_open: bool,
    pub log_path: Option<String>,
    pub log_file_size: Option<String>,
}

/// 单个 Provider 的诊断信息
#[derive(Debug, Clone)]
#[allow(dead_code)] // kind 用于测试断言，error_message 用于 debug_info_text
pub struct ProviderDiagnosticItem {
    pub id: ProviderId,
    pub display_name: String,
    pub icon: String,
    pub source: String,
    pub status_text: String,
    pub status_dot: ProviderDiagnosticStatus,
    pub quota_count: usize,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderDiagnosticStatus {
    Connected,
    Refreshing,
    Error,
    Disconnected,
    Disabled,
}

/// 环境信息
#[derive(Debug, Clone)]
pub struct EnvironmentViewState {
    pub app_version: String,
    pub os_info: String,
    pub log_level: String,
    pub locale: String,
    pub settings_path: String,
    pub log_path: String,
    pub providers_summary: String,
    pub refresh_interval: String,
}

/// 环境信息行身份。
///
/// label 只负责展示；行为分支必须依赖 kind，避免翻译文案改变 UI 行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentRowKind {
    Version,
    OperatingSystem,
    LogLevel,
    Locale,
    SettingsPath,
    LogPath,
    Providers,
    RefreshInterval,
}

#[derive(Debug, Clone)]
pub struct EnvironmentRowViewState {
    pub kind: EnvironmentRowKind,
    pub label: String,
    pub value: String,
}

impl EnvironmentViewState {
    pub fn rows(&self) -> Vec<EnvironmentRowViewState> {
        vec![
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::Version,
                label: t!("debug.env.version").to_string(),
                value: self.app_version.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::OperatingSystem,
                label: t!("debug.env.os").to_string(),
                value: self.os_info.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::LogLevel,
                label: t!("debug.env.log_level").to_string(),
                value: self.log_level.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::Locale,
                label: t!("debug.env.locale").to_string(),
                value: self.locale.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::SettingsPath,
                label: t!("debug.env.settings_path").to_string(),
                value: self.settings_path.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::LogPath,
                label: t!("debug.env.log_path").to_string(),
                value: self.log_path.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::Providers,
                label: t!("debug.env.providers").to_string(),
                value: self.providers_summary.clone(),
            },
            EnvironmentRowViewState {
                kind: EnvironmentRowKind::RefreshInterval,
                label: t!("debug.env.refresh").to_string(),
                value: self.refresh_interval.clone(),
            },
        ]
    }
}

// ============================================================================
// Selector 函数（纯函数，无 I/O）
// ============================================================================

/// 构建 Debug Tab 的完整 ViewState
///
/// 纯函数：所有运行时数据通过 `ctx` 注入
pub fn debug_tab_view_state(session: &AppSession, ctx: &DebugContext) -> DebugTabViewState {
    DebugTabViewState {
        log: build_log_view_state(session, ctx),
        providers: build_provider_diagnostics(session),
        environment: build_environment_view_state(session, ctx),
        console: build_console_view_state(session, ctx),
    }
}

fn build_log_view_state(session: &AppSession, ctx: &DebugContext) -> LogViewState {
    LogViewState {
        current_level: ctx.log_level.clone(),
        dropdown_open: session.debug_ui.log_level_dropdown_open,
        log_path: ctx.log_path.as_ref().map(|p| p.display().to_string()),
        log_file_size: ctx
            .log_file_size
            .map(crate::platform::system::format_file_size),
    }
}

fn build_provider_diagnostics(session: &AppSession) -> Vec<ProviderDiagnosticItem> {
    session
        .provider_store
        .providers
        .iter()
        .map(|provider| {
            let is_enabled = session.settings.provider.is_enabled(&provider.provider_id);

            let (status_text, status_dot) = if !is_enabled {
                (
                    t!("provider.state.disabled").to_string(),
                    ProviderDiagnosticStatus::Disabled,
                )
            } else {
                match provider.connection {
                    ConnectionStatus::Connected => {
                        let time_text = provider
                            .last_refreshed_instant
                            .map(|instant| format_relative_refresh_age(instant.elapsed().as_secs()))
                            .unwrap_or_else(|| format_refresh_status(provider));
                        (
                            t!("debug.provider.connected", time = time_text).to_string(),
                            ProviderDiagnosticStatus::Connected,
                        )
                    }
                    ConnectionStatus::Refreshing => (
                        t!("provider.status.refreshing").to_string(),
                        ProviderDiagnosticStatus::Refreshing,
                    ),
                    ConnectionStatus::Error => {
                        let msg = provider
                            .last_failure
                            .as_ref()
                            .map(format_failure_diagnostic)
                            .unwrap_or_else(|| t!("provider.unknown_error").to_string());
                        (
                            t!("debug.provider.error", msg = msg).to_string(),
                            ProviderDiagnosticStatus::Error,
                        )
                    }
                    ConnectionStatus::Disconnected => {
                        let msg = provider
                            .last_failure
                            .as_ref()
                            .map(|failure| {
                                t!(
                                    "debug.provider.disconnected_detail",
                                    msg = format_failure_diagnostic(failure)
                                )
                                .to_string()
                            })
                            .unwrap_or_else(|| t!("debug.provider.disconnected").to_string());
                        (msg, ProviderDiagnosticStatus::Disconnected)
                    }
                }
            };

            let quota_count = if is_enabled { provider.quotas.len() } else { 0 };

            ProviderDiagnosticItem {
                id: provider.provider_id.clone(),
                display_name: provider.display_label().to_string(),
                icon: provider.icon_asset().to_string(),
                source: provider.source_label().to_string(),
                status_text,
                status_dot,
                quota_count,
                error_message: if is_enabled {
                    provider
                        .last_failure
                        .as_ref()
                        .map(format_failure_diagnostic)
                } else {
                    None
                },
            }
        })
        .collect()
}

fn build_environment_view_state(session: &AppSession, ctx: &DebugContext) -> EnvironmentViewState {
    let enabled_count = session
        .provider_store
        .providers
        .iter()
        .filter(|p| session.settings.provider.is_enabled(&p.provider_id))
        .count();
    let total_count = session.provider_store.providers.len();

    let refresh_text = if session.settings.system.refresh_interval_mins == 0 {
        t!("cadence.manual").to_string()
    } else {
        t!(
            "debug.env.refresh_minutes",
            n = session.settings.system.refresh_interval_mins
        )
        .to_string()
    };

    EnvironmentViewState {
        app_version: ctx.app_version.clone(),
        os_info: ctx.os_info.clone(),
        log_level: ctx.log_level.clone(),
        locale: ctx.locale.clone(),
        settings_path: ctx.settings_path.clone(),
        log_path: ctx
            .log_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "—".to_string()),
        providers_summary: t!(
            "debug.env.providers_summary",
            enabled = enabled_count,
            total = total_count
        )
        .to_string(),
        refresh_interval: refresh_text,
    }
}

/// 将环境信息和 Provider 诊断收集为一个可复制的纯文本报告
pub fn build_debug_info_text(state: &DebugTabViewState) -> String {
    let env = &state.environment;
    let mut lines = vec![
        t!("debug.info.title").to_string(),
        "=====================".to_string(),
        format!("{}: {}", t!("debug.env.version"), env.app_version),
        format!("{}: {}", t!("debug.env.os"), env.os_info),
        format!("{}: {}", t!("debug.env.log_level"), env.log_level),
        format!("{}: {}", t!("debug.env.log_path"), env.log_path),
        format!("{}: {}", t!("debug.env.settings_path"), env.settings_path),
        format!("{}: {}", t!("debug.env.locale"), env.locale),
        format!("{}: {}", t!("debug.env.providers"), env.providers_summary),
        format!("{}: {}", t!("debug.env.refresh"), env.refresh_interval),
    ];

    if let Some(ref size) = state.log.log_file_size {
        lines.push(format!("{}: {}", t!("debug.env.log_size"), size));
    }

    lines.push(String::new());
    lines.push(t!("debug.info.provider_section").to_string());

    for p in &state.providers {
        let quota_info = if p.quota_count > 0 {
            t!("debug.info.quotas_count", n = p.quota_count).to_string()
        } else {
            "—".to_string()
        };
        lines.push(format!(
            "  {:<14}: {} ({})",
            p.display_name, p.status_text, quota_info
        ));
    }

    lines.join("\n")
}

/// 将 Debug Console 日志格式化为复制到剪贴板的纯文本。
pub fn format_debug_console_logs(entries: &[CapturedLogEntry]) -> String {
    entries
        .iter()
        .map(|entry| {
            format!(
                "{} [{}] {} {}",
                entry.timestamp, entry.level, entry.target, entry.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn build_console_view_state(session: &AppSession, ctx: &DebugContext) -> DebugConsoleViewState {
    let available_providers: Vec<(ProviderId, String)> = session
        .provider_store
        .providers
        .iter()
        .filter(|p| session.settings.provider.is_enabled(&p.provider_id) && p.supports_refresh())
        .map(|p| (p.provider_id.clone(), p.display_label().to_string()))
        .collect();
    let selected_provider = session.debug_ui.selected_provider.clone().filter(|id| {
        available_providers
            .iter()
            .any(|(available_id, _)| available_id == id)
    });

    // 从 DebugContext 注入的日志条目转换为 UI ViewState
    let log_count = ctx.captured_logs.len();
    let log_entries: Vec<CapturedLogEntry> = ctx
        .captured_logs
        .iter()
        .map(|entry| CapturedLogEntry {
            timestamp: entry.timestamp.clone(),
            level: entry.level.to_string().to_uppercase(),
            level_color: match entry.level {
                log::Level::Error => LogLevelColor::Error,
                log::Level::Warn => LogLevelColor::Warn,
                log::Level::Info => LogLevelColor::Info,
                log::Level::Debug => LogLevelColor::Debug,
                log::Level::Trace => LogLevelColor::Trace,
            },
            target: entry.target.clone(),
            message: entry.message.clone(),
        })
        .collect();

    DebugConsoleViewState {
        provider_dropdown_open: session.debug_ui.provider_dropdown_open
            && !available_providers.is_empty(),
        available_providers,
        selected_provider,
        refresh_active: session.debug_ui.refresh_active,
        log_entries,
        log_count,
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
