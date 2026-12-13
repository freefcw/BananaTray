use super::components::{render_dark_card, TAB_PADDING_X};
use super::display_tab::render_quota_card_style_row;
use super::providers::render_usage_section;
use super::quota_thresholds::{self, QuotaThresholdChange};
use super::quota_usage::{render_provider_quota_usage_card, render_quota_usage_stepper};
use super::SettingsView;
use crate::application::{
    QuotaThresholdUnitViewState, RateLimitResetRowView, RateLimitResetSectionView,
    ResetExpiryUrgency, SettingChange, SettingsProviderUsageViewState,
};
use crate::i18n::test_locale_guard;
use crate::models::{
    AppSettings, ProviderId, ProviderKind, QuotaCardStyle, QuotaDisplayMode, QuotaThresholdTarget,
    QuotaThresholdUnit, QuotaThresholds, QuotaThresholdsError,
};
use crate::providers::{ProviderManager, ProviderManagerHandle};
use crate::runtime::{
    AppState, AppWorkers, BackgroundJobSender, PersistentJobSender, SettingsWriter,
};
use crate::theme::Theme;
use gpui::{
    div, point, px, size, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement,
    Modifiers, ParentElement, Pixels, Render, Styled, TestAppContext, VisualTestContext, Window,
};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn make_state() -> Rc<RefCell<AppState>> {
    let (tx, _rx) = smol::channel::bounded(1);
    let (custom_provider_tx, _custom_provider_rx) = PersistentJobSender::channel(1);
    let (script_test_tx, _script_test_rx) = BackgroundJobSender::channel(1);
    let (clipboard_tx, _clipboard_rx) = BackgroundJobSender::channel(1);
    let manager = ProviderManagerHandle::new(ProviderManager::new());
    let state = Rc::new(RefCell::new(AppState::new(
        AppWorkers {
            refresh: crate::refresh::RefreshWorker::detached(tx),
            custom_provider: custom_provider_tx,
            script_test: script_test_tx,
            clipboard: clipboard_tx,
        },
        manager,
        AppSettings::default(),
        crate::credentials_store::CredentialsStore::default(),
        None,
    )));
    state.borrow_mut().settings_writer = SettingsWriter::spawn_for_test(|_| true);
    state
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear());
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing debug bounds for selector {selector}"))
}

fn click_selector(cx: &mut VisualTestContext, selector: &'static str) {
    draw(cx);
    let target = bounds(cx, selector);
    cx.simulate_click(target.center(), Modifiers::none());
    draw(cx);
}

struct UsageHarness {
    selection: Option<u8>,
    inherited: Option<u8>,
    changes: Rc<RefCell<Vec<Option<u8>>>>,
    provider_layout: bool,
}

impl Render for UsageHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selection = self.selection;
        let inherited = self.inherited;
        let changes = self.changes.clone();
        let entity = cx.entity().clone();
        let theme = Theme::dark();
        let on_change = move |step: Option<u8>, _window: &mut Window, cx: &mut gpui::App| {
            changes.borrow_mut().push(step);
            entity.update(cx, |harness, cx| {
                harness.selection = step;
                cx.notify();
            });
        };
        // Provider 级（有全局值可继承）渲染完整卡片，全局入口只渲染步进器。
        let row = match inherited {
            Some(global) => render_provider_quota_usage_card(selection, global, &theme, on_change),
            None => render_quota_usage_stepper(selection, None, &theme, on_change),
        };
        if self.provider_layout {
            // 复现设置窗最小宽度：侧栏 160 + 分隔线 + 详情区内边距 24。
            div()
                .size_full()
                .flex()
                .child(div().flex_shrink_0().h_full().w(px(160.0)))
                .child(div().flex_shrink_0().h_full().w(px(1.0)))
                .child(div().flex_1().min_w_0().h_full().px(px(24.0)).child(row))
        } else {
            div().size_full().child(row)
        }
    }
}

