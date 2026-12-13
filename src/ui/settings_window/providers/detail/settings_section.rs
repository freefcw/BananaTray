use super::actions::{render_editable_provider_actions, EditableProviderActions};
use super::quota_visibility;
use super::DetailActionDispatcher;
use crate::application::{
    AppAction, SettingChange, SettingsProviderAccountItem, SettingsProviderDetailViewState,
    SettingsProviderUsageViewState,
};
use crate::models::{ProviderCapability, QuotaThresholdTarget, SettingsCapability};
use crate::theme::Theme;
use crate::ui::settings_window::providers::shared::{
    render_settings_card, render_settings_card_header, render_settings_card_title,
};
use crate::ui::settings_window::SettingsView;
use crate::ui::widgets::render_svg_icon;
use gpui::{
    div, hsla, px, relative, Context, Div, FontWeight, ParentElement, Styled, TextAlign, Window,
};
use rust_i18n::t;

pub(super) fn render_settings_section(
    view: &mut SettingsView,
    detail: &SettingsProviderDetailViewState,
    dispatcher: &DetailActionDispatcher,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Div {
    let mut section = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .mt(px(16.0))
        .pb(px(20.0));

    if !detail.account_methods.is_empty()
        || detail.id.is_account()
        || detail
            .accounts
            .iter()
            .any(|account| account.id.is_account())
    {
        section = section.child(render_accounts_card(detail, dispatcher, theme));
    }

    section = match detail.settings_capability.clone() {
        SettingsCapability::TokenInput(capability) => {
            section.child(super::super::token_input_panel::render_token_input_panel(
                &detail.id,
                capability,
                &detail.token_input,
                view,
                theme,
                cx,
            ))
        }
        SettingsCapability::NewApiEditable { base_url } => {
            section.child(render_editable_provider_actions(
                EditableProviderActions::newapi(detail.id.clone(), base_url),
                detail.confirming_delete_newapi,
                dispatcher,
                theme,
            ))
        }
        SettingsCapability::ScriptEditable { interpreter } => {
            section.child(render_editable_provider_actions(
                EditableProviderActions::script_provider(detail.id.clone(), interpreter),
                detail.confirming_delete_script_provider,
                dispatcher,
                theme,
            ))
        }
        SettingsCapability::None => {
            if !detail.can_refresh && !detail.show_quota_thresholds {
                let placeholder =
                    placeholder_for_provider_capability(detail.provider_capability, &detail.usage);
                section.child(render_info_placeholder_card(
                    placeholder.title,
                    placeholder.description,
                    theme,
                ))
            } else {
                section
            }
        }
    };

    if detail.show_quota_visibility {
        section = section.child(quota_visibility::render_quota_visibility_section(
            detail.id.clone(),
            &detail.quota_visibility,
            dispatcher,
            theme,
        ));
        section = section.child(render_quota_card_style_card(detail, dispatcher, theme));
    }

    if detail.can_refresh || detail.show_quota_thresholds {
        section = section.child(render_rules_card(
            view, detail, dispatcher, theme, window, cx,
        ));
    }

    section
}

fn render_accounts_card(
    detail: &SettingsProviderDetailViewState,
    dispatcher: &DetailActionDispatcher,
    theme: &Theme,
) -> Div {
    use crate::ui::widgets::{render_action_button, ButtonSize, ButtonVariant};

    let mut top = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .flex_wrap()
        .child(render_settings_card_title(
            &t!("provider.accounts.title"),
            theme,
        ));
    if !detail.account_methods.is_empty() && !detail.account_write_pending {
        let kind = detail.id.kind();
        top = top.child(render_action_button(
            &t!("provider.accounts.add"),
            None,
            ButtonVariant::Subtle,
            ButtonSize::Compact,
            theme,
            dispatcher.interactive_cleanup_action(move || AppAction::BeginAddAccount(kind)),
        ));
    } else if detail.account_write_pending && !detail.deleting_account {
        top = top.child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text.muted)
                .child(t!("provider.accounts.saving").to_string()),
        );
    }

    let mut card = render_settings_card(theme).child(top);
    for account in &detail.accounts {
        card = card.child(render_account_row(account, detail, dispatcher, theme));
    }
    if detail.id.is_account() {
        card = card.child(render_account_delete_section(detail, dispatcher, theme));
    }
    card
}

