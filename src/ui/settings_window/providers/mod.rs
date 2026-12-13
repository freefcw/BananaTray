mod account_form;
mod detail;
pub(super) use account_form::AccountFormInputs;
mod newapi_form;
mod picker;
mod script_provider_form;
pub(in crate::ui::settings_window) mod shared;
mod sidebar;
pub(crate) mod token_input_panel;

#[cfg(all(test, feature = "ui-tests"))]
pub(super) use detail::render_usage_section;

use super::SettingsView;
use crate::application::{settings_providers_tab_view_state, SettingsProviderRightPaneViewState};
use crate::theme::Theme;
use gpui::{div, px, Context, Div, ParentElement, Styled, Window};
use script_provider_form::ScriptProviderFormView;

impl SettingsView {
    // ========================================================================
    // Providers tab (双栏布局：sidebar + detail)
    // ========================================================================

    pub(in crate::ui::settings_window) fn render_providers_tab(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view_state = {
            let state = self.state.borrow();
            settings_providers_tab_view_state(&state.session)
        };

        // 竖线分隔符：上下各留 20px 断开
        let divider = div()
            .flex_none()
            .w(px(1.0))
            .py(px(20.0))
            .child(div().w_full().h_full().bg(theme.border.subtle));

        if !matches!(
            view_state.right_pane,
            SettingsProviderRightPaneViewState::AccountForm(_)
        ) {
            self.account_inputs = None;
        }
        let right_panel = match &view_state.right_pane {
            SettingsProviderRightPaneViewState::NewApiForm {
                identity,
                edit_data,
            } => self.render_newapi_form(
                identity.clone(),
                edit_data.is_some(),
                edit_data.as_ref(),
                theme,
                window,
                cx,
            ),
            SettingsProviderRightPaneViewState::ScriptProviderForm {
                identity,
                edit_data,
                testing,
                test_result,
            } => self.render_script_provider_form(
                ScriptProviderFormView {
                    identity: identity.clone(),
                    edit_data: edit_data.as_ref(),
                    test_result: test_result.as_ref(),
                    is_testing: *testing,
                },
                theme,
                window,
                cx,
            ),
            SettingsProviderRightPaneViewState::ProviderPicker => {
                self.render_provider_picker(&view_state, theme, cx)
            }
            SettingsProviderRightPaneViewState::AccountForm(form) => {
                self.render_account_form(form, theme, window, cx)
            }
            SettingsProviderRightPaneViewState::Detail => {
                self.render_provider_detail_panel(&view_state.detail, theme, window, cx)
            }
        };

        if !matches!(
            view_state.right_pane,
            SettingsProviderRightPaneViewState::Detail
        ) {
            self.clear_quota_threshold_draft();
        }

        div()
            .flex()
            .h_full()
            .overflow_hidden()
            .child(self.render_provider_sidebar(&view_state.items, theme, cx))
            .child(divider)
            .child(right_panel)
    }
}