fn add_usage_window<'a>(
    cx: &'a mut TestAppContext,
    selection: Option<u8>,
    inherited: Option<u8>,
    changes: &Rc<RefCell<Vec<Option<u8>>>>,
) -> (Entity<UsageHarness>, &'a mut VisualTestContext) {
    add_usage_window_with_layout(cx, selection, inherited, false, changes)
}

fn add_usage_window_with_layout<'a>(
    cx: &'a mut TestAppContext,
    selection: Option<u8>,
    inherited: Option<u8>,
    provider_layout: bool,
    changes: &Rc<RefCell<Vec<Option<u8>>>>,
) -> (Entity<UsageHarness>, &'a mut VisualTestContext) {
    let changes = changes.clone();
    cx.add_window_view(move |_, _| UsageHarness {
        selection,
        inherited,
        changes,
        provider_layout,
    })
}

struct ThresholdHarness {
    view: Entity<SettingsView>,
    target: QuotaThresholdTarget,
    provider_layout: bool,
    changes: Rc<RefCell<Vec<SettingChange>>>,
}

impl Render for ThresholdHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let target = self.target.clone();
        let changes = self.changes.clone();
        let on_change: Rc<QuotaThresholdChange> = Rc::new(move |change, window, _cx| {
            changes.borrow_mut().push(change);
            window.refresh();
        });
        let section = self.view.update(cx, |view, cx| {
            let units: Vec<QuotaThresholdUnitViewState> = {
                let state = view.state.borrow();
                let settings = &state.session.settings;
                QuotaThresholdUnit::ALL
                    .iter()
                    .map(|&unit| match &target {
                        QuotaThresholdTarget::Global => QuotaThresholdUnitViewState {
                            unit,
                            override_thresholds: None,
                            effective: settings.quota.thresholds(unit),
                        },
                        QuotaThresholdTarget::Provider(id) => QuotaThresholdUnitViewState {
                            unit,
                            override_thresholds: settings
                                .provider
                                .quota_threshold_override(id, unit),
                            effective: settings.effective_quota_rules(id).thresholds(unit),
                        },
                    })
                    .collect()
            };
            quota_thresholds::render_quota_thresholds_section(
                view,
                target.clone(),
                &units,
                &theme,
                window,
                cx,
                on_change,
            )
        });
        if self.provider_layout {
            div()
                .size_full()
                .flex()
                .child(div().flex_shrink_0().h_full().w(px(160.0)))
                .child(div().flex_shrink_0().h_full().w(px(1.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px(px(24.0))
                        .child(section),
                )
        } else {
            div().size_full().px(px(16.0)).child(section)
        }
    }
}

fn add_threshold_window<'a>(
    cx: &'a mut TestAppContext,
    target: QuotaThresholdTarget,
    provider_layout: bool,
    changes: &Rc<RefCell<Vec<SettingChange>>>,
) -> (Entity<ThresholdHarness>, &'a mut VisualTestContext) {
    let changes = changes.clone();
    cx.add_window_view(move |_, cx| ThresholdHarness {
        view: cx.new(|cx| SettingsView::new(make_state(), cx)),
        target,
        provider_layout,
        changes,
    })
}

fn harness_view(
    harness: &Entity<ThresholdHarness>,
    cx: &VisualTestContext,
) -> Entity<SettingsView> {
    harness.read_with(cx, |harness, _| harness.view.clone())
}

fn begin_draft(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    target: &QuotaThresholdTarget,
    unit: QuotaThresholdUnit,
) {
    view.update(cx, |view, cx| {
        let effective = {
            let settings = &view.state.borrow().session.settings;
            match target {
                QuotaThresholdTarget::Global => settings.quota.thresholds(unit),
                QuotaThresholdTarget::Provider(id) => {
                    settings.effective_quota_rules(id).thresholds(unit)
                }
            }
        };
        view.begin_quota_threshold_draft(target.clone(), unit, effective, cx);
    });
    draw(cx);
}

