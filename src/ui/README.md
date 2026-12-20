# src/ui/

GPUI-dependent UI module. Contains concrete view types, rendering logic, widgets, and view-local state. This module consumes `runtime::AppState` but does not own reducer/effect execution.

> **Build constraint**: This module is behind `cfg(feature = "app")` in `lib.rs`. GPUI proc macros crash during test compilation, so pure logic is extracted to `src/application/state.rs`, `src/application/` (including `selectors/format.rs`), and `models/`.

## Files

- `mod.rs` — exports `AppView`; shared state now comes from `runtime::AppState`

## Responsibilities

- render tray popup and settings window views
- keep GPUI-only state local to views
- translate user interaction into `AppAction`
- provide concrete view factories and popup lifecycle entry points for bootstrap

## Boundaries

- may depend on `gpui`
- should read shared app state through `runtime::AppState`; session changes are dispatched as `AppAction` rather than written by view constructors
- should not own settings persistence, refresh scheduling, or reducer execution
- should keep concrete view handles and weak refs inside `ui`, not inside `AppState`

### `mod.rs` — Module exports

- **`AppView`** — re-exported from `views/app_view.rs`

### `views/` — GPUI View Components

- `app_view.rs` — **`AppView`** GPUI view struct implementing `Render`. Renders the tray popup with top navigation bar, content area, and global action footer. 每次渲染按 `popup_height()` 同步调整窗口高度（含切 tab、Overview 展开/折叠、Provider 折线放大/收起），超出 `MAX_HEIGHT` 的内容走内容区滚动。macOS 的 resize 走 `platform::popup_window::resize_popup_window`（`resize_anchored` 钉住顶边、关掉动画）。
- `nav.rs` — Tab-style navigation bar. Provider order follows `AppSettings::ordered_providers()`. Overview pill inserted first when enabled. 展示风格由 `settings.display.nav_tab_style` 控制：`Full`（默认）所有项显示「图标 + 名称」；`Compact` 在项数超过 4 时仅当前选中项展开文字、未选中项显示居中图标 + 名称 Tooltip。切换 Tab 时锁定上一项展开 bounds 并在下一帧测量新项 bounds 后自动滚入可视区域与驱动果冻滑块动画；左右翻页指示器常驻占位、仅可滚动时显示素色 chevron，点击把目标项滚到视口边缘；可滚动方向同时在滚动容器边缘叠加 `20px` 面板底色渐变遮罩，缓和截断边缘。`settings.display.nav_status_dots` 开启后，配额注意 / 偏低或刷新异常的 Provider 会在图标右上角叠加对应状态色点（两种风格通用）。
- `overview_panel.rs` — Overview panel: compact provider cards showing all enabled providers' quota status at a glance. Click-through to provider detail. 2+ 配额的卡片默认折叠（名称旁附带所展示配额的紧凑标签：设了主额度展示主额度，否则展示最差配额，省去套餐等级等冗余前缀）、可展开为多行；行内不重复渲染状态文字徽章（状态已由左侧状态圆点和进度条颜色表达），数值列紧贴右侧固定宽进度条，把水平空间留给名称与配额标签；纯余额/积分/超额用量项渲染分段细虚线轨道而非百分比进度条。展开态不是 view-local 状态，而是 `AppAction::ToggleOverviewExpanded` 写入 `AppSession::overview_expanded` 后由 `overview_view_state` 回读，因此弹窗销毁重建（macOS 每次关闭都会）后仍保留，重启应用则回到折叠。展开按钮使用 24×24 点击区域和 localized tooltip（外层焦点容器 ID 固定以保持键盘焦点，内层 tooltip 宿主 ID 随展开态切换以实时刷新浮层），默认无描边，Tab 聚焦时才显示焦点环，并支持 Enter / Space 切换。
- `provider_panel.rs` — Provider detail view: header, account card (shows tier + data source in normal state, or stale failure warning with tooltip when refresh failed; includes labeled Dashboard entry button), quota bars/rings/merged cards, rate-limit reset card, and stale failure badge for providers without an account card. 配额卡内嵌折线按 `quota_key` 画在对应配额卡底部，时间范围跟「显示」里的「卡片折线」走（近 24 小时或配额当前周期），没有匹配序列时卡片保持原高度。线条与圆圈整张卡可点放大 / 收起折线（每张卡独立，进程内记忆），放大后折线变成一张卡的高度，窗口随高度重算变大；双行 / 宽松 / 紧凑把全部配额合成一张多行卡（行密度依次递减），迷你卡逐条渲染半高小卡，这四种平时不画折线，点击对应条目 / 迷你卡在该配额下方展开折线，再点收起，窗口按 `CARD_HISTORY_EXTRA` 加高。

