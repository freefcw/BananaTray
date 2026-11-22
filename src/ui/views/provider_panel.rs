use crate::application::{
    provider_detail_view_state, AccountInfoViewState, AppAction, DisabledProviderViewState,
    ProviderBodyViewState, ProviderDetailViewState, ProviderEmptyAction, ProviderEmptyViewState,
    SettingChange,
};
use crate::models::ProviderId;
use crate::refresh::RefreshReason;
use crate::runtime;
use crate::theme::Theme;
use crate::ui::AppView;
use gpui::{
    div, px, relative, AnyElement, App, Context, Div, ElementId, FontWeight, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Styled, TextAlign, Window,
};
use rust_i18n::t;

/// 陈旧失败提示行：刷新失败保留旧配额时，用警示色并挂 tooltip 说明失败原因，
/// 不让陈旧旧值默默冒充正常数据。
fn render_stale_failure_badge(
    updated_text: &str,
    failure_hint: Option<&str>,
    tooltip_id: String,
    theme: &Theme,
) -> gpui::AnyElement {
    let badge = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(crate::ui::widgets::render_svg_icon(
            "src/icons/status.svg",
            px(12.0),
            theme.status.warning,
        ))
        .child(
            div()
                .text_size(px(11.0))
                .line_height(relative(1.3))
                .text_color(theme.status.warning)
                .child(updated_text.to_string()),
        );

    match failure_hint {
        Some(hint) => crate::ui::widgets::with_multiline_tooltip(tooltip_id, hint, theme, badge)
            .into_any_element(),
        None => badge.into_any_element(),
    }
}

/// 账户卡片副信息：刷新失败时显示警示态「更新失败 · 数据年龄」与原因 tooltip；
/// 正常同步时显示数据来源（如 OpenAI 官方 / Devin 云端），避免与窗口顶栏重复显示相对时间。
fn render_account_sub_text(
    account: &AccountInfoViewState,
    id: &ProviderId,
    theme: &Theme,
) -> gpui::AnyElement {
    if account.failure_hint.is_some() {
        return render_stale_failure_badge(
            &account.updated_text,
            account.failure_hint.as_deref(),
            format!("account-updated-tooltip-{}", id.id_key()),
            theme,
        );
    }

    div()
        .min_w_0()
        .text_size(px(11.0))
        .line_height(relative(1.3))
        .text_color(theme.text.muted)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(account.source_text.clone())
        .into_any_element()
}

/// 通用操作按钮：居中主操作 pill（打开设置 / 重试）。
///
/// 委托给共享的 `render_action_button`（Primary + Pill 尺寸），
/// 避免在调用方重复手写一套按钮样式（约定见 widgets/README）。
fn render_action_button(
    label: &str,
    theme: &Theme,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div().w_full().flex().justify_center().mt(px(8.0)).child(
        crate::ui::widgets::render_action_button(
            label,
            None,
            crate::ui::widgets::ButtonVariant::Primary,
            crate::ui::widgets::ButtonSize::Pill,
            theme,
            handler,
        ),
    )
}

impl AppView {
    pub(crate) fn render_provider_detail(
        &self,
        id: &ProviderId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view_state = {
            let state = self.state.borrow();
            provider_detail_view_state(&state.session, id)
        };

        match view_state {
            ProviderDetailViewState::Disabled(vm) => self.render_provider_not_enabled(&vm, cx),
            ProviderDetailViewState::Missing { message } => div().child(message).into_any_element(),
            ProviderDetailViewState::Panel(vm) => self.render_provider_panel(vm, cx),
        }
    }

