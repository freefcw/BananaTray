use crate::application::SettingsProviderUsageViewState;
use crate::models::{QuotaCardStyle, QuotaDisplayMode};
use crate::theme::Theme;
use crate::ui::widgets::{
    render_detail_empty_card, render_detail_error_card, render_detail_section_title,
};
use gpui::{div, px, Div, ParentElement, Styled};
use rust_i18n::t;

pub(in crate::ui::settings_window) fn render_usage_section(
    usage: &SettingsProviderUsageViewState,
    theme: &Theme,
    display_mode: QuotaDisplayMode,
    card_style: QuotaCardStyle,
) -> Div {
    match usage {
        SettingsProviderUsageViewState::Disabled { message }
        | SettingsProviderUsageViewState::Empty { message }
        | SettingsProviderUsageViewState::Missing { message } => {
            usage_section(theme).child(render_detail_empty_card(message, theme))
        }
        SettingsProviderUsageViewState::Quotas { quotas, resets } => {
            let mut section = usage_section(theme);
            if !quotas.is_empty() {
                match card_style {
                    // 合并卡样式：全部配额合进一张卡，跟随弹窗视觉保持一致。
                    QuotaCardStyle::Compact | QuotaCardStyle::Cozy | QuotaCardStyle::TwoLine => {
                        let rows: Vec<_> = quotas
                            .iter()
                            .map(|quota| crate::ui::widgets::CompactQuotaRow {
                                quota_view: quota,
                                // 设置页已有逐项可见性开关，卡片上不重复放隐藏按钮。
                                on_hide: None,
                                history: None,
                            })
                            .collect();
                        let card = match card_style {
                            QuotaCardStyle::Compact => {
                                crate::ui::widgets::render_compact_quota_card(
                                    rows,
                                    theme,
                                    display_mode,
                                )
                            }
                            QuotaCardStyle::Cozy => crate::ui::widgets::render_cozy_quota_card(
                                rows,
                                theme,
                                display_mode,
                            ),
                            QuotaCardStyle::TwoLine => {
                                crate::ui::widgets::render_twoline_quota_card(
                                    rows,
                                    theme,
                                    display_mode,
                                )
                            }
                            QuotaCardStyle::Bar | QuotaCardStyle::Ring | QuotaCardStyle::Mini => {
                                unreachable!()
                            }
                        };
                        section = section.child(div().mt(px(10.0)).child(card));
                    }
                    QuotaCardStyle::Mini => {
                        for quota in quotas {
                            section = section.child(div().mt(px(10.0)).child(
                                crate::ui::widgets::render_mini_quota_card(
                                    crate::ui::widgets::CompactQuotaRow {
                                        quota_view: quota,
                                        on_hide: None,
                                        history: None,
                                    },
                                    theme,
                                    display_mode,
                                ),
                            ));
                        }
                    }
                    QuotaCardStyle::Bar | QuotaCardStyle::Ring => {
                        for quota in quotas {
                            section = section.child(div().mt(px(10.0)).child(
                                crate::ui::widgets::render_quota_card(
                                    quota,
                                    theme,
                                    0,
                                    display_mode,
                                    card_style,
                                    None,
                                    // 设置页已有逐项可见性开关，卡片上不重复放隐藏按钮。
                                    None,
                                ),
                            ));
                        }
                    }
                }
            }
            if let Some(resets) = resets {
                section = section.child(
                    div()
                        .mt(px(10.0))
                        .child(crate::ui::widgets::render_rate_limit_resets(resets, theme)),
                );
            }
            section
        }
        SettingsProviderUsageViewState::Error { title, message } => {
            usage_section(theme).child(render_detail_error_card(title, message, theme))
        }
    }
}

fn usage_section(theme: &Theme) -> Div {
    div()
        .flex_col()
        .mt(px(20.0))
        .child(render_detail_section_title(
            &t!("provider.section.usage"),
            theme,
        ))
}
