//! AI Provider 核心接口定义。

use super::{default_token_input_state, ProviderError, ProviderResult};
use crate::models::{
    AppSettings, AuthMethod, ProviderCapability, ProviderDescriptor, ProviderSettings, RefreshData,
    ResolvedAuth, SettingsCapability, TokenInputState,
};
use async_trait::async_trait;
use std::path::Path;

/// Provider 执行时的运行上下文。
///
/// `auth` 是本次刷新解析好的授权来源；`provider_credentials` 是 settings 中
/// BananaTray 托管凭证的快照（含已注入的账号密钥条目），供既有探测链继续工作。
pub struct ProviderExecutionContext<'a> {
    pub provider_credentials: &'a ProviderSettings,
    /// 本次刷新的授权来源。`LocalDefault` 时 provider 走既有探测链，行为与旧版一致。
    pub auth: ResolvedAuth,
}

impl ProviderExecutionContext<'_> {
    /// 本次刷新使用的 BananaTray 托管 OAuth 凭证文件（CPA 兼容单账号 JSON）。
    pub fn oauth_file(&self) -> Option<&Path> {
        match &self.auth {
            ResolvedAuth::OAuthFile(path) => Some(path.as_path()),
            _ => None,
        }
    }

    /// 命名账号使用的托管密钥：Token 直接返回；其余来源返回 None。
    /// `MissingToken` 由 provider 视为"密钥缺失"配置错误，不许回落本机探测链。
    pub fn managed_token(&self) -> Option<&str> {
        match &self.auth {
            ResolvedAuth::Token(token) => Some(token.as_str()),
            _ => None,
        }
    }

    /// 是否为默认本机登录态（允许回落本机探测链）。
    pub fn is_local_default(&self) -> bool {
        matches!(self.auth, ResolvedAuth::LocalDefault)
    }

    /// `Key` 来源声明了但密钥缺失（命名账号不得回落本机探测链）。
    pub fn is_missing_token(&self) -> bool {
        matches!(self.auth, ResolvedAuth::MissingToken)
    }

    /// 命名账号的默认报错：`Key` 来源但密钥缺失。
    pub fn missing_token_error(&self, what: &str) -> Option<ProviderError> {
        matches!(self.auth, ResolvedAuth::MissingToken).then(|| ProviderError::config_missing(what))
    }

    /// `Key` 来源声明了但密钥缺失时直接报配置错误；其余来源放行。
    pub fn require_token(&self, what: &str) -> ProviderResult<()> {
        match self.missing_token_error(what) {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// 托管密钥优先；`MissingToken` 返回 None（不许回落本机探测链）；
    /// `LocalDefault`/`OAuthFile` 回落 `local`。
    pub fn managed_token_or(&self, local: impl FnOnce() -> Option<String>) -> Option<String> {
        match &self.auth {
            ResolvedAuth::Token(token) => Some(token.clone()),
            ResolvedAuth::MissingToken => None,
            _ => local(),
        }
    }
}

/// AI Provider 的核心刷新接口。
#[async_trait]
#[allow(clippy::double_must_use)]
pub trait AiProvider: Send + Sync {
    /// 获取 Provider 的描述符（ID + 元数据）
    fn descriptor(&self) -> ProviderDescriptor;

    /// 检查当前环境是否满足刷新条件。
    async fn check_availability(&self, _ctx: &ProviderExecutionContext<'_>) -> ProviderResult<()> {
        Ok(())
    }

    /// 核心方法：拉取最新的配额/用量情况。
    ///
    /// 默认返回 `NoData`；`Monitorable` provider 必须覆盖此方法。
    /// `Placeholder` / `Informational` provider 无需实现。
    async fn refresh(&self, _ctx: &ProviderExecutionContext<'_>) -> ProviderResult<RefreshData> {
        Err(ProviderError::NoData)
    }
}

/// Provider 的产品 / 设置能力适配器。
pub trait ProviderCapabilities: Send + Sync {
    /// 声明该 Provider 的设置 UI 能力（默认无交互设置）
    ///
    /// 返回 `SettingsCapability::TokenInput` 即可让 Settings UI 自动显示
    /// Token 输入面板，无需在 selector 或 UI 层硬编码。
    fn settings_capability(&self) -> SettingsCapability {
        SettingsCapability::None
    }

    /// 声明 provider 的能力层级。
    ///
    /// `Monitorable` 参与正常刷新链路；
    /// `Informational` / `Placeholder` 只作为说明入口展示，不参与常规刷新。
    fn provider_capability(&self) -> ProviderCapability {
        ProviderCapability::Monitorable
    }

    /// 声明该 Provider 在默认本机登录态之外支持的授权方式。
    ///
    /// 默认为空：只能监控本机默认登录态（单账号）。
    /// 声明 `AuthMethod::OAuth` / `AuthMethod::Key` 后，
    /// `ProviderAccount` 才能以对应来源配置该类型的额外账号。
    fn extra_auth_methods(&self) -> &'static [AuthMethod] {
        &[]
    }

    /// 解析 TokenInput 面板的运行时展示状态。
    ///
    /// 默认行为：若 provider 声明了 `SettingsCapability::TokenInput`，
    /// 则仅从 settings 中读取该 credential 的当前值。
    fn resolve_token_input_state(&self, settings: &AppSettings) -> Option<TokenInputState> {
        match self.settings_capability() {
            SettingsCapability::TokenInput(config) => {
                Some(default_token_input_state(settings, config.credential_key))
            }
            _ => None,
        }
    }
}

/// Provider 注册表中使用的完整条目类型。
pub trait ProviderEntry: AiProvider + ProviderCapabilities {}

impl<T> ProviderEntry for T where T: AiProvider + ProviderCapabilities {}
