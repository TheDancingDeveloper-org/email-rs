use crate::prelude::*;
use crate::*;

pub(crate) struct NativeAuthModal {
    pub(crate) state: Entity<NativeAppState>,
    pub(crate) title_bar: Entity<TitleBar>,
    pub(crate) username: Entity<TextInput>,
    pub(crate) password: Entity<TextInput>,
    pub(crate) setup: bool,
    pub(crate) busy: bool,
    pub(crate) focused_on_open: bool,
    pub(crate) error: Option<String>,
}

impl NativeAuthModal {
    pub(crate) fn new(cx: &mut Context<Self>, state: Entity<NativeAppState>) -> Self {
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        cx.observe(&state, |modal, state, cx| {
            if !state.read(cx).auth_required && modal.focused_on_open {
                // Signed in: the next sign-in starts from a clean form.
                modal.focused_on_open = false;
                modal.setup = false;
                modal.error = None;
                modal.password.update(cx, |input, cx| {
                    input.set_value("", cx);
                    input.set_masked(true, cx);
                });
            }
            cx.notify();
        })
        .detach();

        let modal = cx.weak_entity();
        let submit_on_enter = move |_: SharedString, app_cx: &mut App| {
            let modal = modal.clone();
            // The input is still being updated here; read it afterwards.
            app_cx.defer(move |app_cx| {
                if let Some(modal) = modal.upgrade() {
                    let state = modal.read(app_cx).state.clone();
                    start_native_auth(&modal, &state, app_cx);
                }
            });
            false
        };
        let username = cx.new(|_| {
            TextInput::new()
                .placeholder(t(Msg::UsernameLabel))
                .accessible_name(t(Msg::UsernameLabel))
                .on_submit(submit_on_enter.clone())
        });
        let password = cx.new(|_| {
            TextInput::new()
                .placeholder(t(Msg::PasswordLabel))
                .accessible_name(t(Msg::PasswordLabel))
                .masked(true)
                .on_submit(submit_on_enter)
        });
        Self {
            setup: state.read(cx).first_run_setup,
            title_bar: cx.new(|cx| TitleBar::from_window_title(cx).icon(APP_ICON_PATH)),
            state,
            username,
            password,
            busy: false,
            focused_on_open: false,
            error: None,
        }
    }
}

/// A "Show"/"Hide" button that unmasks password fields.
pub(crate) fn password_visibility_button<const N: usize>(
    id: &'static str,
    inputs: [Entity<TextInput>; N],
    app_cx: &App,
) -> Button {
    let masked = inputs
        .first()
        .is_none_or(|input| input.read(app_cx).is_masked());
    Button::new(id)
        .label(t(if masked {
            Msg::ShowPassword
        } else {
            Msg::HidePassword
        }))
        .appearance(ButtonAppearance::Subtle)
        .on_click(move |_, window, app_cx| {
            for input in &inputs {
                input.update(app_cx, |input, cx| input.set_masked(!masked, cx));
            }
            window.refresh();
        })
}

impl Render for NativeAuthModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.state.read(cx).auth_required {
            return div();
        }
        if !self.focused_on_open {
            self.focused_on_open = true;
            // The input only tracks its focus handle once it has rendered.
            cx.on_next_frame(window, |modal, window, cx| {
                let handle = modal.username.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            });
        }
        let colors = cx.theme().colors.clone();
        let modal = cx.entity();
        let state = self.state.clone();
        let card = div()
            .w(px(420.0))
            .p(px(24.0))
            .rounded(px(8.0))
            .bg(colors.surface)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(colors.on_neutral)
                    .child(t(if self.setup {
                        Msg::FirstRunTitle
                    } else {
                        Msg::SignInTitle
                    })),
            )
            .child(self.username.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(self.password.clone()))
                    .child(password_visibility_button(
                        "native-auth-password-visibility",
                        [self.password.clone()],
                        cx,
                    )),
            )
            .when(self.setup && self.error.is_none(), |card| {
                card.child(
                    div()
                        .text_color(colors.on_subtle)
                        .child(t(Msg::PasswordHint)),
                )
            })
            .when_some(self.error.clone(), |card, error| {
                card.child(div().text_color(colors.status_error).child(error))
            })
            .child(
                Button::new("native-auth-submit")
                    .label(t(if self.busy {
                        Msg::Working
                    } else if self.setup {
                        Msg::CreateUser
                    } else {
                        Msg::SignIn
                    }))
                    .appearance(ButtonAppearance::Accent)
                    .disabled(self.busy)
                    .on_click(move |_, _, app_cx| start_native_auth(&modal, &state, app_cx)),
            )
            .child(
                Button::new("native-auth-toggle")
                    .label(t(if self.setup {
                        Msg::HaveUser
                    } else {
                        Msg::FirstRunSetup
                    }))
                    .appearance(ButtonAppearance::Subtle)
                    .disabled(self.busy)
                    .on_click(cx.listener(|modal, _, _, cx| {
                        modal.setup = !modal.setup;
                        modal.error = None;
                        cx.notify();
                    })),
            );
        div()
            .absolute()
            .inset_0()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.surface_dim)
            .child(self.title_bar.clone())
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
    }
}

