# Banana Tray

A macOS/Linux system tray application for monitoring AI coding assistant quota usage, built with Rust and GPUI.

## Features

- **System tray integration** — left-click opens a compact quota popover; Linux offers dual-mode: native GNOME Shell Extension popup (GNOME + extension installed) or ksni SNI fallback with right-click menu
- **17 built-in provider entries plus YAML custom providers** — quota monitoring plus reference/placeholder entries via APIs, CLIs, and local credential files
- **Settings window** — separate desktop window for full configuration (not constrained by tray panel size)
- **Auto-refresh** — configurable polling interval with per-provider cooldown and deduplication
- **Quota alerts** — configurable system notifications for low, exhausted, recovered, and usage-step states; percentage quotas default to a 10% low-alert threshold, while currency and points quotas use their native remaining values
- **Single instance** — second launch focuses the existing window via IPC
- **Launch at login** — macOS (SMAppService) and Linux (XDG autostart)
- **Global hotkey** — configurable shortcut toggles the popover; defaults to `cmd-shift-s` on macOS and `super-shift-s` on Linux

## Provider Support

`Monitorable` means quota refresh is implemented today. `Placeholder` and `Informational` entries are visible in the app, but they do not fetch quota data yet.

### Implemented Quota Monitoring

| Provider | Data Source | Capability | Notes |
|----------|-------------|------------|-------|
| **Claude** | HTTP API (`api.anthropic.com`) + CLI fallback | Monitorable | Full quota refresh |
| **Gemini** | HTTP API (`googleapis.com`) | Monitorable | Full quota refresh |
| **Copilot** | HTTP API (`api.github.com`) | Monitorable | Full quota refresh |
| **ClinePass** | Cline usage API + local/API Key credentials | Monitorable | 5h rolling, weekly, and monthly limits |
| **Codex** | HTTP API (`chatgpt.com`) + CLI fallback | Monitorable | Full quota refresh |
| **Kimi** | HTTP API (`kimi.com`) | Monitorable | Full quota refresh |
| **Amp** | CLI (`amp usage`) | Monitorable | Full quota refresh |
| **Cursor** | HTTP API (`cursor.com`) + local SQLite token | Monitorable | Full quota refresh |
| **Antigravity** | Cloud quota API (macOS) + local language server API + local cache | Monitorable | Full quota refresh |
| **Devin** | Seat API + local language server API + local cache | Monitorable | Full quota refresh |
| **MiniMax** | HTTP API (`api.minimax.io`) | Monitorable | Full quota refresh |
| **Kiro** | CLI (`kiro-cli chat --no-interactive /usage`) | Monitorable | Full quota refresh |
| **OpenCode Go** | HTTP API (`opencode.ai/zen/go/v1/usage`) + local `auth.json` | Monitorable | OpenCode Go 5h / weekly / monthly; stable settings key remains `opencode` |
| **Grok** | HTTP API (`cli-chat-proxy.grok.com`) + local OAuth | Monitorable | Full quota refresh |
| **ZCode** | GLM Coding Plan quota API + local / API key credentials | Monitorable | Separate 5-hour, weekly, and legacy monthly MCP resets |
| **Custom YAML** | HTTP / CLI | Monitorable | Depends on the YAML plan |

### Reference / TODO Entries

| Provider | Current Source | Capability | Status |
|----------|----------------|------------|--------|
| **Kilo** | Extension detection only | Placeholder | TODO: direct quota monitoring is not implemented |
| **Vertex AI** | Gemini CLI config detection | Informational | Reference-only entry; TODO if direct Vertex AI quota monitoring is added |
| **Custom YAML (`source: placeholder`)** | Placeholder availability check | Placeholder | Reference-only until the YAML plan uses HTTP or CLI data sources |

## Tech Stack

