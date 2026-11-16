#[cfg(feature = "app")]
pub(crate) mod api;
mod auth;
mod availability;
mod descriptor;
pub(crate) mod extractor;
mod fetch;
#[cfg(feature = "app")]
mod file_ops;
#[cfg(any(feature = "app", test))]
pub(in crate::providers::custom) mod generator;
mod json_file;
mod legacy_migrate;
#[cfg(feature = "app")]
mod lifecycle_error;
pub(crate) mod loader;
#[cfg(any(feature = "app", test))]
pub(in crate::providers::custom) mod locator;
mod log_utils;
#[cfg(feature = "app")]
mod newapi_lifecycle;
mod plan;
pub(crate) mod provider;
pub(in crate::providers::custom) mod schema;
#[cfg(feature = "app")]
mod script_provider_lifecycle;
mod url;
mod validate;

// 唯一使用方是 generator（cfg 门控）；lib-only 构建下不编译。
#[cfg(any(feature = "app", test))]
pub(crate) const NEWAPI_SOURCE_LABEL: &str = "newapi api";
pub(crate) const SCRIPT_SOURCE_LABEL: &str = "script";
pub(crate) const MERGED_SOURCE_LABEL: &str = "merged";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::providers::custom) enum CustomProviderOrigin {
    NewApi,
    Script,
}

impl CustomProviderOrigin {
    pub(in crate::providers::custom) fn from_id(custom_id: &str) -> Option<Self> {
        if custom_id.ends_with(":newapi") {
            Some(Self::NewApi)
        } else if custom_id.ends_with(":script") {
            Some(Self::Script)
        } else {
            None
        }
    }
}

pub use loader::load_custom_providers;

#[cfg(test)]
mod source_label_tests {
    use super::{MERGED_SOURCE_LABEL, NEWAPI_SOURCE_LABEL, SCRIPT_SOURCE_LABEL};
    use crate::application::display_source_label;
    use crate::models::test_helpers::setup_test_locale;

    #[test]
    fn generated_source_labels_have_their_own_translation() {
        let _locale_guard = setup_test_locale();
        let custom_fallback = display_source_label("no-such-source-label");
        let cli_fallback = display_source_label("no-such cli");
        for raw in [
            NEWAPI_SOURCE_LABEL,
            SCRIPT_SOURCE_LABEL,
            MERGED_SOURCE_LABEL,
        ] {
            let label = display_source_label(raw);
            assert!(
                label != custom_fallback && label != cli_fallback,
                "custom source_label {raw:?} 未收录，会回落到通用文案 {label:?}"
            );
        }
    }
}