fn render_account_row(
    account: &SettingsProviderAccountItem,
    detail: &SettingsProviderDetailViewState,
    dispatcher: &DetailActionDispatcher,
    theme: &Theme,
) -> Div {
    use super::super::account_form::auth_method_label;
    use crate::ui::widgets::{render_action_button, ButtonSize, ButtonVariant};

    let is_selected = account.id == detail.id;
    let source = account
        .method
        .map(auth_method_label)
        .unwrap_or_else(|| t!("provider.accounts.default_source").to_string());
    let status = if !account.in_sidebar {
        t!("provider.accounts.status_hidden")
    } else if account.enabled {
        t!("provider.accounts.status_enabled")
    } else {
        t!("provider.accounts.status_disabled")
    };

    let mut row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .flex_wrap()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text.primary)
                        .child(account.label.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text.muted)
                        .child(format!("{source} · {status}")),
                ),
        );

    let id = account.id.clone();
    if !account.in_sidebar {
        row = row.child(render_action_button(
            &t!("provider.accounts.restore"),
            None,
            ButtonVariant::Subtle,
            ButtonSize::Compact,
            theme,
            dispatcher
                .interactive_cleanup_action(move || AppAction::AddProviderToSidebar(id.clone())),
        ));
    } else if !is_selected {
        row = row.child(render_action_button(
            &t!("provider.accounts.open"),
            None,
            ButtonVariant::Subtle,
            ButtonSize::Compact,
            theme,
            dispatcher
                .interactive_cleanup_action(move || AppAction::SelectSettingsProvider(id.clone())),
        ));
    } else if account.id.is_account() && !detail.account_write_pending {
        row = row.child(render_action_button(
            &t!("provider.accounts.edit"),
            None,
            ButtonVariant::Subtle,
            ButtonSize::Compact,
            theme,
            dispatcher.interactive_cleanup_action(move || AppAction::BeginEditAccount(id.clone())),
        ));
    }
    row
}

