use crate::providers::common::http_client;
use anyhow::Result;
use std::time::Duration;

pub(super) const GLOBAL_QUOTA_URL: &str = "https://api.z.ai/api/monitor/usage/quota/limit";
pub(super) const CHINA_QUOTA_URL: &str = "https://open.bigmodel.cn/api/monitor/usage/quota/limit";
pub(super) const GLOBAL_CUSTOMER_INFO_URL: &str =
    "https://api.z.ai/api/biz/customer/getCustomerInfo";
pub(super) const CHINA_CUSTOMER_INFO_URL: &str =
    "https://open.bigmodel.cn/api/biz/customer/getCustomerInfo";

const CUSTOMER_INFO_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn fetch_quota(url: &str, api_key: &str) -> Result<String> {
    let authorization = format!("Authorization: Bearer {api_key}");
    let headers = [
        authorization.as_str(),
        "Accept: application/json",
        "User-Agent: BananaTray",
    ];
    http_client::get(url, &headers)
}

/// 按已命中的官方网关拉取账号信息（best-effort，独立短超时）。
pub(super) fn fetch_customer_info(url: &str, api_key: &str) -> Result<String> {
    let authorization = format!("Authorization: Bearer {api_key}");
    let headers = [
        authorization.as_str(),
        "Accept: application/json",
        "User-Agent: BananaTray",
    ];
    http_client::get_with_timeout(url, &headers, Some(CUSTOMER_INFO_TIMEOUT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_urls_stay_on_official_gateways() {
        assert_eq!(
            GLOBAL_QUOTA_URL,
            "https://api.z.ai/api/monitor/usage/quota/limit"
        );
        assert_eq!(
            CHINA_QUOTA_URL,
            "https://open.bigmodel.cn/api/monitor/usage/quota/limit"
        );
    }

    #[test]
    fn customer_info_urls_stay_on_official_gateways() {
        assert_eq!(
            GLOBAL_CUSTOMER_INFO_URL,
            "https://api.z.ai/api/biz/customer/getCustomerInfo"
        );
        assert_eq!(
            CHINA_CUSTOMER_INFO_URL,
            "https://open.bigmodel.cn/api/biz/customer/getCustomerInfo"
        );
    }
}
