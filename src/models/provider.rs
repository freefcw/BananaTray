use serde::{Deserialize, Serialize};
use std::borrow::Cow;

// ============================================================================
// ProviderId: 统一标识内置或自定义 Provider
// ============================================================================

/// Provider 统一标识符
///
/// 区分内置 Provider（ProviderKind）、内置类型的额外账号实例
/// 和自定义 Provider（通过字符串 ID 标识）
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderId {
    /// 内置 Provider 的默认账号（本机登录态）
    BuiltIn(ProviderKind),
    /// 内置 Provider 的额外账号实例；id_key 为 `{kind}@{slug}`（如 `codex@work`）
    Account(ProviderKind, String),
    /// 自定义 Provider（YAML 声明），格式为 "name:source"
    Custom(String),
}

impl ProviderId {
    /// 获取配置文件中使用的标识符
    pub fn id_key(&self) -> String {
        match self {
            ProviderId::BuiltIn(kind) => kind.id_key().to_string(),
            ProviderId::Account(kind, slug) => format!("{}@{}", kind.id_key(), slug),
            ProviderId::Custom(id) => id.clone(),
        }
    }

    /// 从标识符反查 ProviderId
    ///
    /// `{内置key}@{slug}` 解析为 Account；纯内置 key 返回 BuiltIn，其余返回 Custom。
    /// 自定义 Provider 校验禁止 `{内置key}@` 前缀，因此不会撞名。
    pub fn from_id_key(key: &str) -> Self {
        if let Some((head, slug)) = key.split_once('@') {
            if !slug.is_empty() && !slug.contains('@') && !slug.contains(':') && !slug.contains('#')
            {
                if let Some(kind) = ProviderKind::from_id_key(head) {
                    return ProviderId::Account(kind, slug.to_string());
                }
            }
        }
        ProviderKind::from_id_key(key)
            .map(ProviderId::BuiltIn)
            .unwrap_or_else(|| ProviderId::Custom(key.to_string()))
    }

    /// 判断是否为内置 Provider 的默认账号（不含账号实例）
    pub fn is_builtin(&self) -> bool {
        matches!(self, ProviderId::BuiltIn(_))
    }

    /// 判断是否为内置 Provider 的额外账号实例
    pub fn is_account(&self) -> bool {
        matches!(self, ProviderId::Account(..))
    }

    /// 账号实例在凭证快照中的 secret key（`{id_key}#token`）。
    /// 内置/自定义 id 不会走到这条约定，仅账号实例的 `Key` 来源使用。
    pub fn credential_key(&self) -> String {
        format!("{}#token", self.id_key())
    }

    /// 判断是否为自定义 Provider
    pub fn is_custom(&self) -> bool {
        matches!(self, ProviderId::Custom(_))
    }

    /// 判断是否为动态实例（账号实例或自定义 Provider）。
    /// 动态实例的数量随用户配置变化，需要在热重载/配置同步时增删状态。
    pub fn is_dynamic(&self) -> bool {
        !matches!(self, ProviderId::BuiltIn(_))
    }

    /// 如果是内置 Provider 的默认账号，返回 Some(ProviderKind)，否则返回 None
    pub fn as_builtin(&self) -> Option<ProviderKind> {
        match self {
            ProviderId::BuiltIn(kind) => Some(*kind),
            ProviderId::Account(..) | ProviderId::Custom(_) => None,
        }
    }

    /// 账号实例的 slug（仅 Account 变体有值）
    pub fn account_slug(&self) -> Option<&str> {
        match self {
            ProviderId::Account(_, slug) => Some(slug),
            _ => None,
        }
    }

    /// 获取 ProviderKind（自定义 Provider 返回 ProviderKind::Custom；
    /// 账号实例返回其驱动类型的 kind）
    pub fn kind(&self) -> ProviderKind {
        match self {
            ProviderId::BuiltIn(kind) | ProviderId::Account(kind, _) => *kind,
            ProviderId::Custom(_) => ProviderKind::Custom,
        }
    }
}

impl std::fmt::Display for ProviderId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.id_key())
    }
}

// ============================================================================
// Provider 类型定义
// ============================================================================

