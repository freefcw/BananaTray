use super::SEAT_API_SOURCE_LABEL;
use crate::models::{QuotaDetailSpec, QuotaInfo, QuotaLabelSpec, QuotaType, RefreshData};
use crate::providers::codeium_family::{self, CodeiumFamilySpec};
use crate::providers::ProviderError;
use anyhow::{Context, Result};
use log::{debug, info};
use serde::Deserialize;
use serde_json::{Map, Value};
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};

const SEAT_API_BASE: &str = "https://server.self-serve.windsurf.com";
/// `overageBalanceMicros` 的单位是美元的百万分之一。
const MICROS_PER_USD: f64 = 1_000_000.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatUserStatus {
    #[serde(default)]
    plan_status: Option<SeatPlanStatus>,
    #[serde(default)]
    email: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatPlanStatus {
    #[serde(default)]
    daily_quota_remaining_percent: Option<i64>,
    #[serde(default)]
    weekly_quota_remaining_percent: Option<i64>,
    #[serde(default)]
    daily_quota_reset_at_unix: Option<String>,
    #[serde(default)]
    weekly_quota_reset_at_unix: Option<String>,
    #[serde(default)]
    plan_info: Option<SeatPlanInfo>,
    /// 超额用量余额，美元的百万分之一。上游可能给字符串或数字。
    #[serde(default)]
    overage_balance_micros: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatPlanInfo {
    #[serde(default)]
    plan_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatResponse {
    #[serde(default)]
    user_status: Option<SeatUserStatus>,
}

pub fn fetch_refresh_data(spec: &CodeiumFamilySpec) -> Result<RefreshData> {
    if spec.kind != crate::models::ProviderKind::Windsurf {
        return Err(ProviderError::unavailable("seat API only available for Devin").into());
    }

    let api_key = get_api_key(spec)?;
    fetch_refresh_data_with_key(spec, &api_key)
}

/// 用显式 api_key 调用 seat API（命名 Key 账号：不读本机 vscdb）。
pub fn fetch_refresh_data_with_key(spec: &CodeiumFamilySpec, api_key: &str) -> Result<RefreshData> {
    if spec.kind != crate::models::ProviderKind::Windsurf {
        return Err(ProviderError::unavailable("seat API only available for Devin").into());
    }

    let url = format!(
        "{}/exa.seat_management_pb.SeatManagementService/GetUserStatus",
        SEAT_API_BASE
    );
    let app_version = detect_windsurf_app_version(spec);

    info!(
        target: "providers",
        "{}: fetching user status from seat management API",
        spec.log_label
    );
    debug!(
        target: "providers",
        "{} seat API app version hint: {:?}",
        spec.log_label,
        app_version
    );

    let request_body = build_request_body(spec, api_key, app_version.as_deref())?;
    let response_text = crate::providers::common::http_client::post_json(&url, &[], &request_body)
        .with_context(|| format!("POST {} failed", url))?;

    let seat_response: SeatResponse = serde_json::from_str(&response_text)
        .with_context(|| "Failed to parse seat API response")?;

    parse_seat_response(seat_response)
}

fn parse_seat_response(seat_response: SeatResponse) -> Result<RefreshData> {
    let user_status = seat_response
        .user_status
        .ok_or_else(|| ProviderError::parse_failed("no user_status in seat API response"))?;

    let plan_status = user_status
        .plan_status
        .ok_or_else(|| ProviderError::parse_failed("no plan_status in seat API response"))?;

    let email = user_status.email;
    let plan_name = plan_status.plan_info.and_then(|p| p.plan_name);

    let mut quotas = Vec::new();

    if let Some(daily_pct) = plan_status.daily_quota_remaining_percent {
        quotas.push(build_seat_quota(
            "daily-quota",
            QuotaLabelSpec::Daily,
            QuotaType::General,
            daily_pct,
            plan_status.daily_quota_reset_at_unix,
        ));
    }

    if let Some(weekly_pct) = plan_status.weekly_quota_remaining_percent {
        quotas.push(build_seat_quota(
            "weekly-quota",
            QuotaLabelSpec::Weekly,
            QuotaType::Weekly,
            weekly_pct,
            plan_status.weekly_quota_reset_at_unix,
        ));
    } else if let Some(quota) = codeium_family::infer_exhausted_weekly_quota(
        // 进入本分支说明 weekly 百分比必为 None（Some 分支已被上方接管）
        None,
        parse_reset_at_unix(plan_status.weekly_quota_reset_at_unix.as_deref()),
        chrono::Utc::now().timestamp(),
    ) {
        // Devin seat API 以缺失 Weekly percentage 表示当前周期已耗尽。
        debug!(
            target: "providers",
            "Devin seat API omitted active weekly remaining percent; treating quota as exhausted"
        );
        quotas.push(quota);
    }

    if let Some(dollars) = plan_status
        .overage_balance_micros
        .as_ref()
        .and_then(overage_balance_usd)
    {
        quotas.push(build_overage_balance_quota(dollars));
    }

    if quotas.is_empty() {
        return Err(ProviderError::no_data().into());
    }

    Ok(
        RefreshData::with_account(quotas, email, plan_name)
            .with_source_label(SEAT_API_SOURCE_LABEL),
    )
}

fn build_seat_quota(
    stable_key: &'static str,
    label: QuotaLabelSpec,
    quota_type: QuotaType,
    remaining_percent: i64,
    reset_at_unix: Option<String>,
) -> QuotaInfo {
    let reset_detail = parse_reset_at_unix(reset_at_unix.as_deref())
        .map(|epoch_secs| QuotaDetailSpec::ResetAt { epoch_secs });

    QuotaInfo::with_key_from_remaining_percent(
        stable_key,
        label,
        remaining_percent as f64,
        quota_type,
        reset_detail,
    )
}

fn parse_reset_at_unix(reset_at_unix: Option<&str>) -> Option<i64> {
    reset_at_unix.and_then(|value| value.parse::<i64>().ok())
}

/// 把超额余额从 micros 换成美元。缺字段、负数和非有限值都不展示。
fn overage_balance_usd(raw: &Value) -> Option<f64> {
    let micros = match raw {
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    if !micros.is_finite() || micros < 0.0 {
        return None;
    }
    let dollars = micros / MICROS_PER_USD;
    dollars.is_finite().then_some(dollars)
}

fn build_overage_balance_quota(dollars: f64) -> QuotaInfo {
    QuotaInfo::balance_only(
        QuotaLabelSpec::ExtraUsage,
        dollars,
        None,
        QuotaType::Credit,
        None,
    )
}

fn get_api_key(spec: &CodeiumFamilySpec) -> Result<String> {
    get_api_key_from_candidates(spec, codeium_family::cache_db_path_candidates(spec))
}

fn get_api_key_from_candidates(
    spec: &CodeiumFamilySpec,
    candidates: impl IntoIterator<Item = std::path::PathBuf>,
) -> Result<String> {
    let mut last_error: Option<anyhow::Error> = None;

    for db_path in candidates {
        if !db_path.exists() {
            continue;
        }

        match read_api_key_from_cache_db(spec, &db_path) {
            Ok(api_key) => return Ok(api_key),
            Err(err) => accumulate_error(&mut last_error, err),
        }
    }

    if let Some(err) = last_error {
        return Err(err);
    }

    Err(cache_db_not_found_error(spec))
}

fn read_api_key_from_cache_db(
    spec: &CodeiumFamilySpec,
    db_path: &std::path::Path,
) -> Result<String> {
    let conn = open_auth_cache_db(spec, db_path)?;
    let auth_status_json = read_auth_status_json_from_cache_db(&conn, spec)?;
    let auth_status = parse_auth_status_json(db_path, &auth_status_json)?;

    extract_api_key_from_auth_status(spec, db_path, &auth_status)
}

fn open_auth_cache_db(
    spec: &CodeiumFamilySpec,
    db_path: &std::path::Path,
) -> Result<rusqlite::Connection> {
    use rusqlite::OpenFlags;

    rusqlite::Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(
        |err| {
            anyhow::anyhow!(
                "cannot open {} cache DB at {}: {}",
                spec.log_label,
                db_path.display(),
                err
            )
        },
    )
}

fn read_auth_status_json_from_cache_db(
    conn: &rusqlite::Connection,
    spec: &CodeiumFamilySpec,
) -> Result<String> {
    Ok(codeium_family::query_auth_status_json(conn, spec)?)
}

fn parse_auth_status_json(db_path: &std::path::Path, auth_status_json: &str) -> Result<Value> {
    serde_json::from_str(auth_status_json).map_err(|err| {
        anyhow::anyhow!(
            "invalid auth status JSON while reading apiKey from {}: {}",
            db_path.display(),
            err
        )
    })
}

fn extract_api_key_from_auth_status(
    spec: &CodeiumFamilySpec,
    db_path: &std::path::Path,
    auth_status: &Value,
) -> Result<String> {
    auth_status
        .get("apiKey")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| {
            anyhow::Error::from(ProviderError::parse_failed(&format!(
                "cannot find apiKey in auth status from {}: {}",
                db_path.display(),
                spec.auth_status_key_candidates.join(", ")
            )))
        })
}

/// 累积错误：保留之前的错误信息作为上下文，避免诊断信息丢失。
fn accumulate_error(slot: &mut Option<anyhow::Error>, new_err: anyhow::Error) {
    if let Some(prev) = slot.take() {
        *slot = Some(anyhow::anyhow!("{}; previously: {}", new_err, prev));
    } else {
        *slot = Some(new_err);
    }
}

fn cache_db_not_found_error(spec: &CodeiumFamilySpec) -> anyhow::Error {
    anyhow::Error::from(ProviderError::unavailable(&format!(
        "{} local cache database not found",
        spec.log_label
    )))
}

fn build_request_body(
    spec: &CodeiumFamilySpec,
    api_key: &str,
    app_version: Option<&str>,
) -> Result<String> {
    let mut metadata = Map::new();
    metadata.insert(
        "ideName".to_string(),
        Value::String(spec.ide_name.to_string()),
    );
    metadata.insert("apiKey".to_string(), Value::String(api_key.to_string()));

    if let Some(version) = app_version.filter(|v| !v.trim().is_empty()) {
        metadata.insert(
            "extensionVersion".to_string(),
            Value::String(version.to_string()),
        );
        metadata.insert("ideVersion".to_string(), Value::String(version.to_string()));
    }

    serde_json::to_string(&serde_json::json!({ "metadata": metadata }))
        .with_context(|| "failed to serialize seat API request body")
}

fn detect_windsurf_app_version(spec: &CodeiumFamilySpec) -> Option<String> {
    if spec.kind != crate::models::ProviderKind::Windsurf {
        return None;
    }
    detect_windsurf_app_version_platform(spec)
}

#[cfg(target_os = "macos")]
fn detect_windsurf_app_version_platform(spec: &CodeiumFamilySpec) -> Option<String> {
    // 优先从 Info.plist 读取版本（最可靠）
    codeium_family::detect_process(spec)
        .ok()
        .and_then(|process| process.binary_path)
        .and_then(|binary_path| info_plist_from_binary_path(&binary_path))
        .and_then(|path| read_cf_bundle_short_version(&path))
        .or_else(|| {
            info_plist_candidates()
                .into_iter()
                .find_map(|path| read_cf_bundle_short_version(&path))
        })
        // Fallback：app bundle 路径异常或 CLI 安装时，尝试 devin/windsurf --version
        .or_else(read_cli_version)
}

#[cfg(not(target_os = "macos"))]
fn detect_windsurf_app_version_platform(spec: &CodeiumFamilySpec) -> Option<String> {
    // 1. 从运行中进程的 --windsurf_version 参数提取（最可靠，直接来自运行实例）
    let from_process = codeium_family::detect_process(spec)
        .ok()
        .and_then(|process| {
            // 1a. 优先从 --windsurf_version 参数提取
            if let Some(v) = process.windsurf_version {
                return Some(v);
            }
            // 1b. 从 binary_path 推导 product.json 路径
            process
                .binary_path
                .as_deref()
                .and_then(product_json_from_binary_path)
                .and_then(|path| read_windsurf_version_from_product_json(&path))
        });
    if from_process.is_some() {
        return from_process;
    }

    // 2. 尝试从已知安装路径的 product.json 读取
    product_json_candidates()
        .into_iter()
        .find_map(|path| read_windsurf_version_from_product_json(&path))
        // 3. CLI fallback
        .or_else(read_cli_version)
}

/// 从 language server binary 路径推导 product.json 位置。
///
/// 典型路径: `/usr/share/devin-desktop/resources/app/extensions/windsurf/bin/language_server_linux_x64`
/// 推导结果: `/usr/share/devin-desktop/resources/app/product.json`
#[cfg(not(target_os = "macos"))]
fn product_json_from_binary_path(binary_path: &str) -> Option<std::path::PathBuf> {
    // 查找 `resources/app/` 段，product.json 就在该目录下
    let marker = "resources/app/";
    let pos = binary_path.find(marker)?;
    Some(std::path::PathBuf::from(&binary_path[..pos + marker.len()]).join("product.json"))
}

#[cfg(not(target_os = "macos"))]
fn product_json_candidates() -> Vec<std::path::PathBuf> {
    let mut candidates = Vec::new();

    // 系统安装路径（devin-desktop 为当前品牌，devin 为历史布局）
    candidates.push(std::path::PathBuf::from(
        "/usr/share/devin-desktop/resources/app/product.json",
    ));
    candidates.push(std::path::PathBuf::from(
        "/usr/share/devin/resources/app/product.json",
    ));
    candidates.push(std::path::PathBuf::from(
        "/usr/share/windsurf/resources/app/product.json",
    ));

    // 用户安装路径
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local/share/devin-desktop/resources/app/product.json"));
        candidates.push(home.join(".local/share/devin/resources/app/product.json"));
        candidates.push(home.join(".local/share/windsurf/resources/app/product.json"));
    }

    candidates
}

#[cfg(not(target_os = "macos"))]
fn read_windsurf_version_from_product_json(path: &std::path::Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    json.get("windsurfVersion")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

#[cfg(target_os = "macos")]
fn info_plist_from_binary_path(binary_path: &str) -> Option<PathBuf> {
    Path::new(binary_path)
        .ancestors()
        .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("app"))
        .map(|app_bundle| app_bundle.join("Contents/Info.plist"))
}

#[cfg(target_os = "macos")]
fn info_plist_candidates() -> Vec<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("/Applications/Devin.app/Contents/Info.plist"),
        PathBuf::from("/Applications/Windsurf.app/Contents/Info.plist"),
    ];
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("Applications/Devin.app/Contents/Info.plist"));
        candidates.push(home.join("Applications/Windsurf.app/Contents/Info.plist"));
    }
    candidates
}

