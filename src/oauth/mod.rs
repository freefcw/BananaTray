//! 应用内 OAuth 2.0 PKCE 登录、Token 刷新与 CPA 兼容凭证存储（GPUI-free）。

pub mod flow;
pub mod pkce;
pub mod store;

pub use flow::{
    load_valid_record, refresh_record_in_place, run_browser_login, run_browser_login_with_hook,
    OAuthFlowError, OAuthRefreshError,
};
pub use store::{
    account_filename, load_cpa_import, load_record, oauth_dir, parse_cpa_json, path_for_account_in,
    path_for_id, path_for_id_in, prune_orphan_files, remove_record, save_record,
    save_record_if_unchanged, CpaImportError, CpaOAuthRecord, SaveIfUnchangedOutcome,
};