fn set_draft_values(
    view: &Entity<SettingsView>,
    cx: &mut VisualTestContext,
    warning: &str,
    critical: &str,
    notify: &str,
) {
    let (warning_input, critical_input, notify_input) = view.read_with(cx, |view, _| {
        let draft = view
            .quota_threshold_draft
            .as_ref()
            .expect("threshold draft must be open");
        (
            draft.warning.clone(),
            draft.critical.clone(),
            draft.notify.clone(),
        )
    });
    warning_input.update(cx, |input, _| {
        input.content = warning.into();
    });
    critical_input.update(cx, |input, _| {
        input.content = critical.into();
    });
    notify_input.update(cx, |input, _| {
        input.content = notify.into();
    });
}

fn assert_threshold_fields_in_strip(cx: &mut VisualTestContext, case: &str) {
    draw(cx);
    let header = bounds(cx, "quota-threshold-editing-header");
    let parent = bounds(cx, "quota-threshold-fields");
    assert!(
        parent.top() - header.bottom() >= px(8.0),
        "[{case}] threshold strip must not stick to unit header: {header:?} vs {parent:?}"
    );
    let notify = bounds(cx, "quota-threshold-notify");
    let critical = bounds(cx, "quota-threshold-critical");
    let warning = bounds(cx, "quota-threshold-warning");

    for (name, field, label_selector, input_selector) in [
        (
            "notify",
            notify,
            "quota-threshold-notify-label",
            "quota-threshold-notify-input",
        ),
        (
            "critical",
            critical,
            "quota-threshold-critical-label",
            "quota-threshold-critical-input",
        ),
        (
            "warning",
            warning,
            "quota-threshold-warning-label",
            "quota-threshold-warning-input",
        ),
    ] {
        assert!(
            field.left() >= parent.left() - px(0.5) && field.right() <= parent.right() + px(0.5),
            "[{case}] {name} field must stay inside the strip: {field:?} vs {parent:?}"
        );
        // 窄窗口下不能把区间块挤到标签 / 输入框不可读，应退化为 2×2
        assert!(
            field.size.width >= px(76.0 - 0.5),
            "[{case}] {name} segment is too narrow to read: {field:?}"
        );
        let label = bounds(cx, label_selector);
        assert!(
            label.right() <= field.right() + px(0.5),
            "[{case}] {name} label overflows its field: {label:?} vs {field:?}"
        );
        let input = bounds(cx, input_selector);
        assert!(
            input.top() - label.bottom() >= px(4.0),
            "[{case}] {name} input must have vertical spacing below its label: {label:?} vs {input:?}"
        );
    }

    let above_footer = cx
        .debug_bounds("quota-threshold-scale")
        .filter(|scale| scale.top() >= parent.bottom())
        .inspect(|&scale| {
            assert!(
                scale.top() - parent.bottom() >= px(8.0),
                "[{case}] percentage scale must not stick to the threshold strip above: {parent:?} vs {scale:?}"
            );
        })
        .unwrap_or(parent);
    let hint = bounds(cx, "quota-threshold-hint");
    let save = bounds(cx, "quota-threshold-save");
    let cancel = bounds(cx, "quota-threshold-cancel");
    assert!(
        hint.top() - above_footer.bottom() >= px(8.0),
        "[{case}] hint text must not stick to the element above: {above_footer:?} vs {hint:?}"
    );
    assert!(
        save.top() - above_footer.bottom() >= px(8.0),
        "[{case}] save button must not stick to the element above: {above_footer:?} vs {save:?}"
    );
    assert!(
        save.size.height <= px(25.0) && cancel.size.height <= px(25.0),
        "[{case}] draft action buttons must stay compact: save={save:?}, cancel={cancel:?}"
    );

    // 阅读顺序按剩余额度从少到多：弹窗提醒 → 图标变红 → 图标变黄
    assert!(
        notify.top() == critical.top() && notify.right() <= critical.left(),
        "[{case}] notify must sit left of critical in the same row: {notify:?} vs {critical:?}"
    );
    let warning_after_critical = (warning.top() == critical.top()
        && critical.right() <= warning.left())
        || (warning.top() >= critical.bottom() && warning.left() == notify.left());
    assert!(
        warning_after_critical,
        "[{case}] warning must follow critical in the same row or start the next row: {critical:?} vs {warning:?}"
    );
    // 宽度足够容纳四段时必须保持单行
    if parent.size.width >= px(4.0 * 76.0 + 3.0 * 6.0) {
        assert_eq!(
            warning.top(),
            notify.top(),
            "[{case}] wide strip must keep all segments in one row: {parent:?}"
        );
    }
}