#[cfg(target_os = "macos")]
fn read_cf_bundle_short_version(plist_path: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/defaults")
        .arg("read")
        .arg(plist_path)
        .arg("CFBundleShortVersionString")
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let version = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if version.is_empty() {
        None
    } else {
        Some(version)
    }
}

/// 通过 CLI 读取版本号，作为所有平台的最终 fallback。
///
/// 优先尝试 `devin --version`（品牌重命名后的新命令），
/// 失败则 fallback 到 `windsurf --version`（旧命令）。
fn read_cli_version() -> Option<String> {
    try_cli_version("devin").or_else(|| try_cli_version("windsurf"))
}

fn try_cli_version(cmd: &str) -> Option<String> {
    // 走 CLI 基建：locate_executable 做 PATH 补全；GUI 启动的精简 PATH 下
    // 裸 Command::new 会静默找不到 devin/windsurf。
    let output = crate::providers::common::cli::run_command(cmd, &["--version"]).ok()?;
    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout)
        .ok()?
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_seat_response_parsing() {
        let json = r#"{
            "userStatus": {
                "planStatus": {
                    "dailyQuotaRemainingPercent": 39,
                    "weeklyQuotaRemainingPercent": 45,
                    "dailyQuotaResetAtUnix": "1776585600",
                    "weeklyQuotaResetAtUnix": "1776585600",
                    "planInfo": {
                        "planName": "Pro"
                    }
                },
                "email": "test@example.com"
            }
        }"#;

        let response: SeatResponse = serde_json::from_str(json).unwrap();
        assert!(response.user_status.is_some());

        let user_status = response.user_status.unwrap();
        assert_eq!(user_status.email, Some("test@example.com".to_string()));

        let plan_status = user_status.plan_status.unwrap();
        assert_eq!(plan_status.daily_quota_remaining_percent, Some(39));
        assert_eq!(plan_status.weekly_quota_remaining_percent, Some(45));
        assert_eq!(
            plan_status.daily_quota_reset_at_unix,
            Some("1776585600".to_string())
        );
        assert_eq!(
            plan_status.weekly_quota_reset_at_unix,
            Some("1776585600".to_string())
        );
        assert_eq!(
            plan_status.plan_info.unwrap().plan_name,
            Some("Pro".to_string())
        );
    }

    #[test]
    fn test_parse_seat_response_builds_daily_and_weekly_quotas() {
        let json = r#"{
            "userStatus": {
                "planStatus": {
                    "dailyQuotaRemainingPercent": 100,
                    "weeklyQuotaRemainingPercent": 45,
                    "dailyQuotaResetAtUnix": "1777449600",
                    "weeklyQuotaResetAtUnix": "1777795200",
                    "planInfo": {
                        "planName": "Pro"
                    }
                },
                "email": "test@example.com"
            }
        }"#;

        let response: SeatResponse = serde_json::from_str(json).unwrap();
        let data = parse_seat_response(response).unwrap();

        assert_eq!(data.quotas.len(), 2);
        assert_eq!(data.account_email, Some("test@example.com".to_string()));
        assert_eq!(data.account_tier, Some("Pro".to_string()));
        assert_eq!(data.source_label, Some(SEAT_API_SOURCE_LABEL.to_string()));

        let daily = &data.quotas[0];
        assert_eq!(daily.stable_key, "daily-quota");
        assert_eq!(daily.label_spec, QuotaLabelSpec::Daily);
        assert_eq!(daily.quota_type, QuotaType::General);
        assert!((daily.used - 0.0).abs() < 0.01);
        assert!(matches!(
            daily.detail_spec,
            Some(QuotaDetailSpec::ResetAt {
                epoch_secs: 1777449600
            })
        ));

        let weekly = &data.quotas[1];
        assert_eq!(weekly.stable_key, "weekly-quota");
        assert_eq!(weekly.label_spec, QuotaLabelSpec::Weekly);
        assert_eq!(weekly.quota_type, QuotaType::Weekly);
        assert!((weekly.used - 55.0).abs() < 0.01);
        assert!(matches!(
            weekly.detail_spec,
            Some(QuotaDetailSpec::ResetAt {
                epoch_secs: 1777795200
            })
        ));
    }

    #[test]
    fn test_parse_seat_response_missing_weekly_remaining_marks_active_weekly_quota_exhausted() {
        let future_reset = chrono::Utc::now().timestamp() + 3600;
        let json = format!(
            r#"{{
                "userStatus": {{
                    "planStatus": {{
                        "dailyQuotaRemainingPercent": 78,
                        "dailyQuotaResetAtUnix": "{}",
                        "weeklyQuotaResetAtUnix": "{}"
                    }}
                }}
            }}"#,
            future_reset, future_reset
        );

        let response: SeatResponse = serde_json::from_str(&json).unwrap();
        let data = parse_seat_response(response).unwrap();

        let weekly = data
            .quotas
            .iter()
            .find(|quota| quota.stable_key == "weekly-quota")
            .unwrap();
        assert!((weekly.used - 100.0).abs() < 0.01);
        assert!(matches!(
            weekly.detail_spec,
            Some(QuotaDetailSpec::ResetAt { epoch_secs }) if epoch_secs == future_reset
        ));
    }

    #[test]
    fn test_parse_seat_response_missing_weekly_remaining_with_expired_reset_omits_weekly() {
        let past_reset = chrono::Utc::now().timestamp() - 3600;
        let json = format!(
            r#"{{
                "userStatus": {{
                    "planStatus": {{
                        "dailyQuotaRemainingPercent": 78,
                        "weeklyQuotaResetAtUnix": "{}"
                    }}
                }}
            }}"#,
            past_reset
        );

        let response: SeatResponse = serde_json::from_str(&json).unwrap();
        let data = parse_seat_response(response).unwrap();

        assert_eq!(data.quotas.len(), 1);
        assert_eq!(data.quotas[0].stable_key, "daily-quota");
    }

    #[test]
    fn test_parse_seat_response_uses_remaining_percent_for_current_windsurf_values() {
        let json = r#"{
            "userStatus": {
                "planStatus": {
                    "dailyQuotaRemainingPercent": 65,
                    "weeklyQuotaRemainingPercent": 83,
                    "dailyQuotaResetAtUnix": "1777881600",
                    "weeklyQuotaResetAtUnix": "1778400000",
                    "planInfo": {
                        "planName": "Pro"
                    }
                },
                "email": "test@example.com"
            }
        }"#;

        let response: SeatResponse = serde_json::from_str(json).unwrap();
        let data = parse_seat_response(response).unwrap();

        let daily = data
            .quotas
            .iter()
            .find(|quota| quota.stable_key == "daily-quota")
            .unwrap();
        assert!((daily.used - 35.0).abs() < 0.01);

        let weekly = data
            .quotas
            .iter()
            .find(|quota| quota.stable_key == "weekly-quota")
            .unwrap();
        assert!((weekly.used - 17.0).abs() < 0.01);
    }

    #[test]
    fn test_parse_seat_response_classifies_missing_status_as_parse_failed() {
        for json in [r#"{}"#, r#"{"userStatus": {}}"#] {
            let response: SeatResponse = serde_json::from_str(json).unwrap();
            let err = parse_seat_response(response).unwrap_err();
            assert!(matches!(
                err.downcast_ref::<ProviderError>(),
                Some(ProviderError::ParseFailed { .. })
            ));
        }
    }

    #[test]
    fn test_parse_seat_response_classifies_empty_quota_as_no_data() {
        let response: SeatResponse =
            serde_json::from_str(r#"{"userStatus": {"planStatus": {}}}"#).unwrap();
        let err = parse_seat_response(response).unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::NoData)
        ));
    }

    #[test]
    fn test_parse_seat_response_adds_overage_balance_from_micros_string() {
        let json = r#"{
            "userStatus": {
                "planStatus": {
                    "dailyQuotaRemainingPercent": 100,
                    "overageBalanceMicros": "1829587876",
                    "planInfo": { "planName": "Max" }
                },
                "email": "test@example.com"
            }
        }"#;

        let response: SeatResponse = serde_json::from_str(json).unwrap();
        let data = parse_seat_response(response).unwrap();
        let balance = data
            .quotas
            .iter()
            .find(|quota| quota.stable_key == "extra-usage")
            .expect("overage balance");

        assert_eq!(balance.label_spec, QuotaLabelSpec::ExtraUsage);
        assert_eq!(balance.quota_type, QuotaType::Credit);
        assert!(balance.is_balance_only());
        assert!((balance.remaining_balance.unwrap() - 1829.587876).abs() < 1e-6);
        assert!(data
            .quotas
            .iter()
            .any(|quota| quota.stable_key == "daily-quota"));
    }

    #[test]
    fn test_parse_seat_response_accepts_numeric_overage_balance_including_zero() {
        let json = r#"{
            "userStatus": {
                "planStatus": {
                    "overageBalanceMicros": 10000000
                }
            }
        }"#;

        let response: SeatResponse = serde_json::from_str(json).unwrap();
        let data = parse_seat_response(response).unwrap();

        assert_eq!(data.quotas.len(), 1);
        let balance = &data.quotas[0];
        assert_eq!(balance.stable_key, "extra-usage");
        assert!((balance.remaining_balance.unwrap() - 10.0).abs() < f64::EPSILON);

        let zero: SeatResponse = serde_json::from_str(
            r#"{"userStatus": {"planStatus": {"overageBalanceMicros": "0"}}}"#,
        )
        .unwrap();
        let zero_data = parse_seat_response(zero).unwrap();
        assert_eq!(zero_data.quotas[0].remaining_balance, Some(0.0));
    }

    #[test]
    fn test_parse_seat_response_skips_invalid_overage_balance() {
        for micros in [r#"-1"#, r#""-5""#, r#""nope""#, r#"{}"#] {
            let json = format!(
                r#"{{"userStatus": {{"planStatus": {{"overageBalanceMicros": {micros}}}}}}}"#
            );
            let response: SeatResponse = serde_json::from_str(&json).unwrap();
            let err = parse_seat_response(response).unwrap_err();
            assert!(
                matches!(
                    err.downcast_ref::<ProviderError>(),
                    Some(ProviderError::NoData)
                ),
                "micros {micros} should not produce a balance card"
            );
        }
    }

    #[test]
    fn test_seat_response_missing_fields() {
        let json = r#"{
            "userStatus": {
                "planStatus": {
                    "dailyQuotaRemainingPercent": 50
                }
            }
        }"#;

        let response: SeatResponse = serde_json::from_str(json).unwrap();
        assert!(response.user_status.is_some());

        let plan_status = response.user_status.unwrap().plan_status.unwrap();
        assert_eq!(plan_status.daily_quota_remaining_percent, Some(50));
        assert!(plan_status.daily_quota_reset_at_unix.is_none());
        assert!(plan_status.plan_info.is_none());
    }

    #[test]
    fn test_build_request_body_includes_version_when_available() {
        let body =
            build_request_body(&codeium_family::WINDSURF_SPEC, "api-key", Some("2.1.0")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();

        assert_eq!(
            json.pointer("/metadata/ideName").and_then(|v| v.as_str()),
            Some("windsurf")
        );
        assert_eq!(
            json.pointer("/metadata/apiKey").and_then(|v| v.as_str()),
            Some("api-key")
        );
        assert_eq!(
            json.pointer("/metadata/extensionVersion")
                .and_then(|v| v.as_str()),
            Some("2.1.0")
        );
        assert_eq!(
            json.pointer("/metadata/ideVersion")
                .and_then(|v| v.as_str()),
            Some("2.1.0")
        );
    }

    #[test]
    fn test_build_request_body_omits_version_when_unavailable() {
        let body = build_request_body(&codeium_family::WINDSURF_SPEC, "api-key", None).unwrap();
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();

        assert_eq!(
            json.pointer("/metadata/ideName").and_then(|v| v.as_str()),
            Some("windsurf")
        );
        assert!(json.pointer("/metadata/extensionVersion").is_none());
        assert!(json.pointer("/metadata/ideVersion").is_none());
    }

    #[test]
    fn test_get_api_key_falls_back_to_legacy_db() {
        let primary_dir = tempfile::tempdir().unwrap();
        let fallback_dir = tempfile::tempdir().unwrap();
        let primary_db = primary_dir.path().join("state.vscdb");
        let fallback_db = fallback_dir.path().join("state.vscdb");

        write_auth_status_db(
            &primary_db,
            "windsurfAuthStatus",
            r#"{"email":"new@devin.ai"}"#,
        );
        write_auth_status_db(
            &fallback_db,
            "windsurfAuthStatus",
            r#"{"apiKey":"legacy-key"}"#,
        );

        let api_key = get_api_key_from_candidates(
            &codeium_family::WINDSURF_SPEC,
            vec![primary_db, fallback_db],
        )
        .unwrap();

        assert_eq!(api_key, "legacy-key");
    }

    #[test]
    fn test_get_api_key_skips_invalid_json_and_uses_next_candidate() {
        let primary_dir = tempfile::tempdir().unwrap();
        let fallback_dir = tempfile::tempdir().unwrap();
        let primary_db = primary_dir.path().join("state.vscdb");
        let fallback_db = fallback_dir.path().join("state.vscdb");

        write_auth_status_db(&primary_db, "windsurfAuthStatus", "not-json");
        write_auth_status_db(
            &fallback_db,
            "windsurfAuthStatus",
            r#"{"apiKey":"fallback-key"}"#,
        );

        let api_key = get_api_key_from_candidates(
            &codeium_family::WINDSURF_SPEC,
            vec![primary_db, fallback_db],
        )
        .unwrap();

        assert_eq!(api_key, "fallback-key");
    }

    #[test]
    fn test_get_api_key_reports_unavailable_when_no_candidate_exists() {
        let err = get_api_key_from_candidates(
            &codeium_family::WINDSURF_SPEC,
            Vec::<std::path::PathBuf>::new(),
        )
        .unwrap_err();

        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::Unavailable { .. })
        ));
        assert!(err.to_string().contains("local cache database not found"));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn test_info_plist_from_binary_path_devin() {
        let path = info_plist_from_binary_path(
            "/Applications/Devin.app/Contents/Resources/app/extensions/windsurf/bin/language_server_macos_arm",
        );

        assert_eq!(
            path,
            Some(PathBuf::from("/Applications/Devin.app/Contents/Info.plist"))
        );
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn test_product_json_from_binary_path_devin_desktop() {
        let path = product_json_from_binary_path(
            "/usr/share/devin-desktop/resources/app/extensions/windsurf/bin/language_server_linux_x64",
        );
        assert_eq!(
            path,
            Some(std::path::PathBuf::from(
                "/usr/share/devin-desktop/resources/app/product.json"
            ))
        );
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn test_product_json_from_binary_path_no_match() {
        let path = product_json_from_binary_path("/usr/bin/some_other_binary");
        assert!(path.is_none());
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn test_read_windsurf_version_from_product_json_reads_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("product.json");
        std::fs::write(&path, r#"{"windsurfVersion":"3.6.22"}"#).unwrap();
        assert_eq!(
            read_windsurf_version_from_product_json(&path),
            Some("3.6.22".to_string())
        );
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn test_read_windsurf_version_from_product_json_missing_field_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("product.json");
        std::fs::write(&path, r#"{"other":"value"}"#).unwrap();
        assert!(read_windsurf_version_from_product_json(&path).is_none());
    }

    fn write_auth_status_db(path: &std::path::Path, key: &str, value: &str) {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute(
            "CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
            [key, value],
        )
        .unwrap();
    }
}
