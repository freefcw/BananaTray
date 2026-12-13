//! 设置表单字段级校验回归：fc-ui state 校验规则接线 + 错误可读性。
//!
//! 覆盖 NewAPI / Script Provider 两个表单的 `collect_*` 提交路径：
//! 校验失败必须落到对应字段 state 的 `validation_error`（渲染层据此画红描边
//! 和字段下文案），且不再静默吞掉；修正输入后复验必须清除错误。
//! 另通过真实 AccessKit 树覆盖输入标签、值、校验状态和 Token 密码掩码。

use super::quota_ui_tests::make_state;
use super::{FormInputsCache, NewApiFormInputs, ScriptProviderFormInputs, SettingsView};
use crate::application::{AccountFormViewState, AppAction, FormIdentity};
use crate::i18n::test_locale_guard;
use fc_ui::components::input_state::{InputState, ValidationCode};
use fc_ui::components::textarea_state::TextareaState;
use gpui::{
    div, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window,
};

fn install_script_inputs(
    view: &Entity<SettingsView>,
    cx: &mut TestAppContext,
) -> ScriptProviderFormInputs {
    view.update(cx, |view, cx| {
        let inputs = ScriptProviderFormInputs::new_add(cx);
        view.script_provider_inputs = Some(FormInputsCache {
            identity: FormIdentity::ScriptProviderAdd,
            inputs: inputs.clone(),
        });
        inputs
    })
}

fn install_newapi_inputs(view: &Entity<SettingsView>, cx: &mut TestAppContext) -> NewApiFormInputs {
    view.update(cx, |view, cx| {
        let inputs = NewApiFormInputs::new_add(cx);
        view.newapi_inputs = Some(FormInputsCache {
            identity: FormIdentity::NewApiAdd,
            inputs: inputs.clone(),
        });
        inputs
    })
}

fn set_input(entity: &Entity<InputState>, value: &str, cx: &mut TestAppContext) {
    entity.update(cx, |state, _| state.content = value.into());
}

fn set_textarea(entity: &Entity<TextareaState>, value: &str, cx: &mut TestAppContext) {
    entity.update(cx, |state, _| state.content = value.into());
}

fn input_error(entity: &Entity<InputState>, cx: &TestAppContext) -> Option<String> {
    entity.read_with(cx, |state, _| {
        state
            .validation_error
            .as_ref()
            .map(|e| e.message.to_string())
    })
}

fn input_error_code(entity: &Entity<InputState>, cx: &TestAppContext) -> Option<ValidationCode> {
    entity.read_with(cx, |state, _| {
        state.validation_error.as_ref().map(|error| error.code)
    })
}

fn textarea_error_code(
    entity: &Entity<TextareaState>,
    cx: &TestAppContext,
) -> Option<ValidationCode> {
    entity.read_with(cx, |state, _| {
        state.validation_error.as_ref().map(|error| error.code)
    })
}

enum FormA11yHarness {
    NewApi(Entity<SettingsView>),
    Account(Entity<SettingsView>, AccountFormViewState),
    Token {
        view: Entity<SettingsView>,
        provider_id: crate::models::ProviderId,
        capability: crate::models::TokenInputCapability,
    },
}

impl Render for FormA11yHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::Theme::dark();
        let content = match self {
            Self::NewApi(view) => view.update(cx, |view, cx| {
                view.render_newapi_form(FormIdentity::NewApiAdd, false, None, &theme, window, cx)
            }),
            Self::Account(view, form) => view.update(cx, |view, cx| {
                view.render_account_form(form, &theme, window, cx)
            }),
            Self::Token {
                view,
                provider_id,
                capability,
            } => view.update(cx, |view, cx| {
                super::providers::token_input_panel::render_token_input_panel(
                    provider_id,
                    *capability,
                    &crate::application::TokenInputDisplayState::Ready(
                        crate::models::TokenInputState {
                            has_token: false,
                            masked: None,
                            source_i18n_key: None,
                            edit_mode: crate::models::TokenEditMode::SetNew,
                        },
                    ),
                    view,
                    &theme,
                    cx,
                )
            }),
        };
        div().size_full().child(content)
    }
}

