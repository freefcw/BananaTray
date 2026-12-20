# src/oauth/

BananaTray 应用内 OAuth 登录、Token 刷新与 CPA（CLIProxyAPI）兼容凭证存储（GPUI-free）。

## 设计原则

- **所有权归 BananaTray**：无论是通过浏览器应用内 OAuth 登录，还是手动导入 CPA JSON 文件，最终都落盘为 `<app_config_dir>/auth/{provider}-{slug}.json`（Unix `0600` 原子写），由 BananaTray 独占维护过期刷新与 `refresh_token` 轮转，不与外部 CLI / CPA 争抢同一凭证文件。
- **CPA 格式兼容**：采用一账号一 JSON 的扁平结构（`type` / `email` / `access_token` / `refresh_token` / `id_token` / `account_id` / `expired` / `expiry` / `last_refresh` 等），并通过 `#[serde(flatten)]` 保留未知字段（如 CPA 的 `model_aliases`、`disabled`）；Gemini 同时同步顶层字段与嵌套 `token` 对象，导入时兼容 CPA 扁平与嵌套两种形态。
- **脱敏边界**：`CpaOAuthRecord` 覆写 `Debug` 隐藏所有 token/secret 字段；HTTP 错误走 `http_client` 脱敏链路；所有 OAuth I/O 仅在后台线程执行，不触碰 GPUI。

Gemini 登录从 `<app_config_dir>/gemini-oauth-client.json` 的 `installed` 对象读取客户端 ID 与密钥。仅使用这两个字段，授权和换码端点固定。登录时读取一次，授权回调、换码与 CPA 存储共用该快照。刷新优先使用账号保存的完整凭证，缺项时仅用匹配的本机配置补全。配置错误在浏览器启动前返回 `OAuthFlowError::GeminiClientConfig`，刷新时返回 `OAuthRefreshError::InvalidFile`。

## 模块结构

| 文件 | 职责 |
|------|------|
| `mod.rs` | 对外门面导出 |
| `pkce.rs` | 零依赖 SHA-256（FIPS 180-4）、`/dev/urandom` CSPRNG 与 RFC 7636 PKCE (`S256`) / `state` 生成 |
| `store.rs` | `CpaOAuthRecord` 模型、CPA / 原生 JSON 与引号/`file://` 路径导入、单账号 `0600` 原子读写、CAS 条件回写（防旧刷新覆盖新凭证）与启动孤儿文件修剪 |
| `flow.rs` | Codex / Claude / Gemini / Grok 单一 `OAuthProviderSpec` 规格、`localhost` IPv4/IPv6 双栈回环回调监听、授权链接回调钩子、授权码换 Token 与结构化 `OAuthRefreshError` 刷新 |