#[gpui::test]
fn quota_usage_inherited_start_increments_from_global(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (_harness, cx) = add_usage_window(cx, None, Some(5), &changes);

    click_selector(cx, "stepper-increment");
    assert_eq!(changes.borrow().as_slice(), &[Some(6)]);
}

#[gpui::test]
fn quota_usage_inherited_start_decrements_from_global(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (_harness, cx) = add_usage_window(cx, None, Some(5), &changes);

    click_selector(cx, "stepper-decrement");
    assert_eq!(changes.borrow().as_slice(), &[Some(4)]);
}

#[gpui::test]
fn quota_usage_explicit_zero_stays_off_until_increment(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (_harness, cx) = add_usage_window(cx, Some(0), Some(5), &changes);

    click_selector(cx, "stepper-decrement");
    assert!(
        changes.borrow().is_empty(),
        "decrement at 0 must not emit a change: {:?}",
        changes.borrow()
    );

    click_selector(cx, "stepper-increment");
    assert_eq!(changes.borrow().as_slice(), &[Some(1)]);
}

#[gpui::test]
fn quota_usage_follow_global_then_steps_from_new_global(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (harness, cx) = add_usage_window(cx, Some(6), Some(5), &changes);

    click_selector(cx, "quota-usage-follow-global");
    assert_eq!(changes.borrow().as_slice(), &[None]);

    harness.update(cx, |harness, cx| {
        harness.inherited = Some(20);
        cx.notify();
    });
    click_selector(cx, "stepper-increment");
    assert_eq!(changes.borrow().as_slice(), &[None, Some(25)]);
}

#[gpui::test]
fn quota_usage_row_stays_clickable_at_settings_min_width(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for locale in ["en", "zh-CN"] {
        rust_i18n::set_locale(locale);
        for selection in [None, Some(6_u8)] {
            let changes = Rc::new(RefCell::new(Vec::new()));
            let (_harness, cx) =
                add_usage_window_with_layout(cx, selection, Some(5), true, &changes);
            cx.simulate_resize(size(px(460.0), px(800.0)));
            draw(cx);

            let case = format!("{locale}/selection={selection:?}");
            let row = bounds(cx, "quota-usage-row");
            let increment = bounds(cx, "stepper-increment");
            let decrement = bounds(cx, "stepper-decrement");
            assert!(
                increment.right() <= row.right() + px(0.5)
                    && decrement.left() >= row.left() - px(0.5),
                "[{case}] stepper must stay inside the usage row at min width: row={row:?} decrement={decrement:?} increment={increment:?}"
            );
            assert!(
                increment.size.width > px(0.0) && increment.size.height > px(0.0),
                "[{case}] increment control must remain hittable: {increment:?}"
            );

            if selection.is_some() {
                let follow = bounds(cx, "quota-usage-follow-global");
                assert!(
                    follow.right() <= row.right() + px(0.5)
                        && follow.size.width > px(0.0)
                        && follow.size.height > px(0.0),
                    "[{case}] follow-global must stay inside the usage row: row={row:?} follow={follow:?}"
                );
            }

            click_selector(cx, "stepper-increment");
            let expected = if selection.is_some() {
                Some(7)
            } else {
                Some(6)
            };
            assert_eq!(
                changes.borrow().as_slice(),
                &[expected],
                "[{case}] increment at min width must still dispatch"
            );
        }
    }
    rust_i18n::set_locale("en");
}