fn a11y_tree(cx: &mut VisualTestContext) -> serde_json::Value {
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.draw(cx).clear();
        serde_json::from_str(
            &window
                .debug_a11y_tree_json()
                .expect("rendered form must have an accessibility tree"),
        )
        .expect("accessibility tree must be valid JSON")
    })
}

fn a11y_field<'a>(tree: &'a serde_json::Value, role: &str, label: &str) -> &'a serde_json::Value {
    tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["aria"]["role"] == role && node["aria"]["label"] == label)
        .unwrap_or_else(|| panic!("missing {role} accessibility field labelled {label}: {tree}"))
}

#[gpui::test]
fn newapi_fields_expose_accessible_values_and_validation_state(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let (harness, cx) = cx.add_window_view(move |_, _| FormA11yHarness::NewApi(view));

    let initial_tree = a11y_tree(cx);
    let name = a11y_field(&initial_tree, "TextInput", "Name");
    assert_eq!(name["aria"]["value"], "");
    assert_eq!(name["aria"]["required"], true);
    assert!(name["aria"].get("invalid").is_none());
    let cookie = a11y_field(&initial_tree, "MultilineTextInput", "Cookie");
    assert_eq!(cookie["aria"]["required"], true);
    assert!(cookie["aria"].get("invalid").is_none());

    let inputs = harness.read_with(cx, |harness, cx| {
        let FormA11yHarness::NewApi(view) = harness else {
            unreachable!()
        };
        view.read_with(cx, |view, _| {
            view.newapi_inputs.as_ref().unwrap().inputs.clone()
        })
    });
    harness.update(cx, |harness, cx| {
        let FormA11yHarness::NewApi(view) = harness else {
            unreachable!()
        };
        view.update(cx, |view, cx| {
            assert!(view.collect_submit_action(cx).is_none());
        });
    });
    let invalid_tree = a11y_tree(cx);
    assert_eq!(
        a11y_field(&invalid_tree, "TextInput", "Name")["aria"]["invalid"],
        "True"
    );
    assert_eq!(
        a11y_field(&invalid_tree, "MultilineTextInput", "Cookie")["aria"]["invalid"],
        "True"
    );

    set_input(&inputs.name, "Relay", cx);
    set_input(&inputs.url, "https://relay.example.com", cx);
    set_textarea(&inputs.cookie, "session=abc", cx);
    harness.update(cx, |harness, cx| {
        let FormA11yHarness::NewApi(view) = harness else {
            unreachable!()
        };
        view.update(cx, |view, cx| {
            assert!(view.collect_submit_action(cx).is_some());
        });
    });
    let valid_tree = a11y_tree(cx);
    let name = a11y_field(&valid_tree, "TextInput", "Name");
    assert_eq!(name["aria"]["value"], "Relay");
    assert!(name["aria"].get("invalid").is_none());
    let cookie = a11y_field(&valid_tree, "MultilineTextInput", "Cookie");
    assert_eq!(cookie["aria"]["value"], "session=abc");
    assert!(cookie["aria"].get("invalid").is_none());
}

#[gpui::test]
fn token_input_exposes_label_and_masks_password_value(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let provider_id = crate::models::ProviderId::BuiltIn(crate::models::ProviderKind::Copilot);
    let crate::models::SettingsCapability::TokenInput(capability) =
        crate::providers::copilot_settings_capability()
    else {
        unreachable!()
    };
    let view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let input = view.update(cx, |view, cx| {
        view.begin_token_input(
            &provider_id,
            capability,
            crate::models::TokenEditMode::SetNew,
            cx,
        )
    });
    input.update(cx, |state, _| state.content = "secret-token".into());
    view.read_with(cx, |view, _| {
        view.state
            .borrow_mut()
            .session
            .settings_ui
            .token_editing_provider = Some(provider_id.clone());
    });
    let (_view, cx) = cx.add_window_view(move |_, _| FormA11yHarness::Token {
        view,
        provider_id,
        capability,
    });

    let tree = a11y_tree(cx);
    let token = a11y_field(&tree, "PasswordInput", "GitHub Login");
    assert_eq!(token["aria"]["value"], "•".repeat("secret-token".len()));
    assert!(token["aria"]["description"]
        .as_str()
        .is_some_and(|description| !description.is_empty()));
    assert!(!tree.to_string().contains("secret-token"));
}