macro_rules! define_provider_kind {
    ($($variant:ident => $id:literal => $module:ident::$provider:ident),* $(,)?) => {
        /// 支持的 AI Provider 枚举
        ///
        /// 内置 Provider 由 crate 级 manifest 生成，`Custom` 用于 YAML 声明的自定义 Provider。
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum ProviderKind {
            $($variant,)*
            /// YAML 声明的自定义 Provider
            Custom,
        }

        impl ProviderKind {
            /// 获取所有内置 Provider（不含 Custom）
            pub fn all() -> &'static [ProviderKind] {
                &[$(Self::$variant),*]
            }

            /// Manifest 中第一个内置 Provider，用作各种 fallback。
            pub fn first() -> ProviderKind {
                Self::all()[0]
            }

            /// 配置文件中使用的小写标识符
            pub fn id_key(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                    Self::Custom => "custom",
                }
            }

            /// 从小写标识符反查 ProviderKind
            pub fn from_id_key(key: &str) -> Option<Self> {
                match key {
                    $($id => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

crate::builtin_provider_manifest::builtin_provider_manifest!(define_provider_kind);

/// Provider 元数据
///
/// 字段语义约束：
/// - `display_name`: 产品名称，用于 UI 标签和排序（如 "Kiro", "Amp", "Copilot"）
/// - `brand_name`: 母品牌/公司名称，用于品牌归属展示（如 "AWS", "GitHub"）；
///   若产品即品牌则与 `display_name` 相同（如 "Amp"）
/// - `source_label`: 数据来源标识，用于 Debug/Settings 中展示数据获取方式（如 "kiro api"）
/// - `icon_asset`: 图标资源标识——打包路径 `src/icons/*.svg`、本地 `.svg` 文件绝对路径，
///   或单字符文本（自定义 Provider 回退到 display_name 首字母）
/// - `dashboard_url`: 官方用量仪表盘 URL
/// - `account_hint`: 账户类型提示文本（如 "GitHub account"）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderMetadata {
    pub kind: ProviderKind,
    pub display_name: String,
    pub brand_name: String,
    pub icon_asset: String,
    pub dashboard_url: String,
    pub account_hint: String,
    pub source_label: String,
}

/// Provider 描述符
///
/// 将注册 ID 与展示元数据收敛到单一入口，避免 `id()/metadata()/kind()` 分散定义。
/// `id` 使用 `Cow` 以同时支持内置 Provider（`&'static str`）和自定义 Provider（`String`）。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderDescriptor {
    pub id: Cow<'static, str>,
    pub metadata: ProviderMetadata,
}

/// Provider 的能力层级。
///
/// 用于区分：
/// - 可直接监控配额的 provider
/// - 仅用于说明/引导的 informational entry
/// - 可被发现但当前无法监控的 placeholder entry
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderCapability {
    #[default]
    Monitorable,
    Informational,
    Placeholder,
}

impl ProviderCapability {
    /// 是否参与正常刷新链路（启动 / 周期 / 手动 / Debug）。
    pub fn supports_refresh(self) -> bool {
        matches!(self, Self::Monitorable)
    }
}

// ============================================================================
// Provider 设置 UI 能力声明（纯数据模型，不依赖 GPUI）
// ============================================================================

/// Token 输入型设置的编辑语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenEditMode {
    /// 当前 token 已存储在设置中，可直接编辑已有值。
    EditStored,
    /// 当前 token 来自外部来源或尚未配置，用户只能设置新的本地 override。
    SetNew,
}

/// Token 输入面板的运行时展示状态（纯数据，不依赖 UI 框架）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenInputState {
    pub has_token: bool,
    pub masked: Option<String>,
    pub source_i18n_key: Option<&'static str>,
    pub edit_mode: TokenEditMode,
}

/// Token 输入型设置的静态配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenInputCapability {
    /// credential 存取 key（对应 `ProviderSettings` 中的存储 key）
    pub credential_key: &'static str,
    /// 输入框 placeholder 的 i18n key
    pub placeholder_i18n_key: &'static str,
    /// 帮助提示文本的 i18n key
    pub help_tip_i18n_key: &'static str,
    /// 标题的 i18n key
    pub title_i18n_key: &'static str,
    /// 描述的 i18n key
    pub description_i18n_key: &'static str,
    /// Token 创建链接
    pub create_url: &'static str,
}