fn render_account_delete_section(
    detail: &SettingsProviderDetailViewState,
    dispatcher: &DetailActionDispatcher,
    theme: &Theme,
) -> Div {
    use crate::ui::widgets::{render_action_button, ButtonSize, ButtonVariant};

    let id = detail.id.clone();
    let mut container = div().flex().flex_col().gap(px(8.0));
    if detail.deleting_account {
        container = container.child(
            div()
                .text_size(px(12.5))
                .text_color(theme.text.muted)
                .child(t!("provider.accounts.deleting").to_string()),
        );
    } else if detail.confirming_delete_account {
        container = container
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(relative(1.4))
                    .text_color(theme.text.muted)
                    .child(
                        t!(
                            "provider.accounts.delete_confirm",
                            name = detail.display_name.as_str()
                        )
                        .to_string(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .flex_wrap()
                    .child(render_action_button(
                        &t!("common.cancel"),
                        None,
                        ButtonVariant::Subtle,
                        ButtonSize::Compact,
                        theme,
                        dispatcher.interactive_action(|| AppAction::CancelDeleteAccount),
                    ))
                    .child(render_action_button(
                        &t!("provider.accounts.delete"),
                        None,
                        ButtonVariant::Danger,
                        ButtonSize::Compact,
                        theme,
                        dispatcher.interactive_cleanup_action(move || {
                            AppAction::ConfirmDeleteAccount(id.clone())
                        }),
                    )),
            );
    } else if !detail.account_write_pending {
        container = container.child(
            div().child(render_action_button(
                &t!("provider.accounts.delete"),
                None,
                ButtonVariant::Subtle,
                ButtonSize::Compact,
                theme,
                dispatcher
                    .interactive_cleanup_action(move || AppAction::BeginDeleteAccount(id.clone())),
            )),
        );
    }

    if let Some(error) = detail.account_delete_error {
        container = container.child(
            div()
                .text_size(px(12.0))
                .line_height(relative(1.4))
                .text_color(theme.status.error)
                .child(t!(error.message_key()).to_string()),
        );
    }
    container
}

/// 合并「用量提醒步长」与「额度状态与提醒阈值」为单张规则卡片，
/// 统一承载当前 Provider 对全局提醒与状态变色规则的按需覆盖。
fn render_rules_card(
    view: &mut SettingsView,
    detail: &SettingsProviderDetailViewState,
    dispatcher: &DetailActionDispatcher,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Div {
    let header = render_settings_card_header(
        "src/icons/status.svg",
        t!("provider.rules.title").to_string(),
        None,
        t!("provider.rules.desc").to_string(),
        theme,
    );
    let mut card = render_settings_card(theme).child(header);

    if detail.can_refresh {
        let select_dispatcher = dispatcher.clone();
        let provider_id = detail.id.clone();
        card = card.child(
            crate::ui::settings_window::quota_usage::render_provider_quota_usage_row(
                detail.quota_usage_step_pct,
                detail.global_quota_usage_step_pct,
                theme,
                move |step, window, cx| {
                    select_dispatcher.dispatch(
                        AppAction::UpdateSetting(SettingChange::SetProviderQuotaUsageStep {
                            provider_id: provider_id.clone(),
                            step_pct: step,
                        }),
                        window,
                        cx,
                    );
                },
            ),
        );
    }

    if detail.show_quota_thresholds {
        let target = QuotaThresholdTarget::Provider(detail.id.clone());
        let on_change: std::rc::Rc<
            crate::ui::settings_window::quota_thresholds::QuotaThresholdChange,
        > = {
            let dispatcher = dispatcher.clone();
            std::rc::Rc::new(
                move |change: SettingChange, window: &mut Window, cx: &mut gpui::App| {
                    dispatcher.dispatch(AppAction::UpdateSetting(change), window, cx);
                },
            )
        };
        card = crate::ui::settings_window::quota_thresholds::append_provider_threshold_units(
            card,
            view,
            &target,
            &detail.quota_thresholds,
            theme,
            window,
            cx,
            &on_change,
        );
    }

    card
}

/// 「额度样式」覆盖卡：缺省跟随全局（下拉首项带出当前全局样式），
/// 可单独设为线条 / 圆圈 / 小卡 / 双行 / 宽松 / 紧凑。
fn render_quota_card_style_card(
    detail: &SettingsProviderDetailViewState,
    dispatcher: &DetailActionDispatcher,
    theme: &Theme,
) -> Div {
    use crate::models::QuotaCardStyle as S;
    use crate::ui::settings_window::components::quota_card_style_label as style_label;

    let header = render_settings_card_header(
        "src/icons/usage.svg",
        t!("provider.quota_card_style.title").to_string(),
        None,
        t!("provider.quota_card_style.desc").to_string(),
        theme,
    );

    let inherit_label = t!(
        "provider.quota_card_style.inherit",
        style = style_label(detail.global_quota_card_style)
    )
    .to_string();
    let mut options: Vec<(String, Option<S>)> = vec![(inherit_label.clone(), None)];
    for style in [S::Bar, S::Ring, S::Mini, S::TwoLine, S::Cozy, S::Compact] {
        options.push((style_label(style), Some(style)));
    }

    // 触发按钮文案就是当前生效态：无覆盖显示「跟随全局（全局样式名）」。
    let current_label = detail
        .quota_card_style_override
        .map(style_label)
        .unwrap_or(inherit_label);

    let provider_id = detail.id.clone();
    let toggle = dispatcher.clone();
    let select = dispatcher.clone();
    let control = crate::ui::widgets::render_options_dropdown(
        current_label,
        crate::ui::widgets::OptionsMenu {
            open: detail.quota_card_style_dropdown_open,
            compact: false,
        },
        options,
        &detail.quota_card_style_override,
        theme,
        move |_, window, cx| {
            toggle.dispatch(AppAction::ToggleProviderQuotaCardStyleDropdown, window, cx);
        },
        move |style, window, cx| {
            select.dispatch(
                AppAction::UpdateSetting(SettingChange::SetProviderQuotaCardStyle {
                    provider_id: provider_id.clone(),
                    style,
                }),
                window,
                cx,
            );
        },
    );

    render_settings_card(theme).child(header).child(
        div()
            .pt(px(14.0))
            .border_t_1()
            .border_color(theme.border.subtle)
            .child(control),
    )
}

struct PlaceholderText {
    title: String,
    description: String,
}

fn placeholder_for_provider_capability(
    capability: ProviderCapability,
    usage: &SettingsProviderUsageViewState,
) -> PlaceholderText {
    let usage_note = match usage {
        SettingsProviderUsageViewState::Empty { message } => Some(message.as_str()),
        _ => None,
    };
    match capability {
        ProviderCapability::Informational => PlaceholderText {
            title: t!("provider.informational.title").to_string(),
            description: usage_note
                .map(str::to_string)
                .unwrap_or_else(|| t!("provider.informational.desc").to_string()),
        },
        ProviderCapability::Placeholder | ProviderCapability::Monitorable => PlaceholderText {
            title: t!("provider.placeholder.title").to_string(),
            description: usage_note
                .map(str::to_string)
                .unwrap_or_else(|| t!("provider.placeholder.desc").to_string()),
        },
    }
}

fn render_info_placeholder_card(title: String, description: String, theme: &Theme) -> Div {
    let muted_color = hsla(0.0, 0.0, 0.45, 0.5);

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .py(px(32.0))
        .px(px(20.0))
        .rounded(px(12.0))
        .bg(theme.bg.card_inner)
        .border_1()
        .border_color(theme.border.subtle)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w_full()
                .child(render_svg_icon(
                    "src/icons/settings.svg",
                    px(28.0),
                    muted_color,
                )),
        )
        .child(
            div()
                .mt(px(12.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme.text.primary)
                        .text_align(TextAlign::Center)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(relative(1.45))
                        .text_color(theme.text.muted)
                        .text_align(TextAlign::Center)
                        .child(description),
                ),
        )
}