#[gpui::test]
fn account_key_edit_prefills_name_but_not_the_stored_key(cx: &mut TestAppContext) {
    use crate::models::{AuthMethod, AuthSource, ProviderId, ProviderKind};

    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let id = ProviderId::Account(ProviderKind::Kimi, "work".into());
    let state = make_state();
    state
        .borrow_mut()
        .session
        .account_credentials
        .set_token(&id.id_key(), "fixture-secret".into());
    let view = cx.new(|cx| SettingsView::new(state, cx));
    let (_, cx) = cx.add_window_view(move |_, _| {
        FormA11yHarness::Account(
            view,
            AccountFormViewState {
                kind: ProviderKind::Kimi,
                id: Some(id),
                provider_name: "Kimi".into(),
                label: "Work".into(),
                source: Some(AuthSource::Key),
                methods: vec![AuthMethod::Key],
                has_token: true,
                saving: false,
                oauth_login_waiting: false,
                oauth_login_url: None,
                error: None,
            },
        )
    });
    let tree = a11y_tree(cx);
    assert_eq!(
        a11y_field(&tree, "TextInput", "Account name")["aria"]["value"],
        "Work"
    );
    assert_eq!(
        a11y_field(&tree, "PasswordInput", "API key")["aria"]["value"],
        ""
    );
    assert!(!tree.to_string().contains("fixture-secret"));
}

#[gpui::test]
fn account_form_error_marks_matching_field_invalid(cx: &mut TestAppContext) {
    use crate::application::AccountError;
    use crate::models::{AuthMethod, ProviderKind};

    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);

    let key_view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let (_, key_cx) = cx.add_window_view(move |_, _| {
        FormA11yHarness::Account(
            key_view,
            AccountFormViewState {
                kind: ProviderKind::Kimi,
                id: None,
                provider_name: "Kimi".into(),
                label: String::new(),
                source: None,
                methods: vec![AuthMethod::Key],
                has_token: false,
                saving: false,
                oauth_login_waiting: false,
                oauth_login_url: None,
                error: Some(AccountError::Token),
            },
        )
    });
    let key_tree = a11y_tree(key_cx);
    assert!(a11y_field(&key_tree, "TextInput", "Account name")["aria"]
        .get("invalid")
        .is_none());
    assert_eq!(
        a11y_field(&key_tree, "PasswordInput", "API key")["aria"]["invalid"],
        "True"
    );

    let oauth_view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let (_, oauth_cx) = cx.add_window_view(move |_, _| {
        FormA11yHarness::Account(
            oauth_view,
            AccountFormViewState {
                kind: ProviderKind::Codex,
                id: None,
                provider_name: "Codex".into(),
                label: String::new(),
                source: None,
                methods: vec![AuthMethod::OAuth],
                has_token: false,
                saving: false,
                oauth_login_waiting: false,
                oauth_login_url: None,
                error: Some(AccountError::OAuthImport),
            },
        )
    });
    let oauth_tree = a11y_tree(oauth_cx);
    assert_eq!(
        a11y_field(
            &oauth_tree,
            "MultilineTextInput",
            "Or import CPA OAuth JSON"
        )["aria"]["invalid"],
        "True"
    );

    // OAuth 等待态含授权链接时可正常渲染（展示复制链接与取消按钮）。
    let waiting_view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let (_, waiting_cx) = cx.add_window_view(move |_, _| {
        FormA11yHarness::Account(
            waiting_view,
            AccountFormViewState {
                kind: ProviderKind::Codex,
                id: None,
                provider_name: "Codex".into(),
                label: String::new(),
                source: None,
                methods: vec![AuthMethod::OAuth],
                has_token: false,
                saving: false,
                oauth_login_waiting: true,
                oauth_login_url: Some("https://auth.openai.com/oauth/authorize?state=1".into()),
                error: None,
            },
        )
    });
    let waiting_tree = a11y_tree(waiting_cx);
    assert!(!waiting_tree.to_string().contains("Account name"));
    assert!(waiting_cx.debug_bounds("oauth-copy-link").is_some());
}