#[gpui::test]
fn quota_usage_global_entry_has_no_follow_button(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (_harness, cx) = add_usage_window(cx, Some(5), None, &changes);

    draw(cx);
    assert!(
        cx.debug_bounds("quota-usage-follow-global").is_none(),
        "global entry must not render the follow-global action"
    );
}

#[gpui::test]
fn quota_usage_stepper_clamps_at_zero_and_hundred(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (harness, cx) = add_usage_window(cx, Some(0), None, &changes);

    click_selector(cx, "stepper-decrement");
    assert!(
        changes.borrow().is_empty(),
        "decrement at 0 must not emit a change: {:?}",
        changes.borrow()
    );

    harness.update(cx, |harness, cx| {
        harness.selection = Some(100);
        cx.notify();
    });
    click_selector(cx, "stepper-increment");
    assert!(
        changes.borrow().is_empty(),
        "increment at 100 must not emit a change: {:?}",
        changes.borrow()
    );

    click_selector(cx, "stepper-decrement");
    assert_eq!(changes.borrow().as_slice(), &[Some(95)]);
}

#[gpui::test]
fn threshold_edit_fields_fill_strip_in_global_section(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    for locale in ["en", "zh-CN"] {
        rust_i18n::set_locale(locale);
        for window_width in [600.0_f32, 460.0] {
            let (harness, cx) =
                add_threshold_window(cx, QuotaThresholdTarget::Global, false, &changes);
            cx.simulate_resize(size(px(window_width), px(800.0)));
            let view = harness_view(&harness, cx);
            for unit in QuotaThresholdUnit::ALL {
                let case = format!("global/{locale}/{window_width}px/{unit:?}");
                begin_draft(&view, cx, &QuotaThresholdTarget::Global, unit);
                assert_threshold_fields_in_strip(cx, &case);
            }
        }
    }
    rust_i18n::set_locale("en");
}

#[gpui::test]
fn threshold_edit_fields_fill_strip_in_provider_section(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let provider = ProviderId::BuiltIn(ProviderKind::Claude);
    for locale in ["en", "zh-CN"] {
        rust_i18n::set_locale(locale);
        for window_width in [600.0_f32, 460.0] {
            let target = QuotaThresholdTarget::Provider(provider.clone());
            let (harness, cx) = add_threshold_window(cx, target.clone(), true, &changes);
            cx.simulate_resize(size(px(window_width), px(800.0)));
            let view = harness_view(&harness, cx);
            for unit in QuotaThresholdUnit::ALL {
                let case = format!("provider/{locale}/{window_width}px/{unit:?}");
                begin_draft(&view, cx, &target, unit);
                assert_threshold_fields_in_strip(cx, &case);
            }
        }
    }
    rust_i18n::set_locale("en");
}

#[gpui::test]
fn threshold_global_save_via_real_input_chain(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (harness, cx) = add_threshold_window(cx, QuotaThresholdTarget::Global, false, &changes);
    cx.simulate_resize(size(px(600.0), px(800.0)));
    let view = harness_view(&harness, cx);
    begin_draft(
        &view,
        cx,
        &QuotaThresholdTarget::Global,
        QuotaThresholdUnit::Percentage,
    );
    set_draft_values(&view, cx, "40", "15", "10");

    let notify_field = bounds(cx, "quota-threshold-notify-input");
    // 点在输入框内边距上，走 render_input_box 的点击聚焦链路
    cx.simulate_click(
        point(notify_field.center().x, notify_field.bottom() - px(2.0)),
        Modifiers::none(),
    );
    // fc-ui 的全选按平台绑定：macOS 为 cmd-a，其余平台为 ctrl-a
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.simulate_input("5");
    draw(cx);

    let notify_input = view.read_with(cx, |view, _| {
        view.quota_threshold_draft
            .as_ref()
            .expect("draft must be open")
            .notify
            .clone()
    });
    assert_eq!(
        notify_input.read_with(cx, |input, _| input.content().to_string()),
        "5"
    );

    click_selector(cx, "quota-threshold-save");
    {
        let recorded = changes.borrow();
        assert_eq!(recorded.len(), 1, "expected exactly one SettingChange");
        match &recorded[0] {
            SettingChange::SetGlobalQuotaThresholds { unit, thresholds } => {
                assert_eq!(*unit, QuotaThresholdUnit::Percentage);
                assert_eq!(
                    *thresholds,
                    QuotaThresholds {
                        warning: 40.0,
                        critical: 15.0,
                        notify: 5.0,
                    }
                );
            }
            other => panic!("unexpected change: {other:?}"),
        }
    }
    assert!(
        view.read_with(cx, |view, _| view.quota_threshold_draft.is_none()),
        "draft must be cleared after a successful save"
    );
}