/// Provider 设置 UI 的能力声明
///
/// 由 `ProviderCapabilities::settings_capability()` 返回，UI 层据此直接渲染对应的交互面板。
///
/// 新增支持交互设置的 Provider 只需返回合适的变体，无需修改 selector / UI 代码（OCP）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SettingsCapability {
    /// 无交互设置（自动管理型，默认）
    #[default]
    None,
    /// Token 输入型设置（如 Copilot GitHub Token）
    TokenInput(TokenInputCapability),
    /// NewAPI 型自定义 Provider — 显示站点地址和「编辑」按钮
    NewApiEditable {
        /// 当前配置的站点地址，用于在设置卡片里标明这张卡管的是哪个中转站
        base_url: String,
    },
    /// Script 型自定义 Provider — 显示解释器和脚本编辑按钮
    ScriptEditable {
        /// 运行脚本的解释器命令（如 python3）
        interpreter: String,
    },
}

impl ProviderMetadata {
    /// 用于兜底场景的占位元数据，避免在多个调用点重复构造默认值。
    pub fn fallback(kind: ProviderKind) -> Self {
        let display_name = format!("{:?}", kind);
        Self {
            kind,
            display_name: display_name.clone(),
            brand_name: display_name,
            source_label: "unknown".to_string(),
            account_hint: "account".to_string(),
            icon_asset: "src/icons/provider-unknown.svg".to_string(),
            dashboard_url: String::new(),
        }
    }
}

impl ProviderDescriptor {
    pub fn kind(&self) -> ProviderKind {
        self.metadata.kind
    }

    pub fn metadata(&self) -> &ProviderMetadata {
        &self.metadata
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_provider_kind_all_not_empty() {
        let all = ProviderKind::all();
        assert!(!all.is_empty());
        // 确保没有重复
        let mut seen = std::collections::HashSet::new();
        for kind in all {
            assert!(
                seen.insert(kind),
                "Duplicate ProviderKind in all(): {:?}",
                kind
            );
        }
    }

    #[test]
    fn test_id_key_format() {
        assert_eq!(ProviderKind::Claude.id_key(), "claude");
        assert_eq!(ProviderKind::Gemini.id_key(), "gemini");
        assert_eq!(ProviderKind::VertexAi.id_key(), "vertexai");
        assert_eq!(ProviderKind::Windsurf.id_key(), "windsurf");
        assert_eq!(ProviderKind::Grok.id_key(), "grok");
    }

    #[test]
    fn test_id_keys_are_unique_and_round_trip() {
        let mut seen = std::collections::HashSet::new();
        for &kind in ProviderKind::all() {
            let id_key = kind.id_key();
            assert!(
                seen.insert(id_key),
                "Duplicate ProviderKind id_key: {id_key}"
            );
            assert_eq!(ProviderKind::from_id_key(id_key), Some(kind));
        }
    }

    #[test]
    fn test_from_id_key() {
        assert_eq!(
            ProviderKind::from_id_key(ProviderKind::Codex.id_key()),
            Some(ProviderKind::Codex)
        );
        assert_eq!(
            ProviderKind::from_id_key(ProviderKind::OpenCode.id_key()),
            Some(ProviderKind::OpenCode)
        );
        assert_eq!(
            ProviderKind::from_id_key("windsurf"),
            Some(ProviderKind::Windsurf)
        );
        assert_eq!(ProviderKind::from_id_key("unknown"), None);
    }

    #[test]
    fn test_provider_id_account_round_trip() {
        let id = ProviderId::Account(ProviderKind::Codex, "work".to_string());
        assert_eq!(id.id_key(), "codex@work");
        assert_eq!(ProviderId::from_id_key("codex@work"), id);
        assert!(id.is_account() && id.is_dynamic() && !id.is_builtin());
        assert_eq!(id.as_builtin(), None);
        assert_eq!(id.account_slug(), Some("work"));
        assert_eq!(id.kind(), ProviderKind::Codex);
    }

    #[test]
    fn test_provider_id_from_id_key_rejects_malformed_account_keys() {
        // `@` 后为空、二次分隔、含 `:`/`#` 的 key 都不能解析成账号实例，
        // 统一回落 Custom，保住内置/自定义边界。
        for key in [
            "codex@",
            "codex@@x",
            "codex@a@b",
            "codex@a:b",
            "codex@a#b",
            "nosuchkind@work",
        ] {
            match ProviderId::from_id_key(key) {
                ProviderId::Custom(custom) => assert_eq!(custom, key),
                other => panic!("{key} 解析成了 {other:?}，期望 Custom"),
            }
        }
    }
}

/// 底部导航页签
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavTab {
    /// 总览面板：所有 Provider 配额概览
    Overview,
    Provider(ProviderId),
}