#[gpui::test]
fn script_form_empty_required_fields_block_collect_and_surface_errors(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let inputs = install_script_inputs(&view, cx);
    // name 本为空；脚本清空以触发 required。interpreter / timeout 有默认值。
    set_textarea(&inputs.script, "", cx);

    view.update(cx, |view, cx| {
        assert!(view.collect_script_provider_config(cx).is_none());
    });

    assert_eq!(
        input_error_code(&inputs.name, cx),
        Some(ValidationCode::Required)
    );
    assert_eq!(
        textarea_error_code(&inputs.script, cx),
        Some(ValidationCode::Required)
    );
    assert!(input_error(&inputs.interpreter, cx).is_none());
    assert!(input_error(&inputs.timeout, cx).is_none());
}

#[gpui::test]
fn script_form_invalid_timeout_then_fix_clears_error(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let inputs = install_script_inputs(&view, cx);
    // change 触发即时复验的接线必须存在
    assert!(inputs.timeout.read_with(cx, |s, _| s.validate_on_change));
    assert!(inputs.script.read_with(cx, |s, _| s.validate_on_change));

    set_input(&inputs.name, "My Balance", cx);
    set_input(&inputs.timeout, "abc", cx);
    view.update(cx, |view, cx| {
        assert!(view.collect_script_provider_config(cx).is_none());
    });
    assert_eq!(
        input_error(&inputs.timeout, cx).as_deref(),
        Some("Timeout must be a positive whole number of seconds.")
    );

    // 修正输入后复验通过，错误清除，配置成功产出
    set_input(&inputs.timeout, "45", cx);
    let config = view.update(cx, |view, cx| view.collect_script_provider_config(cx));
    let config = config.expect("valid form must collect");
    assert_eq!(config.display_name, "My Balance");
    assert_eq!(config.timeout_ms, 45_000);
    assert!(!config.provider_id.is_empty());
    assert!(input_error(&inputs.timeout, cx).is_none());
}

#[gpui::test]
fn newapi_form_missing_required_blocks_submit_and_surfaces_field_errors(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let inputs = install_newapi_inputs(&view, cx);

    view.update(cx, |view, cx| {
        assert!(view.collect_submit_action(cx).is_none());
        // 字段级失败不再触发表单级横幅
        assert!(view.newapi_form_error.is_none());
    });

    assert_eq!(
        input_error_code(&inputs.name, cx),
        Some(ValidationCode::Required)
    );
    assert_eq!(
        input_error_code(&inputs.url, cx),
        Some(ValidationCode::Required)
    );
    assert_eq!(
        textarea_error_code(&inputs.cookie, cx),
        Some(ValidationCode::Required)
    );
    // user_id / divisor 可留空
    assert!(input_error(&inputs.user_id, cx).is_none());
    assert!(input_error(&inputs.divisor, cx).is_none());
}

#[gpui::test]
fn newapi_form_invalid_divisor_then_valid_submit(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let view = cx.new(|cx| SettingsView::new(make_state(), cx));
    let inputs = install_newapi_inputs(&view, cx);
    assert!(inputs.name.read_with(cx, |s, _| s.validate_on_change));

    set_input(&inputs.name, "Relay", cx);
    set_input(&inputs.url, "https://relay.example.com", cx);
    set_textarea(&inputs.cookie, "session=abc", cx);
    set_input(&inputs.divisor, "oops", cx);

    view.update(cx, |view, cx| {
        assert!(view.collect_submit_action(cx).is_none());
    });
    assert_eq!(
        input_error(&inputs.divisor, cx).as_deref(),
        Some("Credit ratio must be a positive number.")
    );

    set_input(&inputs.divisor, "500000", cx);
    let action = view.update(cx, |view, cx| view.collect_submit_action(cx));
    let Some(AppAction::SubmitNewApi(config)) = action else {
        panic!("valid form must produce SubmitNewApi");
    };
    assert_eq!(config.display_name, "Relay");
    assert_eq!(config.base_url, "https://relay.example.com");
    assert_eq!(config.divisor, Some(500000.0));
    assert!(input_error(&inputs.divisor, cx).is_none());
}

struct BackgroundOnlyTokenProvider {
    foreground_thread: std::thread::ThreadId,
}