#[gpui::test]
fn threshold_provider_save_dispatches_provider_change(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let provider = ProviderId::BuiltIn(ProviderKind::Claude);
    let target = QuotaThresholdTarget::Provider(provider.clone());
    let (harness, cx) = add_threshold_window(cx, target.clone(), true, &changes);
    cx.simulate_resize(size(px(600.0), px(800.0)));
    let view = harness_view(&harness, cx);
    begin_draft(&view, cx, &target, QuotaThresholdUnit::Currency);
    set_draft_values(&view, cx, "40", "15", "5");

    click_selector(cx, "quota-threshold-save");
    {
        let recorded = changes.borrow();
        assert_eq!(recorded.len(), 1, "expected exactly one SettingChange");
        match &recorded[0] {
            SettingChange::SetProviderQuotaThresholds {
                provider_id,
                unit,
                thresholds,
            } => {
                assert_eq!(*provider_id, provider);
                assert_eq!(*unit, QuotaThresholdUnit::Currency);
                assert_eq!(
                    *thresholds,
                    Some(QuotaThresholds {
                        warning: 40.0,
                        critical: 15.0,
                        notify: 5.0,
                    })
                );
            }
            other => panic!("unexpected change: {other:?}"),
        }
    }
    assert!(
        view.read_with(cx, |view, _| view.quota_threshold_draft.is_none()),
        "draft must be cleared after a successful save"
    );
}

#[gpui::test]
fn threshold_cancel_discards_draft_without_change(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (harness, cx) = add_threshold_window(cx, QuotaThresholdTarget::Global, false, &changes);
    cx.simulate_resize(size(px(600.0), px(800.0)));
    let view = harness_view(&harness, cx);
    let saved_before = view.read_with(cx, |view, _| {
        view.state.borrow().session.settings.quota.percentage
    });

    begin_draft(
        &view,
        cx,
        &QuotaThresholdTarget::Global,
        QuotaThresholdUnit::Percentage,
    );
    set_draft_values(&view, cx, "40", "15", "5");
    click_selector(cx, "quota-threshold-cancel");

    assert!(
        changes.borrow().is_empty(),
        "cancel must not dispatch SettingChange: {:?}",
        changes.borrow()
    );
    assert!(
        view.read_with(cx, |view, _| view.quota_threshold_draft.is_none()),
        "draft must be cleared after cancel"
    );
    let saved_after = view.read_with(cx, |view, _| {
        view.state.borrow().session.settings.quota.percentage
    });
    assert_eq!(
        saved_before, saved_after,
        "saved settings must be unchanged"
    );
}

#[gpui::test]
fn threshold_invalid_order_keeps_draft_and_error(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (harness, cx) = add_threshold_window(cx, QuotaThresholdTarget::Global, false, &changes);
    cx.simulate_resize(size(px(600.0), px(800.0)));
    let view = harness_view(&harness, cx);
    begin_draft(
        &view,
        cx,
        &QuotaThresholdTarget::Global,
        QuotaThresholdUnit::Percentage,
    );
    set_draft_values(&view, cx, "50", "20", "25");

    click_selector(cx, "quota-threshold-save");
    assert!(
        changes.borrow().is_empty(),
        "invalid order must not dispatch SettingChange: {:?}",
        changes.borrow()
    );

    let (error, warning, critical, notify) = view.read_with(cx, |view, app| {
        let draft = view
            .quota_threshold_draft
            .as_ref()
            .expect("draft must remain after invalid save");
        (
            draft.error,
            draft.warning.read(app).content().to_string(),
            draft.critical.read(app).content().to_string(),
            draft.notify.read(app).content().to_string(),
        )
    });
    assert_eq!(error, Some(QuotaThresholdsError::InvalidOrder));
    assert_eq!(
        (warning.as_str(), critical.as_str(), notify.as_str()),
        ("50", "20", "25")
    );
}