/// What to show when signing in or creating the user fails.
pub(crate) fn native_auth_error(error: &anyhow::Error) -> String {
    match error.downcast_ref::<email_client::EmailClientError>() {
        Some(email_client::EmailClientError::Api { status, message }) => match status.as_u16() {
            401 => "Wrong username or password.".to_string(),
            409 => "This computer already has a user. Sign in instead.".to_string(),
            429 => "Too many attempts. Wait a minute and try again.".to_string(),
            _ => {
                let mut chars = message.chars();
                chars.next().map_or_else(String::new, |first| {
                    format!("{}{}.", first.to_uppercase(), chars.as_str())
                })
            }
        },
        _ => format!("{error:#}"),
    }
}

pub(crate) fn start_native_auth(
    modal: &Entity<NativeAuthModal>,
    state: &Entity<NativeAppState>,
    app_cx: &mut App,
) {
    if modal.read(app_cx).busy {
        return;
    }
    let (username, password, setup) = modal.update(app_cx, |modal, cx| {
        modal.busy = true;
        modal.error = None;
        cx.notify();
        (
            modal.username.read(cx).text().trim().to_string(),
            modal.password.read(cx).text().to_string(),
            modal.setup,
        )
    });
    if username.is_empty() || password.is_empty() {
        modal.update(app_cx, |modal, cx| {
            modal.busy = false;
            modal.error = Some(t(Msg::CredentialsRequired));
            cx.notify();
        });
        return;
    }
    let (base_url, accounts_request, messages_request) = state.update(app_cx, |state, _| {
        (
            state.api_base_url.clone(),
            state.accounts_resource.begin_load(),
            state.messages_resource.begin_load(),
        )
    });
    tracing::info!(setup, "signing in to the local server");
    let task = app_cx.background_executor().spawn(async move {
        // gpui's executor threads have no tokio reactor; drive the HTTP calls
        // on a runtime we own, then reload accounts (which builds its own).
        let token = block_on_tokio(async {
            let client = EmailClient::new(&base_url)?;
            let session = if setup {
                client.bootstrap(&username, &password).await?
            } else {
                client.login(&username, &password).await?
            };
            session
                .token
                .ok_or_else(|| anyhow!("server did not return a bearer token"))
        })??;
        set_default_bearer_token(Some(token.clone()));
        save_native_auth_token(&token)?;
        let loaded = reload_accounts(base_url)?;
        Ok::<_, anyhow::Error>(loaded)
    });
    let modal_entity = modal.clone();
    let state_entity = state.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                modal_entity.update(&mut async_cx, |modal, cx| {
                    modal.busy = false;
                    if let Err(error) = &result {
                        tracing::warn!(setup, "sign-in failed: {error:#}");
                        modal.error = Some(native_auth_error(error));
                        if setup && api_error_status(error) == Some(409) {
                            modal.setup = false;
                        }
                    }
                    cx.notify();
                });
                if let Ok(loaded) = result {
                    state_entity.update(&mut async_cx, |state, cx| {
                        tracing::info!(accounts = loaded.accounts.len(), "signed in");
                        state.auth_required = false;
                        state.first_run_setup = false;
                        apply_initial_account_load(
                            state,
                            accounts_request,
                            messages_request,
                            loaded,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
}