#[async_trait::async_trait]
impl crate::providers::AiProvider for BackgroundOnlyTokenProvider {
    fn descriptor(&self) -> crate::models::ProviderDescriptor {
        crate::models::ProviderDescriptor {
            id: "background-token:test".into(),
            metadata: crate::models::ProviderMetadata::fallback(
                crate::models::ProviderKind::Custom,
            ),
        }
    }
}

impl crate::providers::ProviderCapabilities for BackgroundOnlyTokenProvider {
    fn settings_capability(&self) -> crate::models::SettingsCapability {
        crate::providers::copilot_settings_capability()
    }

    fn resolve_token_input_state(
        &self,
        _: &crate::models::AppSettings,
    ) -> Option<crate::models::TokenInputState> {
        assert_ne!(std::thread::current().id(), self.foreground_thread);
        Some(crate::models::TokenInputState {
            has_token: true,
            masked: None,
            source_i18n_key: Some("copilot.source.env_var"),
            edit_mode: crate::models::TokenEditMode::SetNew,
        })
    }
}

#[gpui::test]
fn token_panel_render_reads_snapshot_and_never_probes_provider(cx: &mut TestAppContext) {
    let _locale_guard = test_locale_guard("en");
    cx.update(fc_ui::init);
    let state = make_state();
    let id = crate::models::ProviderId::Custom("background-token:test".to_string());
    let mut manager = crate::providers::ProviderManager::new();
    manager.register(std::sync::Arc::new(BackgroundOnlyTokenProvider {
        foreground_thread: std::thread::current().id(),
    }));
    let crate::models::SettingsCapability::TokenInput(capability) =
        crate::providers::copilot_settings_capability()
    else {
        unreachable!()
    };
    {
        let mut state = state.borrow_mut();
        state.manager = crate::providers::ProviderManagerHandle::new(manager);
        state.session.provider_store.providers = state.manager.snapshot().initial_statuses(&[]);
        state.session.settings_ui.selected_provider = id.clone();
    }
    {
        let mut state = state.borrow_mut();
        crate::application::reduce(
            &mut state.session,
            AppAction::SetSettingsTab(crate::application::SettingsTab::Providers),
        );
        crate::application::reduce(&mut state.session, AppAction::SettingsWindowOpened);
    }
    let view = cx.new(|cx| SettingsView::new(state.clone(), cx));
    view.update(cx, |view, cx| {
        let snapshot = crate::application::settings_providers_tab_view_state(&state.borrow().session);
        assert_eq!(snapshot.detail.token_input, crate::application::TokenInputDisplayState::Loading);
        let _panel = super::providers::token_input_panel::render_token_input_panel(
            &id, capability, &snapshot.detail.token_input, view, &crate::theme::Theme::dark(), cx,
        );
        let request_id = state
            .borrow()
            .session
            .settings_ui
            .token_input_query
            .request_id;
        crate::application::reduce(&mut state.borrow_mut().session, AppAction::TokenInputStateResolved {
            provider_id: id.clone(), request_id,
            display: Some(crate::models::TokenInputState {
                has_token: true, masked: None,
                source_i18n_key: Some("copilot.source.env_var"),
                edit_mode: crate::models::TokenEditMode::SetNew,
            }),
        });
        let snapshot = crate::application::settings_providers_tab_view_state(&state.borrow().session);
        assert!(matches!(snapshot.detail.token_input, crate::application::TokenInputDisplayState::Ready(ref display) if display.source_i18n_key == Some("copilot.source.env_var")));
        let _panel = super::providers::token_input_panel::render_token_input_panel(
            &id, capability, &snapshot.detail.token_input, view, &crate::theme::Theme::dark(), cx,
        );
        crate::application::reduce(&mut state.borrow_mut().session, AppAction::SaveProviderToken {
            provider_id: id.clone(), token: "test-local-override".to_string(),
        });
        let snapshot = crate::application::settings_providers_tab_view_state(&state.borrow().session);
        assert!(matches!(snapshot.detail.token_input, crate::application::TokenInputDisplayState::Ready(display) if display.has_token && display.edit_mode == crate::models::TokenEditMode::EditStored));
    });
}