#[gpui::test]
fn threshold_provider_inherited_collapses_strip_until_customize_clicked(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let provider = ProviderId::BuiltIn(ProviderKind::Claude);
    let target = QuotaThresholdTarget::Provider(provider);
    let (_harness, cx) = add_threshold_window(cx, target, true, &changes);
    cx.simulate_resize(size(px(600.0), px(800.0)));
    draw(cx);

    assert!(
        cx.debug_bounds("quota-threshold-compact-percentage")
            .is_some(),
        "provider threshold unit following global must render compact row"
    );
    assert!(
        cx.debug_bounds("quota-threshold-summary-percentage")
            .is_some(),
        "provider threshold unit following global must render inline threshold summary"
    );
    assert!(
        cx.debug_bounds("quota-threshold-scale").is_none(),
        "provider threshold unit following global must hide the full percentage scale bar"
    );

    click_selector(cx, "quota-threshold-customize-percentage");
    assert_threshold_fields_in_strip(cx, "provider/customize-click");
}

#[gpui::test]
fn threshold_global_collapses_strip_until_edit_clicked(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let changes = Rc::new(RefCell::new(Vec::new()));
    let (_harness, cx) = add_threshold_window(cx, QuotaThresholdTarget::Global, false, &changes);
    cx.simulate_resize(size(px(600.0), px(800.0)));
    draw(cx);

    assert!(
        cx.debug_bounds("quota-threshold-compact-percentage")
            .is_some(),
        "global threshold unit must render compact row before edit"
    );
    assert!(
        cx.debug_bounds("quota-threshold-summary-percentage")
            .is_some(),
        "global threshold unit must render inline threshold summary before edit"
    );
    assert!(
        cx.debug_bounds("quota-threshold-scale").is_none(),
        "global threshold unit must hide the full percentage scale bar before edit"
    );

    click_selector(cx, "quota-threshold-edit-percentage");
    assert_threshold_fields_in_strip(cx, "global/edit-click");
}

struct QuotaStyleRowHarness {
    current: QuotaCardStyle,
    selected: Rc<RefCell<Vec<QuotaCardStyle>>>,
}

impl Render for QuotaStyleRowHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let selected = self.selected.clone();
        let entity = cx.entity().clone();
        div()
            .size_full()
            .px(px(TAB_PADDING_X))
            .child(render_dark_card(&theme).child(render_quota_card_style_row(
                self.current,
                &theme,
                move |style, _window, cx| {
                    selected.borrow_mut().push(style);
                    entity.update(cx, |harness, cx| {
                        harness.current = style;
                        cx.notify();
                    });
                },
            )))
    }
}

