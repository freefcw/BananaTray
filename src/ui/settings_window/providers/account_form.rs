use super::shared::{
    render_input_field, render_settings_card, render_textarea_field, FormFieldSpec,
};
use super::SettingsView;
use crate::application::{AccountError, AccountFormViewState, AccountSubmission, AppAction};
use crate::models::{AuthMethod, AuthSource, ProviderId, ProviderKind};
use crate::runtime;
use crate::theme::Theme;
use crate::ui::widgets::{render_action_button, ButtonSize, ButtonVariant};
use fc_ui::components::input_state::{InputState, InputType};
use fc_ui::components::textarea_state::TextareaState;
use gpui::{
    div, px, relative, AppContext, Context, Div, Entity, Focusable, FontWeight, InteractiveElement,
    ParentElement, StatefulInteractiveElement, Styled, Window,
};
use rust_i18n::t;

pub(in crate::ui::settings_window) struct AccountFormInputs {
    kind: ProviderKind,
    id: Option<ProviderId>,
    label: Entity<InputState>,
    oauth_import: Entity<TextareaState>,
    token: Entity<InputState>,
}

#[derive(Default)]
struct AccountFormErrors {
    label: Option<String>,
    oauth_import: Option<String>,
    token: Option<String>,
    banner: Option<String>,
}

pub(super) fn auth_method_label(method: AuthMethod) -> String {
    match method {
        AuthMethod::OAuth => t!("provider.accounts.oauth").to_string(),
        AuthMethod::Key => t!("provider.accounts.api_key").to_string(),
    }
}

fn resolve_account_method(form: &AccountFormViewState) -> AuthMethod {
    // 当前所有支持多账号的 Provider 均只声明单一额外授权方式；
    // 若未来有 Provider 同时声明多种方式，这里需补授权方式切换控件。
    form.source
        .as_ref()
        .map(AuthSource::method)
        .or_else(|| form.methods.first().copied())
        .unwrap_or(AuthMethod::OAuth)
}

fn route_account_errors(error: Option<AccountError>, method: AuthMethod) -> AccountFormErrors {
    let Some(error) = error else {
        return AccountFormErrors::default();
    };
    let message = t!(error.message_key()).to_string();
    let mut routed = AccountFormErrors::default();
    match error {
        AccountError::Invalid => routed.label = Some(message),
        AccountError::OAuthImport | AccountError::OAuthProviderMismatch
            if method == AuthMethod::OAuth =>
        {
            routed.oauth_import = Some(message);
        }
        AccountError::Token if method == AuthMethod::Key => routed.token = Some(message),
        _ => routed.banner = Some(message),
    }
    routed
}

fn render_form_header(title: String, provider_name: String, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text.primary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text.muted)
                .child(provider_name),
        )
}

fn render_oauth_waiting_card(
    auth_url: Option<&str>,
    entity: Entity<SettingsView>,
    theme: &Theme,
) -> Div {
    let mut actions = div().flex().justify_end().gap(px(8.0)).flex_wrap();
    if let Some(url) = auth_url.map(ToOwned::to_owned) {
        let copy_entity = entity.clone();
        actions = actions.child(
            render_action_button(
                &t!("provider.accounts.oauth_copy_link"),
                None,
                ButtonVariant::Outlined,
                ButtonSize::Compact,
                theme,
                move |_, _, cx| {
                    let url = url.clone();
                    copy_entity.update(cx, |view, cx| {
                        runtime::dispatch_in_context(
                            &view.state,
                            AppAction::CopyToClipboard(url),
                            cx,
                        );
                    })
                },
            )
            .debug_selector(|| "oauth-copy-link".to_string()),
        );
    }
    actions = actions.child(render_action_button(
        &t!("common.cancel"),
        None,
        ButtonVariant::Subtle,
        ButtonSize::Compact,
        theme,
        move |_, _, cx| {
            entity.update(cx, |view, cx| {
                runtime::dispatch_in_context(&view.state, AppAction::CancelOAuthLogin, cx);
            })
        },
    ));

    render_settings_card(theme)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text.primary)
                .child(t!("provider.accounts.oauth_waiting").to_string()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .line_height(relative(1.4))
                .text_color(theme.text.muted)
                .child(t!("provider.accounts.oauth_waiting_hint").to_string()),
        )
        .child(actions)
}