### `settings_window/` — Full Settings Window

Separate desktop window with tabbed settings UI:
- `mod.rs` — window shell, tab routing (`General / Providers / Display / Alerts / About / Debug?`), `SettingsView`, and concrete view factory for `bootstrap`
- `general_tab.rs` — system & window (start at login, auto-hide popup window, global hotkey), sync & history (refresh cadence, history retention, clear all history), developer toggle, and quit action
- `providers/` — provider sidebar + detail panel
- `display_tab.rs` — interface & menu bar (theme, language, tray icon style), tray popup layout (overview, nav bar style & status dots, account info, dashboard & refresh buttons), quota cards & charts (display mode, card style, sparkline range, merge history charts)
- `alerts_tab.rs` — desktop notifications (master toggle, usage reminder step, notification sound) and global quota status & alert thresholds
- `debug_tab.rs` / `about_tab.rs` — remaining settings tabs

### `widgets/` — Reusable UI Components

Organized into three sub-modules (see [widgets/README.md](widgets/README.md) for full details):

- `primitives/` — Atomic visual building blocks: icon, toggle, tooltip
- `controls/` — Interactive controls: action_button, icon_button, segmented_control, cadence_dropdown, hotkey_field, input_actions
- `display/` — Data display components: quota_bar, info_row, card, provider_icon

All components are re-exported through `widgets/mod.rs` — callers use `crate::ui::widgets::X` without knowing the sub-directory.

## Data Flow

```
TrayController (tray/controller.rs)
  └─ runtime::AppState (Rc<RefCell<...>>)
       ├─ View reads `state.session` or selector output during render
       ├─ View-safe action → `runtime::dispatch_in_context()`
       ├─ Window / App action → `bootstrap::dispatch_in_window()` / `bootstrap::dispatch_in_app()`
       │   ├─ `application::reduce_at(&mut state.session, action, time)`
       │   └─ execute `AppEffect` in GPUI / App context
       └─ RefreshCoordinator event → `AppAction::RefreshEventReceived` → reducer

bootstrap shell adapters
  ├─ directly call ui popup rerender / clear entry points
  └─ directly call ui::settings_window::build_settings_view()
       └─ dispatch SettingsWindowOpened before constructing the view

View / window actions
  ├─ view-safe callbacks → `runtime::dispatch_in_context()`
  └─ App / Window callbacks → `bootstrap::dispatch_in_app()` / `bootstrap::dispatch_in_window()`
```

## Constraints

- All files in this module may import from `gpui`. Test-sensitive logic must be in `src/application/state.rs`, `src/application/`, or `models/`.
- `runtime::AppState` is wrapped in `Rc<RefCell<...>>` (single-threaded, GPUI is !Send).
- Window sizing uses `PopupLayout` constants from `models/layout.rs`.
- Icon paths are relative to the asset root (e.g. `"src/icons/settings.svg"`).
- `use gpui::*;` is forbidden in `src/`. CI enforces this via `scripts/check-gpui-imports.sh`.

## GPUI Import Rules

- Prefer explicit type/function imports such as `use gpui::{div, px, App, Window};`.
- Import GPUI extension traits explicitly when method chains require them. Common ones are `Styled`, `ParentElement`, `InteractiveElement`, `StatefulInteractiveElement`, `IntoElement`, `AnimationExt`, and `AppContext`.
- Keep `gpui::prelude::FluentBuilder as _` only where builder helpers are actually used.
- If a file uses `id()` early and becomes `Stateful<Div>`, expect to need stateful traits like `StatefulInteractiveElement` or animation traits.
- When a hover or animation closure stops inferring, prefer adding the concrete GPUI type import, for example `StyleRefinement`, instead of widening imports.
