# src/providers/common/

Provider 共享基础设施，提供所有 Provider 实现的通用工具。

## 文件说明

### `cli.rs` — CLI 命令执行

解决 macOS GUI 应用 `PATH` 受限的问题，为 CLI 类 Provider（Claude, Codex, Amp, Kiro 等）提供统一的命令执行层：

- **`command_exists(binary)`** — 检查 CLI 是否可用
- **`run_command(binary, args)`** — 执行命令，`NotFound` 错误统一映射为 `ProviderError::CliNotFound`
- **`ensure_success(output)`** — 对 `run_command()` 结果执行严格退出码校验
- **`run_lenient_command()`** — 宽容模式，有输出就返回 Ok（适用于 amp/kiro-cli 偶发非零退出码）
- **`stdout_or_stderr_text()`** — 某些 CLI 把业务输出写到 stderr 的兜底方案
- 非交互式 CLI 统一带超时，超时映射为 `ProviderError::Timeout`
- stdout / stderr 捕获有上限（与 HTTP / PTY 共享 `MAX_EXTERNAL_PAYLOAD_BYTES`）；超限即杀掉
  子进程并报失败，不把狂吐输出读进内存

### `path_resolver.rs` — CLI 路径解析

`cli.rs` 和 `runner.rs` 共享同一套路径规则，避免 GUI 环境下不同执行路径对 CLI 是否存在给出不同结论：

- **`enriched_path()` / `enrich_path(path)`** — 补充 `~/.local/bin`、`~/.bun/bin`、`~/.cargo/bin`、`~/.npm-global/bin`、`~/.amp/bin`、Homebrew 和系统路径
- **`locate_executable(binary)`** — 先查绝对路径和当前 `PATH`，再按共享候选目录兜底定位可执行文件

### `config_paths.rs` — 配置目录候选路径

为读取本地应用配置的 Provider 提供统一的候选路径构造：

- **`config_dir_with_xdg_fallback(relative_path)`** — 先使用 `dirs::config_dir()` 解析平台标准 config 根目录，再追加 `~/.config/` fallback，并自动去重
- 覆盖 Cursor、Copilot、Devin（兼容旧 Windsurf 目录）/ Antigravity 这类本地配置扫描场景，保留 macOS `~/Library/Application Support` 与 XDG fallback 双路径扫描能力

### `http_client.rs` — HTTP 客户端（ureq）

为 API 类 Provider（Gemini, Custom YAML 等）提供统一的 HTTP 请求层：

- **`HttpError`** — 结构化 HTTP 错误枚举（`Timeout` / `Transport` / `HttpStatus { code }` /
  `InsecureScheme` / `Redirect` / `BodyTooLarge { limit }`），
  provider 可通过 `downcast_ref::<HttpError>()` 精确分类，`ProviderError::classify()` 自动将
  401/403 映射为 `AuthRequired`、超时映射为 `Timeout`、传输错误映射为 `NetworkFailed`；
  安全策略拒绝（非 https / 跨 origin 重定向 / 正文超限）归为 `FetchFailed`，不可重试
- **`get()` / `get_raw_http_response()`** — GET 请求变体（4xx/5xx 返回 `HttpError::HttpStatus`）；
  `get` 返回 body，`get_raw_http_response` 额外拼回状态行 + 响应头
  （供 Codex 这类逐行解析原始 HTTP 响应的调用方使用）
- **`post_json()` / `post_form()`** — POST 请求（JSON / form-urlencoded）
- 全局共享 `LazyLock<Agent>`；`http_status_as_error(false)` 让 `check_status` 统一接管非 2xx，
  且错误正文**不读取、不记录、不传播**（可能含 token / 邮箱等敏感信息），`HttpStatus` 只携带状态码
- 安全策略：仅允许 `https`（回环地址除外）；重定向由本模块手动处理且**仅跟随同 origin（scheme / host / port）**（ureq 自动
  跟随不会剥离自定义密钥头如 `X-Api-Key`，跨主机跟随等于把凭证交给第三方），非 GET 不跟随；
  响应正文有上限（与 CLI / PTY 共享 `MAX_EXTERNAL_PAYLOAD_BYTES`），超限报 `BodyTooLarge`
- `set_headers!` 宏统一处理 `"Key: Value"` 格式的 header 注入

### `jwt.rs` — JWT 解码

- **`decode_payload<T>(token)`** — 从 JWT 中提取 payload 段并反序列化
- 不做签名验证（仅用于读取 claim 信息，如 Copilot 的 token 到期时间）

### `managed_oauth.rs` — 托管 OAuth 账号统一刷新

- **`check_managed_oauth_file(path)`** — 校验托管 CPA JSON 文件存在性；缺失返回 `ConfigMissing`，绝不回落本机默认目录
- **`run_managed_oauth(kind, path, fetch)`** — Codex / Claude / Gemini / Grok 共用的托管 OAuth 刷新流（预刷新 → 请求 → 401/403 单次强制刷新并重试 → 结构化错误保留，网络超时 / 5xx 不误报 `SessionExpired`，过期不附带外部 CLI 重登建议）

### `secret.rs` — Secret 预览脱敏

- **`mask_secret_preview(secret, middle_mask, short_mask)`** — Unicode-safe 的 secret 预览脱敏辅助函数，统一前后各 4 个字符的保留规则；默认 token 预览、Copilot token preview、Codeium-family debug preview 都复用它，短字符串由调用方决定展示样式

### `runner.rs` — 交互式 PTY 运行器

为需要终端环境的 CLI（Claude, Codex）提供 PTY 模拟：

- **`InteractiveRunner`** — 通过 `portable-pty` 创建伪终端，模拟真实 shell 环境
- **`InteractiveOptions`** — 超时、idle timeout、自动应答、环境变量排除、周期性 Enter
- 支持 `auto_responses` 机制自动回应 CLI 的交互式提示（如 `Continue? [y/n]` → `y`）
- 使用独立读线程 + 有界 `mpsc::sync_channel` 实现非阻塞 I/O
- 捕获缓冲和 reader 队列都有上限（与 HTTP / CLI 共享 `MAX_EXTERNAL_PAYLOAD_BYTES`）；超限即停止捕获并杀掉子进程，避免狂吐输出在 channel 中无限排队
- 会话结束时尝试终止 PTY 进程组并等待读线程退出，避免超时或提前返回留下子进程与 reader 线程

## 消费关系

```
providers/claude/         → cli.rs + runner.rs
providers/codex/          → runner.rs + http_client.rs
providers/amp/            → cli.rs
providers/kiro.rs         → cli.rs
providers/copilot/        → config_paths.rs + http_client.rs + jwt.rs
providers/gemini/         → http_client.rs
providers/kimi/           → http_client.rs
providers/opencode/       → http_client.rs
providers/cursor/         → config_paths.rs + http_client.rs
providers/minimax/        → http_client.rs
providers/codeium_family/ → config_paths.rs + http_client.rs
providers/windsurf/       → http_client.rs（Devin / legacy Windsurf auth lookup。注：`windsurf` 目录与代码中各标识仍作为兼容稳定键/包名，对应界面上的 Devin）
providers/custom/         → http_client.rs
```

`path_resolver.rs` 是 `cli.rs` / `runner.rs` 的内部依赖，不由 provider facade 直接拼路径规则。`config_paths.rs`
只负责平台 config 根目录和 XDG fallback 候选，不读取文件、不决定 provider 级错误语义。