fn render_oauth_browser_card(editing: bool, entity: Entity<SettingsView>, theme: &Theme) -> Div {
    let description = if editing {
        t!("provider.accounts.oauth_edit_help").to_string()
    } else {
        t!("provider.accounts.oauth_help").to_string()
    };
    let button_label = if editing {
        t!("provider.accounts.oauth_reauth").to_string()
    } else {
        t!("provider.accounts.oauth_sign_in").to_string()
    };
    let button_variant = if editing {
        ButtonVariant::Outlined
    } else {
        ButtonVariant::Primary
    };

    render_settings_card(theme)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text.primary)
                .child(t!("provider.accounts.oauth").to_string()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .line_height(relative(1.4))
                .text_color(theme.text.muted)
                .child(description),
        )
        .child(div().flex().child(render_action_button(
            &button_label,
            None,
            button_variant,
            ButtonSize::Compact,
            theme,
            move |_, _, cx| {
                entity.update(cx, |view, cx| {
                    let label = view
                        .account_inputs
                        .as_ref()
                        .map(|inputs| inputs.label.read(cx).content().trim().to_owned())
                        .unwrap_or_default();
                    runtime::dispatch_in_context(
                        &view.state,
                        AppAction::StartOAuthLogin { label },
                        cx,
                    );
                })
            },
        )))
}

fn render_form_actions(
    form: &AccountFormViewState,
    method: AuthMethod,
    entity: Entity<SettingsView>,
    theme: &Theme,
) -> Div {
    let cancel = entity.clone();
    let stored_source = form.source.clone();
    let submit_label = match (method, form.id.is_some()) {
        (_, true) => t!("provider.accounts.save").to_string(),
        (AuthMethod::OAuth, false) => t!("provider.accounts.cpa_import_save").to_string(),
        (AuthMethod::Key, false) => t!("provider.accounts.save_refresh").to_string(),
    };
    let submit_variant = if method == AuthMethod::OAuth && form.id.is_none() {
        ButtonVariant::Outlined
    } else {
        ButtonVariant::Primary
    };

    div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .flex_wrap()
        .child(render_action_button(
            &t!("common.cancel"),
            None,
            ButtonVariant::Subtle,
            ButtonSize::Compact,
            theme,
            move |_, _, cx| {
                cancel.update(cx, |view, cx| {
                    view.account_inputs = None;
                    runtime::dispatch_in_context(&view.state, AppAction::CancelAccountForm, cx);
                })
            },
        ))
        .child(render_action_button(
            &submit_label,
            None,
            submit_variant,
            ButtonSize::Compact,
            theme,
            move |_, _, cx| {
                entity.update(cx, |view, cx| {
                    let Some(inputs) = &view.account_inputs else {
                        return;
                    };
                    let source = stored_source.clone().unwrap_or(match method {
                        AuthMethod::OAuth => AuthSource::OAuth,
                        AuthMethod::Key => AuthSource::Key,
                    });
                    let token = if source == AuthSource::Key {
                        let value = inputs.token.read(cx).content().trim();
                        (!value.is_empty()).then(|| value.to_owned())
                    } else {
                        None
                    };
                    let oauth_import = if source == AuthSource::OAuth {
                        let value = inputs.oauth_import.read(cx).content().trim();
                        (!value.is_empty()).then(|| value.to_owned())
                    } else {
                        None
                    };
                    let submission = AccountSubmission {
                        label: inputs.label.read(cx).content().trim().to_owned(),
                        source,
                        token,
                        oauth_import,
                    };
                    runtime::dispatch_in_context(
                        &view.state,
                        AppAction::SubmitAccount(submission),
                        cx,
                    );
                })
            },
        ))
}