    fn render_provider_not_enabled(
        &self,
        vm: &DisabledProviderViewState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>();
        let state = self.state.clone();
        let id = vm.id.clone();

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .px(px(20.0))
            .py(px(40.0))
            .rounded(px(14.0))
            .bg(theme.bg.card_inner)
            .border_1()
            .border_color(theme.border.subtle)
            .child(crate::ui::widgets::render_provider_icon(
                vm.icon.clone(),
                px(32.0),
                theme.text.muted,
                theme.bg.card_inner,
            ))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text.primary)
                    .child(vm.title.clone()),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text.secondary)
                    .text_align(TextAlign::Center)
                    .line_height(relative(1.4))
                    .child(vm.hint.clone()),
            )
            .child(render_action_button(
                &t!("provider.open_settings"),
                theme,
                move |_, window, cx| {
                    crate::bootstrap::dispatch_in_window(
                        &state,
                        AppAction::OpenSettings {
                            provider: Some(id.clone()),
                        },
                        window,
                        cx,
                    );
                },
            ))
            .into_any_element()
    }

    fn render_provider_panel(
        &self,
        vm: crate::application::ProviderPanelViewState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::clone(cx.global::<Theme>());
        let quotas_container = match &vm.body {
            ProviderBodyViewState::Refreshing { provider_name } => self
                .render_refreshing_state(provider_name, &theme)
                .into_any_element(),
            ProviderBodyViewState::Quotas { quotas, generation } => {
                use crate::models::QuotaCardStyle as S;
                match vm.quota_card_style {
                    // 合并卡样式：全部配额合进一张卡，不渲染内嵌折线。
                    S::Compact | S::Cozy | S::TwoLine => {
                        let rows: Vec<_> = quotas
                            .iter()
                            .map(|quota| crate::ui::widgets::CompactQuotaRow {
                                quota_view: quota,
                                on_hide: self.quota_hide_handler(&vm.id, quota),
                            })
                            .collect();
                        match vm.quota_card_style {
                            S::Compact => crate::ui::widgets::render_compact_quota_card(
                                rows,
                                &theme,
                                vm.quota_display_mode,
                            ),
                            S::Cozy => crate::ui::widgets::render_cozy_quota_card(
                                rows,
                                &theme,
                                vm.quota_display_mode,
                            ),
                            S::TwoLine => crate::ui::widgets::render_twoline_quota_card(
                                rows,
                                &theme,
                                vm.quota_display_mode,
                            ),
                            S::Bar | S::Ring | S::Mini => unreachable!(),
                        }
                    }
                    // 迷你卡：逐条半高小卡，同样不渲染内嵌折线。
                    S::Mini => {
                        let mut cards = div().flex_col();
                        for (i, quota) in quotas.iter().enumerate() {
                            if i > 0 {
                                cards = cards.child(div().h(px(8.0)));
                            }
                            cards = cards.child(crate::ui::widgets::render_mini_quota_card(
                                crate::ui::widgets::CompactQuotaRow {
                                    quota_view: quota,
                                    on_hide: self.quota_hide_handler(&vm.id, quota),
                                },
                                &theme,
                                vm.quota_display_mode,
                            ));
                        }
                        cards.into_any_element()
                    }
                    S::Bar | S::Ring => {
                        let mut cards = div().flex_col();
                        for (i, quota) in quotas.iter().enumerate() {
                            if i > 0 {
                                cards = cards.child(div().h(px(8.0)));
                            }
                            let history = vm
                                .history_charts
                                .iter()
                                .find(|chart| chart.quota_key == quota.quota.stable_key)
                                .map(|chart| {
                                    let expanded = vm
                                        .expanded_history_keys
                                        .iter()
                                        .any(|key| key == &quota.quota.stable_key);
                                    let state = self.state.clone();
                                    let provider_id = vm.id.clone();
                                    let quota_key = quota.quota.stable_key.clone();
                                    crate::ui::widgets::QuotaCardHistory {
                                    chart,
                                    expanded,
                                    on_toggle: Some(Box::new(
                                        move |_: &gpui::MouseDownEvent,
                                              window: &mut gpui::Window,
                                              cx: &mut gpui::App| {
                                            crate::bootstrap::dispatch_in_window(
                                                &state,
                                                AppAction::ToggleHistoryChartExpanded {
                                                    provider_id: provider_id.clone(),
                                                    quota_key: quota_key.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        },
                                    )
                                        as crate::ui::widgets::QuotaChartToggleHandler),
                                }
                                });
                            let on_hide = self.quota_hide_handler(&vm.id, quota);
                            cards = cards.child(crate::ui::widgets::render_quota_card(
                                quota,
                                &theme,
                                *generation,
                                vm.quota_display_mode,
                                vm.quota_card_style,
                                history,
                                on_hide,
                            ));
                        }
                        cards.into_any_element()
                    }
                }
            }
            ProviderBodyViewState::Empty(empty_vm) => self
                .render_provider_empty_state(empty_vm, cx)
                .into_any_element(),
        };

        // Dashboard 链接行（受 show_dashboard_button 设置控制，账户卡片存在时隐藏）
        let state_for_dashboard = self.state.clone();
        let id = vm.id.clone();
        let dashboard_row = if vm.show_dashboard {
            let stale_badge = vm.stale_failure.as_ref().map(|stale| {
                render_stale_failure_badge(
                    &stale.updated_text,
                    stale.failure_hint.as_deref(),
                    format!("panel-stale-tooltip-{}", id.id_key()),
                    &theme,
                )
            });
            let dashboard_id = id.clone();
            Some(self.render_link_row(
                "src/icons/compass.svg",
                &t!("tooltip.dashboard"),
                stale_badge,
                &theme,
                move |_, window, cx| {
                    crate::bootstrap::dispatch_in_window(
                        &state_for_dashboard,
                        AppAction::OpenDashboard(dashboard_id.clone()),
                        window,
                        cx,
                    );
                },
            ))
        } else {
            None
        };

        // 整体布局
        let mut container = div().flex_col();

        // 账户信息卡片（位于配额卡片上方）
        if let Some(ref account) = vm.account {
            container = container
                .child(self.render_account_info_card(account, &id, &theme))
                .child(div().h(px(8.0)));
        }

        container = container.child(quotas_container);

        if let Some(resets) = &vm.resets {
            container = container
                .child(div().h(px(8.0)))
                .child(crate::ui::widgets::render_rate_limit_resets(resets, &theme));
        }

        if let Some(row) = dashboard_row {
            container = container.child(div().mt(px(8.0)).child(row));
        } else {
            // 无 Dashboard 行时补偿底部间距，保持与有 Dashboard 时视觉一致
            container = container.child(div().h(px(8.0)));
        }

        container.into_any_element()
    }

    /// 账户信息卡片：头像(首字符) + 邮箱 + 套餐徽章 + 来源/失败状态 + 仪表盘入口
    fn render_account_info_card(
        &self,
        account: &AccountInfoViewState,
        id: &ProviderId,
        theme: &Theme,
    ) -> Div {
        let avatar_char = account
            .email
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .next()
            .unwrap_or('?')
            .to_string();

        // 状态行：套餐徽章 + 数据来源（刷新失败时切为警示状态）
        let mut status_row = div().min_w_0().flex().items_center().gap(px(8.0));

        if let Some(ref tier) = account.tier {
            status_row = status_row.child(
                div()
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(theme.text.accent_soft)
                    .text_size(px(10.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text.accent)
                    .child(tier.to_uppercase()),
            );
        }

        status_row = status_row.child(render_account_sub_text(account, id, theme));

        let arrow_button =
            self.render_account_dashboard_button(id, account.dashboard_url.is_some(), theme);

        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(12.0))
            .rounded(px(14.0))
            .bg(theme.bg.card_inner)
            .border_1()
            .border_color(theme.border.subtle)
            // 头像
            .child(
                div()
                    .w(px(44.0))
                    .h(px(44.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.0))
                    .bg(theme.bg.subtle)
                    .border_1()
                    .border_color(theme.border.subtle)
                    .text_size(px(18.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text.accent)
                    .child(avatar_char),
            )
            // 邮箱 + 状态行
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text.primary)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(account.email.clone()),
                    )
                    .child(status_row),
            )
            .child(arrow_button)
    }

    fn render_account_dashboard_button(
        &self,
        id: &ProviderId,
        enabled: bool,
        theme: &Theme,
    ) -> AnyElement {
        if !enabled {
            return div().into_any_element();
        }
        let state_for_click = self.state.clone();
        let tooltip_id = ElementId::Name(format!("account-dashboard-tooltip-{}", id).into());
        let hover_bg = theme.bg.card_inner_hovered;
        let id = id.clone();

        let btn = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .bg(theme.bg.subtle)
            .border_1()
            .border_color(theme.border.subtle)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .child(crate::ui::widgets::render_svg_icon(
                "src/icons/compass.svg",
                px(13.0),
                theme.text.secondary,
            ))
            .child(
                div()
                    .text_size(px(11.0))
                    .line_height(relative(1.2))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text.secondary)
                    .whitespace_nowrap()
                    .child(t!("tooltip.dashboard").to_string()),
            )
            .child(crate::ui::widgets::render_svg_icon(
                "src/icons/chevron-right.svg",
                px(11.0),
                theme.text.muted,
            ))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                crate::bootstrap::dispatch_in_window(
                    &state_for_click,
                    AppAction::OpenDashboard(id.clone()),
                    window,
                    cx,
                );
            });

        crate::ui::widgets::with_tooltip(tooltip_id, &t!("tooltip.open_dashboard"), theme, btn)
            .into_any_element()
    }

    /// 操作链接行（类似截图中的 "Usage Dashboard"，可附带右侧陈旧失败提示）
    fn render_link_row(
        &self,
        icon: &'static str,
        label: &str,
        trailing: Option<AnyElement>,
        theme: &Theme,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let left = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .cursor_pointer()
            .hover(|style| style.bg(theme.bg.subtle))
            .child(crate::ui::widgets::render_svg_icon(
                icon,
                px(16.0),
                theme.text.muted,
            ))
            .child(
                div()
                    .text_size(px(13.0))
                    .line_height(relative(1.3))
                    .text_color(theme.text.secondary)
                    .child(label.to_string()),
            )
            .on_mouse_down(MouseButton::Left, handler);

        match trailing {
            Some(badge) => div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .pr(px(6.0))
                .child(left)
                .child(badge),
            None => left,
        }
    }

    /// 配额卡的「隐藏配额」按钮回调：仅 hideable（超额用量余额）配额才有。
    fn quota_hide_handler(
        &self,
        provider_id: &ProviderId,
        quota: &crate::application::QuotaDisplayViewState,
    ) -> Option<crate::ui::widgets::QuotaHideHandler> {
        quota.hideable.then(|| {
            let state = self.state.clone();
            let provider_id = provider_id.clone();
            let quota_key = quota.quota.stable_key.clone();
            Box::new(
                move |_: &gpui::MouseDownEvent, window: &mut gpui::Window, cx: &mut gpui::App| {
                    crate::bootstrap::dispatch_in_window(
                        &state,
                        AppAction::UpdateSetting(SettingChange::ToggleQuotaVisibility {
                            provider_id: provider_id.clone(),
                            quota_key: quota_key.clone(),
                        }),
                        window,
                        cx,
                    );
                },
            ) as crate::ui::widgets::QuotaHideHandler
        })
    }

    fn render_refreshing_state(&self, provider_name: &str, theme: &Theme) -> Div {
        div()
            .w_full()
            .flex_col()
            .gap(px(12.0))
            .py(px(40.0))
            .rounded(px(12.0))
            .bg(theme.bg.card_inner)
            .border_1()
            .border_color(theme.border.subtle)
            // spinner 占位
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w(px(36.0))
                        .h(px(36.0))
                        .rounded_full()
                        .border_3()
                        .border_color(theme.border.subtle)
                        .border_t_3()
                        .border_r_3()
                        .border_color(theme.text.accent),
                ),
            )
            // 文字
            .child(
                div()
                    .w_full()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text.secondary)
                    .text_align(TextAlign::Center)
                    .child(t!("provider.fetching", name = provider_name).to_string()),
            )
    }

    fn render_provider_empty_state(
        &self,
        vm: &ProviderEmptyViewState,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let entity = cx.entity().clone();
        let state_for_settings = self.state.clone();
        let id = vm.id.clone();

        let mut container = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .rounded(px(12.0))
            .bg(theme.bg.card_inner)
            .border_1()
            .border_color(theme.border.subtle)
            .py(px(28.0))
            // 标题居中
            .child(
                div()
                    .w_full()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if vm.is_error {
                        theme.status.error
                    } else {
                        theme.text.primary
                    })
                    .text_align(TextAlign::Center)
                    .child(vm.title.clone()),
            );

        // 错误消息
        if !vm.message.is_empty() {
            container = container.child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .text_size(px(12.0))
                    .line_height(relative(1.4))
                    .text_color(theme.text.secondary)
                    .text_align(TextAlign::Center)
                    .child(vm.message.clone()),
            );
        }

        if let Some(action) = vm.action {
            if action == ProviderEmptyAction::OpenSettings {
                container = container.child(render_action_button(
                    &t!("provider.open_config"),
                    theme,
                    move |_, window, cx| {
                        crate::bootstrap::dispatch_in_window(
                            &state_for_settings,
                            AppAction::OpenSettings {
                                provider: Some(id.clone()),
                            },
                            window,
                            cx,
                        );
                    },
                ));
            } else {
                container = container.child(render_action_button(
                    &t!("provider.retry"),
                    theme,
                    move |_, _, cx| {
                        entity.update(cx, |view, cx| {
                            runtime::dispatch_in_context(
                                &view.state,
                                AppAction::RefreshProvider {
                                    id: id.clone(),
                                    reason: RefreshReason::Manual,
                                },
                                cx,
                            );
                        });
                    },
                ));
            }
        }

        container
    }
}
