mod actions;
mod header;
mod history;
mod info;
mod quota_visibility;
mod settings_section;
mod usage;

#[cfg(all(test, feature = "ui-tests"))]
pub(in crate::ui::settings_window) use usage::render_usage_section;

use super::super::SettingsView;
use crate::application::{AppAction, ProviderDetailTab, SettingsProviderDetailViewState};
use crate::models::ProviderId;
use crate::runtime::AppState;
use crate::theme::Theme;
use gpui::{
    div, px, Context, Div, Entity, InteractiveElement, MouseButton, MouseDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, Window,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct DetailActionDispatcher {
    state: Rc<RefCell<AppState>>,
    view_entity: Entity<SettingsView>,
}

impl DetailActionDispatcher {
    fn new(state: Rc<RefCell<AppState>>, view_entity: Entity<SettingsView>) -> Self {
        Self { state, view_entity }
    }

    pub(super) fn dispatch(&self, action: AppAction, window: &mut Window, cx: &mut gpui::App) {
        crate::bootstrap::dispatch_in_window(&self.state, action, window, cx);
    }

    pub(super) fn clear_drafts(&self, cx: &mut gpui::App) {
        self.view_entity.update(cx, |view, _| {
            view.clear_token_input();
            view.clear_quota_threshold_draft();
        });
    }

    pub(super) fn dispatch_after_clearing_drafts(
        &self,
        action: AppAction,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.clear_drafts(cx);
        self.dispatch(action, window, cx);
    }

    pub(super) fn interactive_action(
        &self,
        action: impl Fn() -> AppAction + 'static,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        let dispatcher = self.clone();
        move |_, window, cx| {
            dispatcher.dispatch(action(), window, cx);
        }
    }

    pub(super) fn interactive_cleanup_action(
        &self,
        action: impl Fn() -> AppAction + 'static,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        let dispatcher = self.clone();
        move |_, window, cx| {
            dispatcher.dispatch_after_clearing_drafts(action(), window, cx);
        }
    }
}

impl SettingsView {
    pub(in crate::ui::settings_window) fn render_provider_detail_panel(
        &mut self,
        detail: &SettingsProviderDetailViewState,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let dispatcher = DetailActionDispatcher::new(self.state.clone(), cx.entity().clone());
        let mut content = div()
            .flex_col()
            .px(px(24.0))
            .pt(px(20.0))
            .pb(px(40.0))
            .child(header::render_header(detail, &dispatcher, theme));

        if !detail.can_refresh || detail.detail_tab == ProviderDetailTab::Settings {
            content = content.child(settings_section::render_settings_section(
                self,
                detail,
                &dispatcher,
                theme,
                window,
                cx,
            ));
        } else {
            content = content
                .child(usage::render_usage_section(
                    &detail.usage,
                    theme,
                    detail.quota_display_mode,
                    detail.quota_card_style,
                ))
                .child(history::render_history_section(detail, &dispatcher, theme));
        }

        render_detail_scroll(content, detail.detail_tab)
    }
}

fn render_detail_scroll(content: Div, tab: ProviderDetailTab) -> Div {
    // GPUI 按 ElementId 持久化 scroll_offset；子页签共用同一 id 只会按新内容高度 clamp，不会回顶。
    let tab_key = match tab {
        ProviderDetailTab::Settings => 0_usize,
        ProviderDetailTab::UsageHistory => 1,
    };
    div().flex_col().flex_1().h_full().overflow_hidden().child(
        div()
            .id(("provider-detail-scroll", tab_key))
            .flex_col()
            .h_full()
            .overflow_y_scroll()
            .child(content),
    )
}

fn icon_button(
    id: Option<&'static str>,
    icon: &'static str,
    size: f32,
    theme: &Theme,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    if let Some(id) = id {
        return div().child(
            div()
                .id(id)
                .w(px(28.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .bg(theme.bg.subtle)
                .cursor_pointer()
                .hover(|s| s.opacity(0.8))
                .child(crate::ui::widgets::render_svg_icon(
                    icon,
                    px(size),
                    theme.text.muted,
                ))
                .on_mouse_down(MouseButton::Left, on_click),
        );
    }

    div()
        .w(px(28.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .bg(theme.bg.subtle)
        .cursor_pointer()
        .hover(|s| s.opacity(0.8))
        .child(crate::ui::widgets::render_svg_icon(
            icon,
            px(size),
            theme.text.muted,
        ))
        .on_mouse_down(MouseButton::Left, on_click)
}

fn provider_id_for_action(id: &ProviderId) -> ProviderId {
    id.clone()
}