impl SettingsView {
    fn ensure_account_inputs(
        &mut self,
        form: &AccountFormViewState,
        cx: &mut Context<Self>,
    ) -> &AccountFormInputs {
        if !self
            .account_inputs
            .as_ref()
            .is_some_and(|inputs| inputs.kind == form.kind && inputs.id == form.id)
        {
            self.account_inputs = Some(AccountFormInputs {
                kind: form.kind,
                id: form.id.clone(),
                label: cx.new(|cx| {
                    InputState::new(cx)
                        .value(form.label.clone())
                        .trim_on_blur(false)
                }),
                oauth_import: cx.new(|cx| {
                    TextareaState::new(cx)
                        .placeholder(t!("provider.accounts.cpa_import_placeholder").to_string())
                }),
                token: cx.new(|cx| {
                    InputState::new(cx)
                        .input_type(InputType::Password)
                        .trim_on_blur(false)
                }),
            });
        }
        self.account_inputs.as_ref().expect("account form inputs")
    }

    pub(in crate::ui::settings_window) fn render_account_form(
        &mut self,
        form: &AccountFormViewState,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let inputs = self.ensure_account_inputs(form, cx);
        let label_input = inputs.label.clone();
        let oauth_import_input = inputs.oauth_import.clone();
        let token_input = inputs.token.clone();
        let entity = cx.entity().clone();

        let title = if form.id.is_some() {
            t!("provider.accounts.edit").to_string()
        } else {
            t!("provider.accounts.add").to_string()
        };
        let mut inner = div()
            .flex()
            .flex_col()
            .p(px(24.0))
            .gap(px(16.0))
            .child(render_form_header(title, form.provider_name.clone(), theme));

        if form.saving {
            inner = inner.child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text.muted)
                    .child(t!("provider.accounts.saving").to_string()),
            );
        } else if form.oauth_login_waiting {
            inner = inner.child(render_oauth_waiting_card(
                form.oauth_login_url.as_deref(),
                entity,
                theme,
            ));
        } else {
            let method = resolve_account_method(form);
            let errors = route_account_errors(form.error, method);
            let editing = form.id.is_some();

            let name_hint = if method == AuthMethod::OAuth && !editing {
                Some(t!("provider.accounts.oauth_name_hint").to_string())
            } else {
                None
            };
            inner = inner.child(render_input_field(
                FormFieldSpec {
                    label: &t!("provider.accounts.name"),
                    hint: name_hint.as_deref(),
                    is_focused: label_input.read(cx).focus_handle(cx).is_focused(window),
                    margin_top: px(0.0),
                    error: errors.label,
                },
                &label_input,
                theme,
                window,
                cx,
            ));

            match method {
                AuthMethod::OAuth => {
                    let cpa_hint = if editing {
                        t!("provider.accounts.cpa_import_replace_help").to_string()
                    } else {
                        t!("provider.accounts.cpa_import_help").to_string()
                    };
                    inner = inner
                        .child(render_oauth_browser_card(editing, entity.clone(), theme))
                        .child(render_textarea_field(
                            FormFieldSpec {
                                label: &t!("provider.accounts.cpa_import"),
                                hint: Some(&cpa_hint),
                                is_focused: oauth_import_input
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window),
                                margin_top: px(0.0),
                                error: errors.oauth_import,
                            },
                            &oauth_import_input,
                            theme,
                            window,
                            cx,
                        ));
                }
                AuthMethod::Key => {
                    inner = inner.child(render_input_field(
                        FormFieldSpec {
                            label: &t!("provider.accounts.api_key"),
                            hint: form
                                .has_token
                                .then(|| t!("provider.accounts.key_configured"))
                                .as_deref(),
                            is_focused: token_input.read(cx).focus_handle(cx).is_focused(window),
                            margin_top: px(0.0),
                            error: errors.token,
                        },
                        &token_input,
                        theme,
                        window,
                        cx,
                    ));
                }
            }

            if let Some(message) = errors.banner {
                inner = inner.child(
                    div()
                        .text_size(px(12.0))
                        .line_height(relative(1.4))
                        .text_color(theme.status.error)
                        .child(message),
                );
            }
            inner = inner.child(render_form_actions(form, method, entity, theme));
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .id("provider-account-form-scroll")
                    .h_full()
                    .overflow_y_scroll()
                    .child(inner),
            )
    }
}