/// 显示设置页 6 档「额度样式」分段控件在最小窗宽 (460px) 与默认窗宽 (600px) 下：
/// 标题与说明独占上方全宽，下方 6 档单行排布且不越出卡片边界，点击可派发对应样式。
#[gpui::test]
fn display_quota_card_style_row_fits_from_min_to_default_width(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    for locale in ["en", "zh-CN"] {
        rust_i18n::set_locale(locale);
        for width in [460.0_f32, 600.0] {
            let selected = Rc::new(RefCell::new(Vec::new()));
            let selected_ref = selected.clone();
            let (_harness, test_cx): (Entity<QuotaStyleRowHarness>, &mut VisualTestContext) = cx
                .add_window_view(move |_, _| QuotaStyleRowHarness {
                    current: QuotaCardStyle::Bar,
                    selected: selected_ref,
                });
            test_cx.simulate_resize(size(px(width), px(800.0)));
            draw(test_cx);

            let case = format!("{locale}/{width}px");
            let row = bounds(test_cx, "quota-card-style-row");
            let header = bounds(test_cx, "stacked-segmented-header");
            let control = bounds(test_cx, "stacked-segmented-control");
            assert!(
                f32::from(header.size.width) >= width - 75.0,
                "[{case}] stacked header should keep full width: header={header:?} row={row:?}"
            );
            assert!(
                control.right() <= row.right() + px(0.5) && control.left() >= row.left() - px(0.5),
                "[{case}] control exceeded row bounds: control={control:?} row={row:?}"
            );

            let first_pill = bounds(test_cx, "segmented-pill-0");
            for i in 0..6 {
                let pill = bounds(
                    test_cx,
                    match i {
                        0 => "segmented-pill-0",
                        1 => "segmented-pill-1",
                        2 => "segmented-pill-2",
                        3 => "segmented-pill-3",
                        4 => "segmented-pill-4",
                        _ => "segmented-pill-5",
                    },
                );
                assert!(
                    (f32::from(pill.origin.y) - f32::from(first_pill.origin.y)).abs() <= 0.5,
                    "[{case}] pill {i} wrapped unexpectedly: first={first_pill:?} pill={pill:?}"
                );
                assert!(
                    pill.right() <= row.right() - px(14.0) + px(0.5)
                        && pill.left() >= row.left() + px(14.0) - px(0.5),
                    "[{case}] pill {i} clipped outside row: pill={pill:?} row={row:?}"
                );
            }

            click_selector(test_cx, "segmented-pill-5");
            assert_eq!(
                selected.borrow().as_slice(),
                &[QuotaCardStyle::Compact],
                "[{case}] clicking Compact pill must select Compact"
            );
        }
    }
    rust_i18n::set_locale("en");
}

struct UsageResetsOnlyHarness {
    style: QuotaCardStyle,
}

impl Render for UsageResetsOnlyHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let usage = SettingsProviderUsageViewState::Quotas {
            quotas: Vec::new(),
            resets: Some(RateLimitResetSectionView {
                rows: vec![RateLimitResetRowView {
                    reset_type: "Full reset".to_string(),
                    granted_at: "2026-11-22 10:00".to_string(),
                    expires_at: "2026-11-29 10:00 (7 Days)".to_string(),
                    expires_on: "11/29 10:00".to_string(),
                    expires_in: Some("7 Days".to_string()),
                    expiry_urgency: ResetExpiryUrgency::Safe,
                }],
                summary: None,
            }),
        };
        div().size_full().child(
            div()
                .w(px(390.0))
                .debug_selector(|| "usage-section-under-test".to_string())
                .child(render_usage_section(
                    &usage,
                    &theme,
                    QuotaDisplayMode::Remaining,
                    self.style,
                )),
        )
    }
}

/// 当 Provider 仅返回限流重置明细而 `quotas` 为空时，合并卡样式不能渲染空白配额卡片容器，
/// 整体高度应与 Bar 样式一致。
#[gpui::test]
fn provider_usage_resets_only_renders_no_empty_quota_card(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    let measure = |cx: &mut TestAppContext, style: QuotaCardStyle| -> f32 {
        let (_harness, test_cx): (Entity<UsageResetsOnlyHarness>, &mut VisualTestContext) =
            cx.add_window_view(move |_, _| UsageResetsOnlyHarness { style });
        draw(test_cx);
        f32::from(bounds(test_cx, "usage-section-under-test").size.height)
    };

    let bar_h = measure(cx, QuotaCardStyle::Bar);
    for style in [
        QuotaCardStyle::Compact,
        QuotaCardStyle::Cozy,
        QuotaCardStyle::TwoLine,
        QuotaCardStyle::Mini,
    ] {
        let h = measure(cx, style);
        assert!(
            (h - bar_h).abs() <= 0.5,
            "{style:?} rendered extra empty card height {h} vs Bar {bar_h}"
        );
    }
}