- **Language**: Rust (stable toolchain)
- **UI Framework**: [GPUI](https://crates.io/crates/fc-gpui) (`fc-gpui` v0.12, imported as `gpui`) + [`fc-ui`](https://crates.io/crates/fc-ui) v0.9 component library (imported as `fc_ui`)
- **Async Runtime**: smol v2 (background refresh coordinator)
- **HTTP Client**: ureq v3
- **Logging**: fern + log (file + stdout, with panic hook)
- **Serialization**: serde + serde_json
- **PTY**: portable-pty (for interactive CLI probes and fallbacks)
- **Notifications**: UNUserNotificationCenter (macOS) / notify-rust (Linux)
- **Single Instance**: interprocess (local sockets)
- **Auto-launch**: smappservice-rs (macOS) / XDG desktop files (Linux)
- **D-Bus**: zbus v6 (default runtime) for GNOME Shell Extension IPC (Linux only)
- **GNOME Shell Extension**: GJS (GNOME JavaScript) — native top bar popup with D-Bus proxy

## Getting Started

```bash
# Run development build
cargo run

# Build release
cargo build --release

# Run tests (standard command)
cargo test --lib

# Optional local verification of the GPUI-free lib surface only
cargo test --lib --no-default-features

# Fast lint for the GPUI-free lib surface, matching the PR CI gate
cargo clippy --lib --no-default-features -- -D warnings

# Full app lint, matching the App CI gate
cargo clippy --lib -- -D warnings

# Format
cargo fmt
```

Feature contract:

- Default build enables `app` and is the supported application path for `cargo run` / `cargo build`.
- `--no-default-features` is **not** a supported app build mode. It is kept only for GPUI-free `lib` checks/tests.
- The `bananatray` binary target explicitly requires the `app` feature.
- CI uses fast lib clippy and GPUI-free tests for PRs and branch pushes. App CI additionally runs full app clippy, standard app-feature tests, and app compile checks for Rust/dependency/theme PRs, by manual dispatch, and on a nightly schedule.

## macOS Bundle & DMG

### App Bundle

```bash
# Build and assemble the macOS .app bundle
bash scripts/bundle.sh

# Use an Apple Developer signing identity when available
export CODESIGN_IDENTITY='Apple Development: you@example.com (TEAMID)'
bash scripts/bundle.sh --skip-build
```

### DMG Creation

```bash
# Build .app and create DMG (recommended)
bash scripts/bundle.sh --dmg

# Use existing .app to create DMG
bash scripts/bundle.sh --dmg --skip-build

# Create a DMG from the existing .app without signing the DMG itself
bash scripts/bundle-dmg.sh --skip-build --no-sign

# Install create-dmg for better DMG styling
brew install create-dmg
```

**DMG Features**:
- `bundle.sh --dmg` for one-step local packaging, plus `bundle-dmg.sh` for release pipelines that already assembled the `.app`
- Custom window size and icon layout
- Applications symlink for drag-and-drop installation
- Bundled default background image
- Optional custom background (`resources/macos/dmg-background.png`)
- Optional license display (`LICENSE`)
- Code signing support (with `CODESIGN_IDENTITY`)
- Automatic dependency checking and fallback

**Notes**:

- If `CODESIGN_IDENTITY` is unset, scripts fall back to ad-hoc signing (`-`) for local testing.
- `bundle-dmg.sh --no-sign` skips only the outer DMG signature. It does not remove the signature from an existing `.app`.
- Packaging scripts reject unknown options and options with missing values instead of silently ignoring them.
- Before using an Apple Developer certificate, verify that macOS recognizes it as a valid signing identity:

```bash
security find-identity -v -p codesigning
```

- If the expected identity does not appear, check the certificate chain and private key in Keychain Access. A common cause is an outdated Apple WWDR intermediate certificate or a missing private key.

## Release

GitHub releases are tag-driven and intentionally stop at a draft release for maintainer review:

```bash
git tag v0.1.0
git push origin v0.1.0
```

The `Release` workflow builds Linux and macOS packages, uploads checksums, and leaves the release unpublished. Review the draft on GitHub, then publish it manually. See [docs/release.md](docs/release.md) for the full release checklist.

## Configuration

Settings are persisted as JSON:

- **macOS**: `~/Library/Application Support/BananaTray/settings.json`
- **Linux**: `$XDG_CONFIG_HOME/bananatray/settings.json` (default `~/.config/bananatray/settings.json`)

To sign in to an additional Gemini account in the browser, save your Google **Desktop app** OAuth client JSON as `gemini-oauth-client.json` next to `settings.json` and set its permissions to `0600`. The default Gemini CLI account and imported CPA accounts with their own client credentials work without this file.

## Logging

Runtime logs use `fern` with dual output (stdout + file):

- **macOS**: `~/Library/Logs/bananatray/bananatray.log`
- **Linux**: `$XDG_STATE_HOME/bananatray/bananatray.log` (default `~/.local/state/bananatray/bananatray.log`)
- **Override**: set `BANANATRAY_LOG_DIR=/path/to/dir` to write logs to a custom directory
- **Log level**: controlled by `RUST_LOG` (default: `info`)
- **Rotation**: size-based with a hard disk cap (default ~25 MiB); configured via `logging.{max_bytes,max_files}` in settings.json. See `docs/logging.md`.
- **Format**: `timestamp [LEVEL] target     message`

## Architecture

High-level module boundaries:

- `application/` — Action-Reducer-Effect pipeline and selectors
- `models/` — core data types and persisted settings (GPUI-free)
- `runtime/` — shared foreground state, effect execution, and context capabilities
- `bootstrap/` — app composition root and concrete shell orchestration
- `ui/` — GPUI views and widgets
- `refresh/` — background scheduling and refresh execution
- `providers/` — built-in/custom providers and `ProviderManager`
- `dbus/` — D-Bus service for GNOME Shell Extension (Linux only); zbus interface + signal bridge
- `platform/` / `tray/` — OS integration and tray lifecycle
- `gnome-shell-extension/` (project root) — GNOME Shell Extension (GJS): PanelMenu.Button + D-Bus proxy + quota popup

Key design decisions:

1. **Action-Reducer-Effect** — UI and background events become `AppAction`, reducers emit `AppEffect`, and `runtime/` executes effects.
2. **GPUI isolation** — core state and domain logic stay in GPUI-free modules; the app shell lives behind `feature = "app"`.
3. **Provider extensibility** — providers expose identity, capability tier, availability, refresh semantics, and optional settings capability through `AiProvider`.
4. **Background refresh** — refresh runs off the UI thread and reports stable result semantics back to the foreground.

For current architecture details, see [docs/architecture.md](docs/architecture.md) and the module `README.md` files under `src/`.
