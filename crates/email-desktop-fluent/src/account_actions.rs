use crate::prelude::*;
use crate::*;

pub(crate) fn open_account_setup_modal(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    app_cx: &mut App,
) {
    state_entity.update(app_cx, |state, cx| {
        state.modals.account_setup_open = true;
        state.modals.settings_open = false;
        state.modals.advanced_search_open = false;
        cx.notify();
    });
    modal_entity.update(app_cx, |modal, cx| {
        modal.reset(cx);
    });
}

pub(crate) fn close_account_setup_modal(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    state_entity.update(app_cx, |state, cx| {
        if !state.accounts.is_empty() {
            state.modals.account_setup_open = false;
        }
        cx.notify();
    });
}

pub(crate) fn handle_account_setup_key(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    key: &str,
    app_cx: &mut App,
) -> bool {
    match key {
        "escape" => {
            let (mode, busy, first_run) = {
                let modal = modal_entity.read(app_cx);
                (
                    modal.mode,
                    modal.is_busy(),
                    modal.state.read(app_cx).accounts.is_empty(),
                )
            };
            if busy {
                return true;
            }
            if mode != AccountSetupMode::Choice {
                modal_entity.update(app_cx, |modal, cx| {
                    modal.show_mode(AccountSetupMode::Choice, cx);
                });
                return true;
            }
            if !first_run {
                close_account_setup_modal(state_entity, app_cx);
            }
            true
        }
        "enter" | "return" => {
            let mode = modal_entity.read(app_cx).mode;
            if mode == AccountSetupMode::ManualImap
                || mode == AccountSetupMode::MicrosoftAppPassword
            {
                start_account_setup_create(state_entity, modal_entity, app_cx);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

pub(crate) fn cancel_account_setup_form(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    first_run: bool,
    app_cx: &mut App,
) {
    if first_run {
        modal_entity.update(app_cx, |modal, cx| {
            modal.show_mode(AccountSetupMode::Choice, cx);
        });
    } else {
        close_account_setup_modal(state_entity, app_cx);
    }
}

pub(crate) fn start_account_setup_oauth(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    provider: AccountSetupProvider,
    app_cx: &mut App,
) {
    if modal_entity.read(app_cx).is_busy() {
        return;
    }

    let base_url = state_entity.read(app_cx).api_base_url.clone();
    modal_entity.update(app_cx, |modal, cx| {
        modal.oauth_loading = Some(provider);
        modal.status = None;
        cx.notify();
    });
    state_entity.update(app_cx, |state, cx| {
        state.last_error = None;
        cx.notify();
    });

    let task = app_cx
        .background_executor()
        .spawn(async move { authorize_account_setup(base_url, provider) });
    let state_entity = state_entity.clone();
    let modal_entity = modal_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                if let Err(err) = &result {
                    tracing::warn!("{} sign-in did not start: {err:#}", provider.label());
                    if api_error_status(err) == Some(501) {
                        modal_entity.update(&mut async_cx, |modal, cx| {
                            show_oauth_unavailable(modal, provider, cx);
                        });
                        return;
                    }
                }
                let status = match &result {
                    Ok(_) => (
                        format!("Browser opened for {} authorization.", provider.label()),
                        true,
                    ),
                    Err(err) => (format!("{err:#}"), false),
                };

                modal_entity.update(&mut async_cx, |modal, cx| {
                    modal.set_status(Some(status.clone()), cx);
                });

                if !status.1 {
                    state_entity.update(&mut async_cx, |state, cx| {
                        state.last_error = Some(status.0);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
}

/// This build has no OAuth client for `provider` (the server answers 501).
/// Offer what does work instead of an error about environment variables.
pub(crate) fn show_oauth_unavailable(
    modal: &mut AccountSetupModal,
    provider: AccountSetupProvider,
    cx: &mut Context<AccountSetupModal>,
) {
    let message = match provider {
        AccountSetupProvider::Gmail => {
            let email = modal.email_input.read(cx).text().to_string();
            modal.show_mode(AccountSetupMode::ManualImap, cx);
            modal.imap_use_ssl = Some(true);
            modal.smtp_security = Some("starttls");
            for (input, value) in [
                (&modal.email_input, email.as_str()),
                (&modal.imap_host_input, "imap.gmail.com"),
                (&modal.smtp_host_input, "smtp.gmail.com"),
            ] {
                input.update(cx, |input, cx| input.set_value(value.to_string(), cx));
            }
            "Gmail browser sign-in isn't set up in this build. Use a Google app password \
             instead: create one at myaccount.google.com/apppasswords and enter it here."
        }
        AccountSetupProvider::Microsoft => {
            "Microsoft 365 browser sign-in isn't set up in this build, so Microsoft accounts \
             can't be connected yet."
        }
    };
    modal.set_status(Some((message.to_string(), false)), cx);
}

/// The HTTP status of the API error inside `error`, if it is one.
pub(crate) fn api_error_status(error: &anyhow::Error) -> Option<u16> {
    match error.downcast_ref::<email_client::EmailClientError>() {
        Some(email_client::EmailClientError::Api { status, .. }) => Some(status.as_u16()),
        _ => None,
    }
}

pub(crate) fn start_account_setup_create(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    app_cx: &mut App,
) {
    let (mode, draft, busy) = {
        let modal = modal_entity.read(app_cx);
        (
            modal.mode,
            AccountSetupFormDraft {
                name: modal.name_input.read(app_cx).text().to_string(),
                email: modal.email_input.read(app_cx).text().to_string(),
                imap_host: modal.imap_host_input.read(app_cx).text().to_string(),
                imap_port: modal.imap_port_input.read(app_cx).text().to_string(),
                imap_password: modal.imap_password_input.read(app_cx).text().to_string(),
                smtp_host: modal.smtp_host_input.read(app_cx).text().to_string(),
                smtp_port: modal.smtp_port_input.read(app_cx).text().to_string(),
                smtp_password: modal.smtp_password_input.read(app_cx).text().to_string(),
                same_password: modal.same_password,
                imap_use_ssl: modal.imap_use_ssl,
                smtp_security: modal.smtp_security,
            },
            modal.is_busy(),
        )
    };
    if busy {
        return;
    }

    let request = match mode {
        AccountSetupMode::ManualImap => build_manual_account_request(draft),
        AccountSetupMode::MicrosoftAppPassword => build_microsoft_app_password_request(draft),
        AccountSetupMode::Choice => Err("Choose an account setup method.".to_string()),
    };
    let request = match request {
        Ok(request) => request,
        Err(message) => {
            modal_entity.update(app_cx, |modal, cx| {
                modal.set_status(Some((message.clone(), false)), cx);
            });
            state_entity.update(app_cx, |state, cx| {
                state.last_error = Some(message);
                cx.notify();
            });
            return;
        }
    };

    let base_url = state_entity.read(app_cx).api_base_url.clone();
    modal_entity.update(app_cx, |modal, cx| {
        modal.submitting = true;
        modal.status = None;
        cx.notify();
    });
    state_entity.update(app_cx, |state, cx| {
        state.last_error = None;
        cx.notify();
    });

    let task = app_cx
        .background_executor()
        .spawn(async move { create_account_and_reload(base_url, request) });
    let state_entity = state_entity.clone();
    let modal_entity = modal_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let error_message = result.as_ref().err().map(|err| format!("{err:#}"));

                state_entity.update(&mut async_cx, |state, cx| {
                    match result {
                        Ok(loaded) => {
                            apply_account_create_reload(state, loaded);
                        }
                        Err(err) => {
                            state.last_error = Some(format!("{err:#}"));
                        }
                    }
                    sync_window_title(state, cx);
                    cx.notify();
                });

                modal_entity.update(&mut async_cx, |modal, cx| {
                    if let Some(message) = error_message {
                        modal.set_status(Some((message, false)), cx);
                    } else {
                        modal.reset(cx);
                    }
                });
            }
        })
        .detach();
}

pub(crate) fn start_account_discovery(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    app_cx: &mut App,
) {
    let email = modal_entity
        .read(app_cx)
        .email_input
        .read(app_cx)
        .text()
        .trim()
        .to_string();
    if email.is_empty() {
        modal_entity.update(app_cx, |modal, cx| {
            modal.set_status(Some(("Enter an email address first.".into(), false)), cx);
        });
        return;
    }
    let wizard = modal_entity.update(app_cx, |modal, cx| {
        modal.discovering = true;
        modal.status = None;
        cx.notify();
        modal.mode == AccountSetupMode::Choice
    });
    let base_url = state_entity.read(app_cx).api_base_url.clone();
    let wizard_email = email.clone();
    let task = app_cx.background_executor().spawn(async move {
        // gpui executor threads have no tokio reactor (WI-5763).
        block_on_tokio(async {
            let client = EmailClient::new(&base_url)?;
            client
                .discover_account(&email)
                .await
                .map_err(anyhow::Error::from)
        })?
    });
    let modal_entity = modal_entity.clone();
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let oauth = modal_entity.update(&mut async_cx, |modal, cx| {
                    modal.discovering = false;
                    let oauth = match result {
                        Ok(response) if wizard => {
                            apply_discovery_wizard(modal, &wizard_email, &response, cx)
                        }
                        Ok(response) => {
                            apply_account_discovery(modal, &response, cx);
                            None
                        }
                        Err(error) => {
                            modal.status = Some((format!("Discovery failed: {error}"), false));
                            None
                        }
                    };
                    cx.notify();
                    oauth
                });
                if let Some(provider) = oauth {
                    async_cx.update(|app_cx| {
                        start_account_setup_oauth(&state_entity, &modal_entity, provider, app_cx);
                    });
                }
            }
        })
        .detach();
}

pub(crate) fn start_account_setup_refresh(
    state_entity: &Entity<NativeAppState>,
    modal_entity: &Entity<AccountSetupModal>,
    app_cx: &mut App,
) {
    if modal_entity.read(app_cx).is_busy() {
        return;
    }

    let base_url = state_entity.read(app_cx).api_base_url.clone();
    modal_entity.update(app_cx, |modal, cx| {
        modal.refreshing = true;
        modal.status = None;
        cx.notify();
    });
    state_entity.update(app_cx, |state, cx| {
        state.last_error = None;
        cx.notify();
    });

    let task = app_cx
        .background_executor()
        .spawn(async move { reload_accounts(base_url) });
    let state_entity = state_entity.clone();
    let modal_entity = modal_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let error_message = result.as_ref().err().map(|err| format!("{err:#}"));
                let loaded_has_accounts = result
                    .as_ref()
                    .map(|loaded| !loaded.accounts.is_empty())
                    .unwrap_or(false);

                if loaded_has_accounts {
                    state_entity.update(&mut async_cx, |state, cx| {
                        if let Ok(loaded) = result {
                            apply_account_create_reload(state, loaded);
                            sync_window_title(state, cx);
                            cx.notify();
                        }
                    });
                }

                modal_entity.update(&mut async_cx, |modal, cx| {
                    if loaded_has_accounts {
                        modal.reset(cx);
                    } else if let Some(message) = error_message.clone() {
                        modal.set_status(Some((message.clone(), false)), cx);
                    } else {
                        modal.set_status(
                            Some(("No authorized account found yet.".to_string(), false)),
                            cx,
                        );
                    }
                });

                if let Some(message) = error_message {
                    state_entity.update(&mut async_cx, |state, cx| {
                        state.last_error = Some(message);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
}

pub(crate) fn authorize_account_setup(
    base_url: String,
    provider: AccountSetupProvider,
) -> Result<String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        let response = match provider {
            AccountSetupProvider::Gmail => client.gmail_authorize().await?,
            AccountSetupProvider::Microsoft => client.microsoft_authorize().await?,
        };
        open_url_in_browser(&response.url)
            .with_context(|| format!("open {} authorization URL", provider.label()))?;
        Ok(response.url)
    })
}

/// How long adding an account waits for the mail server to accept the login.
/// Longer than the server's own 30-second IMAP connect timeout.
const FIRST_SYNC_WAIT: Duration = Duration::from_secs(35);

/// Save the account and start its first sync. If the mail server can't be
/// reached or refuses the login, the account is removed again so the user can
/// correct the form, instead of keeping one that never receives mail.
pub(crate) fn create_account_and_reload(
    base_url: String,
    request: CreateAccount,
) -> Result<NativeAppState> {
    block_on_tokio(async move {
        let client = EmailClient::new(&base_url)?;
        let account = client.create_account(&request).await.with_context(|| {
            format!(
                "create {} account for {}",
                request.provider_type, request.email
            )
        })?;
        // Spawned, so the sync continues once this function stops waiting.
        let mut first_sync = tokio::spawn({
            let client = client.clone();
            let account_id = account.id.clone();
            async move { client.trigger_sync(&account_id).await }
        });
        let deadline = tokio::time::Instant::now() + FIRST_SYNC_WAIT;
        let failure = loop {
            match tokio::time::timeout(Duration::from_millis(500), &mut first_sync).await {
                Ok(Ok(result)) => break result.err(),
                Ok(Err(err)) => return Err(err).context("first sync"),
                Err(_) if tokio::time::Instant::now() >= deadline => break None,
                // Folders mean the login worked; messages arrive as they sync.
                Err(_) => {
                    if !client.list_folders(&account.id).await?.is_empty() {
                        break None;
                    }
                }
            }
        };
        if let Some(err) = failure {
            tracing::warn!("first sync of the new account failed: {err}");
            client
                .delete_account(&account.id)
                .await
                .context("remove the account that could not connect")?;
            return Err(anyhow!(first_sync_error(&err)));
        }
        let mut loaded = load_accounts(&client)
            .await
            .context("reload accounts after creating account")?;
        loaded.api_base_url = base_url;
        Ok(loaded)
    })?
}

/// Explain a failed first sync in terms of the form the user just filled in.
pub(crate) fn first_sync_error(error: &email_client::EmailClientError) -> String {
    let detail = match error {
        email_client::EmailClientError::Api { message, .. } => message.clone(),
        other => other.to_string(),
    };
    let lower = detail.to_ascii_lowercase();
    if lower.contains("login failed") {
        format!(
            "The mail server refused the sign-in. Check the email address and password; \
             many providers need an app password. ({detail})"
        )
    } else if lower.contains("connect failed") || lower.contains("timed out") {
        format!("Couldn't reach the mail server. Check the IMAP host and port. ({detail})")
    } else {
        format!("The mail server connection failed: {detail}")
    }
}

pub(crate) fn reload_accounts(base_url: String) -> Result<NativeAppState> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        let mut loaded = load_accounts(&client).await.context("reload accounts")?;
        loaded.api_base_url = base_url;
        Ok(loaded)
    })
}

pub(crate) fn delete_account_and_reload(
    base_url: String,
    account_id: String,
) -> Result<NativeAppState> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        client
            .delete_account(&account_id)
            .await
            .with_context(|| format!("delete account {account_id}"))?;
        let mut loaded = load_accounts(&client)
            .await
            .with_context(|| "reload accounts after deleting account")?;
        loaded.api_base_url = base_url;
        Ok(loaded)
    })
}

pub(crate) fn apply_account_create_reload(state: &mut NativeAppState, mut loaded: NativeAppState) {
    // A background refresh can list the new account before this runs. With no
    // folder open there is no place to keep, so show the loaded inbox.
    let keep_place = !state.accounts.is_empty() && NativeMessageSource::from_state(state).is_some();
    let theme = state.theme.clone();
    let density = state.density.clone();
    let layout = state.layout;
    let selected_view = state.selected_view.clone();
    let selected_folder = state.selected_folder.clone();
    let selected_label = state.selected_label.clone();
    let selected_message = state.selected_message.clone();
    let selected_message_ids = state.selected_message_ids.clone();
    let selected_full_message = state.selected_full_message.clone();
    let selected_message_resource = state.selected_message_resource.clone();
    let selected_message_labels = state.selected_message_labels.clone();
    let selected_message_labels_resource = state.selected_message_labels_resource.clone();
    let selected_invitation = state.selected_invitation.clone();
    let selected_event = state.selected_event.clone();
    let calendar_week_start = state.calendar_week_start;
    let calendar_events = state.calendar_events.clone();
    let calendar_events_resource = state.calendar_events_resource.clone();
    let calendar_event_links_event = state.calendar_event_links_event.clone();
    let calendar_event_links = state.calendar_event_links.clone();
    let calendar_event_links_resource = state.calendar_event_links_resource.clone();
    let search = state.search.clone();
    let search_event_results = state.search_event_results.clone();
    let messages = state.messages.clone();
    let messages_resource = state.messages_resource.clone();
    let palette = state.palette.clone();
    let sync = state.sync.clone();
    let compose = state.compose.clone();

    loaded.theme = theme;
    loaded.density = density;
    loaded.layout = layout;
    if keep_place {
        loaded.selected_view = selected_view;
        loaded.selected_folder = selected_folder;
        loaded.selected_label = selected_label;
        loaded.selected_message = selected_message;
        loaded.selected_message_ids = selected_message_ids;
        loaded.selected_full_message = selected_full_message;
        loaded.selected_message_resource = selected_message_resource;
        loaded.selected_message_labels = selected_message_labels;
        loaded.selected_message_labels_resource = selected_message_labels_resource;
        loaded.selected_invitation = selected_invitation;
        loaded.selected_event = selected_event;
        loaded.calendar_week_start = calendar_week_start;
        loaded.calendar_events = calendar_events;
        loaded.calendar_events_resource = calendar_events_resource;
        loaded.calendar_event_links_event = calendar_event_links_event;
        loaded.calendar_event_links = calendar_event_links;
        loaded.calendar_event_links_resource = calendar_event_links_resource;
        loaded.search = search;
        loaded.search_event_results = search_event_results;
        loaded.messages = messages;
        loaded.messages_resource = messages_resource;
    } else {
        loaded.selected_view = SelectedView::Mail;
    }
    loaded.palette = palette;
    loaded.sync = sync;
    loaded.compose = compose;
    loaded.modals = ModalStates {
        account_setup_open: false,
        settings_open: false,
        advanced_search_open: false,
    };
    loaded.last_error = None;
    carry_session_state(state, &mut loaded);
    *state = loaded;
}

/// Every account reload builds a fresh `NativeAppState` and swaps it in. Its
/// defaults are "signed out, default preferences", so carry over what a reload
/// must not reset.
pub(crate) fn carry_session_state(current: &NativeAppState, loaded: &mut NativeAppState) {
    NativePreferences::from_state(current).apply_to_state(loaded);
    loaded.auth_required = current.auth_required;
    loaded.first_run_setup = current.first_run_setup;
}

pub(crate) fn apply_initial_account_load(
    state: &mut NativeAppState,
    accounts_request: ResourceRequest,
    messages_request: ResourceRequest,
    mut loaded: NativeAppState,
) -> bool {
    if !state
        .accounts_resource
        .resolve(accounts_request, loaded.accounts.clone())
    {
        return false;
    }
    if !state
        .messages_resource
        .resolve(messages_request, loaded.messages.clone())
    {
        return false;
    }

    let theme = state.theme.clone();
    let density = state.density.clone();
    let layout = state.layout;
    let palette = state.palette.clone();
    let sync = state.sync.clone();

    loaded.theme = theme;
    loaded.density = density;
    loaded.layout = layout;
    loaded.palette = palette;
    loaded.sync = sync;
    loaded.last_error = None;
    carry_session_state(state, &mut loaded);
    *state = loaded;
    true
}

pub(crate) fn reject_initial_account_load(
    state: &mut NativeAppState,
    accounts_request: ResourceRequest,
    messages_request: ResourceRequest,
    err: anyhow::Error,
) -> bool {
    // `{:#}` keeps the whole context chain; `to_string()` is only the outermost
    // "reload accounts" and hid the 401 this function looks for.
    let message = format!("{err:#}");
    let accounts_rejected = state
        .accounts_resource
        .reject(accounts_request, message.clone());
    let messages_rejected = state
        .messages_resource
        .reject(messages_request, message.clone());
    if !accounts_rejected && !messages_rejected {
        return false;
    }

    state.last_error = Some(message);
    if state
        .last_error
        .as_deref()
        .is_some_and(|message| message.contains("API error 401"))
    {
        tracing::info!("stored session was rejected; asking the user to sign in");
        state.auth_required = true;
        state.last_error = None;
        clear_native_auth_token();
    }
    true
}

pub(crate) fn apply_account_delete_reload(
    state: &mut NativeAppState,
    deleted_account_id: &str,
    mut loaded: NativeAppState,
) {
    let theme = state.theme.clone();
    let density = state.density.clone();
    let layout = state.layout;
    let selected_view = state.selected_view.clone();
    let selected_event = state.selected_event.clone();
    let calendar_week_start = state.calendar_week_start;
    let calendar_events = state.calendar_events.clone();
    let calendar_events_resource = state.calendar_events_resource.clone();
    let calendar_event_links_event = state.calendar_event_links_event.clone();
    let calendar_event_links = state.calendar_event_links.clone();
    let calendar_event_links_resource = state.calendar_event_links_resource.clone();
    let palette = state.palette.clone();
    let sync = state.sync.clone();
    let account_setup_open = state.modals.account_setup_open;
    let compose = if state.compose.account_id.as_deref() == Some(deleted_account_id) {
        ComposeState {
            revision: state.compose.revision.saturating_add(1),
            session_generation: state.compose.session_generation.saturating_add(1),
            ..ComposeState::default()
        }
    } else {
        state.compose.clone()
    };

    loaded.theme = theme;
    loaded.density = density;
    loaded.layout = layout;
    loaded.selected_view = selected_view;
    loaded.selected_event = selected_event;
    loaded.calendar_week_start = calendar_week_start;
    loaded.calendar_events = calendar_events;
    loaded.calendar_events_resource = calendar_events_resource;
    loaded.calendar_event_links_event = calendar_event_links_event;
    loaded.calendar_event_links = calendar_event_links;
    loaded.calendar_event_links_resource = calendar_event_links_resource;
    loaded.palette = palette;
    loaded.sync = sync;
    loaded.compose = compose;
    loaded.modals = ModalStates {
        account_setup_open,
        settings_open: false,
        advanced_search_open: false,
    };
    loaded.last_error = None;
    carry_session_state(state, &mut loaded);
    *state = loaded;
}

pub(crate) fn build_manual_account_request(
    draft: AccountSetupFormDraft,
) -> std::result::Result<CreateAccount, String> {
    let name = validate_account_setup_name(&draft.name)?;
    let email = validate_account_setup_email(&draft.email)?;
    let imap_host = validate_account_setup_host(&draft.imap_host, "IMAP host")?;
    let imap_port = parse_account_setup_port(&draft.imap_port, "IMAP")?;
    let smtp_host = validate_account_setup_host(&draft.smtp_host, "SMTP host")?;
    let smtp_port = parse_account_setup_port(&draft.smtp_port, "SMTP")?;
    let mut imap_password = validate_account_setup_password(&draft.imap_password, "IMAP password")?;
    if imap_host.eq_ignore_ascii_case("imap.gmail.com") {
        // Google shows app passwords in groups of four; the spaces (often
        // non-breaking when pasted) are not part of the password.
        imap_password.retain(|c| !c.is_whitespace());
    }
    let smtp_password = if draft.same_password {
        imap_password.clone()
    } else {
        validate_account_setup_password(&draft.smtp_password, "SMTP password")?
    };

    Ok(CreateAccount {
        name,
        email,
        provider_type: "imap".to_string(),
        auth_type: "basic".to_string(),
        oauth_token_json: None,
        host: Some(imap_host),
        port: Some(imap_port),
        use_ssl: draft.imap_use_ssl,
        password: Some(imap_password),
        smtp_host: Some(smtp_host),
        smtp_port: Some(smtp_port),
        smtp_password: Some(smtp_password),
        smtp_security: draft.smtp_security.map(str::to_string),
    })
}

pub(crate) fn discovered_imap_security(security: &str) -> Option<bool> {
    match security.trim().to_ascii_lowercase().as_str() {
        "tls" | "ssl" | "implicit_tls" | "implicit-tls" => Some(true),
        _ => None,
    }
}

/// The SMTP security a discovered candidate asks for, as the server's
/// `smtpSecurity` value; `None` for plaintext or unknown modes.
pub(crate) fn discovered_smtp_security(security: &str) -> Option<&'static str> {
    match security.trim().to_ascii_lowercase().as_str() {
        "tls" | "ssl" | "implicit_tls" | "implicit-tls" => Some("implicit"),
        "starttls" | "start_tls" | "start-tls" => Some("starttls"),
        _ => None,
    }
}

pub(crate) fn build_microsoft_app_password_request(
    draft: AccountSetupFormDraft,
) -> std::result::Result<CreateAccount, String> {
    let name = validate_account_setup_name(&draft.name)?;
    let email = validate_account_setup_email(&draft.email)?;
    let imap_host = validate_account_setup_host(&draft.imap_host, "IMAP host")?;
    let imap_port = parse_account_setup_port(&draft.imap_port, "IMAP")?;
    let smtp_host = validate_account_setup_host(&draft.smtp_host, "SMTP host")?;
    let smtp_port = parse_account_setup_port(&draft.smtp_port, "SMTP")?;
    let password = validate_account_setup_password(&draft.imap_password, "App password")?;

    Ok(CreateAccount {
        name,
        email,
        provider_type: "microsoft365".to_string(),
        auth_type: "app_password".to_string(),
        oauth_token_json: None,
        host: Some(imap_host),
        port: Some(imap_port),
        use_ssl: None,
        password: Some(password.clone()),
        smtp_host: Some(smtp_host),
        smtp_port: Some(smtp_port),
        smtp_password: Some(password),
        smtp_security: None,
    })
}

pub(crate) fn validate_account_setup_name(value: &str) -> std::result::Result<String, String> {
    let value = value.trim().to_string();
    if value.is_empty() {
        Err("Enter a display name.".to_string())
    } else {
        Ok(value)
    }
}

pub(crate) fn validate_account_setup_email(value: &str) -> std::result::Result<String, String> {
    let value = value.trim().to_string();
    if value.is_empty() {
        return Err("Enter an email address.".to_string());
    }
    if !value.contains('@') {
        return Err("Enter a valid email address.".to_string());
    }
    Ok(value)
}

pub(crate) fn validate_account_setup_host(
    value: &str,
    label: &'static str,
) -> std::result::Result<String, String> {
    let value = value.trim().to_string();
    if value.is_empty() {
        Err(format!("Enter a {label}."))
    } else {
        Ok(value)
    }
}

pub(crate) fn validate_account_setup_password(
    value: &str,
    label: &'static str,
) -> std::result::Result<String, String> {
    if value.trim().is_empty() {
        Err(format!("Enter a {label}."))
    } else {
        Ok(value.to_string())
    }
}

pub(crate) fn parse_account_setup_port(
    value: &str,
    label: &'static str,
) -> std::result::Result<i64, String> {
    let port = value
        .trim()
        .parse::<i64>()
        .map_err(|_| format!("{label} port must be a positive whole number."))?;
    if !(1..=65535).contains(&port) {
        return Err(format!("{label} port must be between 1 and 65535."));
    }
    Ok(port)
}

/// Where the email-first wizard goes after server autodiscovery (#64).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiscoveryRoute {
    /// A Google or Microsoft mailbox: hand off to browser OAuth.
    OAuth(AccountSetupProvider),
    /// A basic IMAP/SMTP account with usable discovered settings.
    Basic,
    /// Nothing usable was discovered: the manual form, empty.
    Manual,
}

pub(crate) fn discovered_oauth_provider(provider_type: &str) -> Option<AccountSetupProvider> {
    match provider_type.trim().to_ascii_lowercase().as_str() {
        "gmail" | "google" => Some(AccountSetupProvider::Gmail),
        "microsoft365" | "microsoft" | "outlook" | "office365" => {
            Some(AccountSetupProvider::Microsoft)
        }
        _ => None,
    }
}

pub(crate) fn discovery_route(response: &email_client::DiscoveryResponse) -> DiscoveryRoute {
    if let Some(provider) = response
        .candidates
        .iter()
        .find_map(|candidate| discovered_oauth_provider(&candidate.provider_type))
    {
        return DiscoveryRoute::OAuth(provider);
    }
    if response.candidates.iter().any(|candidate| {
        discovered_imap_security(&candidate.imap.security).is_some()
            && discovered_smtp_security(&candidate.smtp.security).is_some()
    }) {
        DiscoveryRoute::Basic
    } else {
        DiscoveryRoute::Manual
    }
}

/// Apply a wizard discovery result to the modal. Returns the provider to
/// hand off to OAuth, if any; otherwise the modal is now on the manual
/// IMAP/SMTP form, pre-filled where discovery found settings.
pub(crate) fn apply_discovery_wizard(
    modal: &mut AccountSetupModal,
    email: &str,
    response: &email_client::DiscoveryResponse,
    cx: &mut Context<AccountSetupModal>,
) -> Option<AccountSetupProvider> {
    match discovery_route(response) {
        DiscoveryRoute::OAuth(provider) => {
            modal.status = Some((
                format!(
                    "{email} is a {} account; continuing with browser sign-in.",
                    provider.label()
                ),
                true,
            ));
            Some(provider)
        }
        DiscoveryRoute::Basic | DiscoveryRoute::Manual => {
            modal.show_mode(AccountSetupMode::ManualImap, cx);
            modal
                .email_input
                .update(cx, |input, cx| input.set_value(email, cx));
            apply_account_discovery(modal, response, cx);
            None
        }
    }
}

fn apply_account_discovery(
    modal: &mut AccountSetupModal,
    response: &email_client::DiscoveryResponse,
    cx: &mut Context<AccountSetupModal>,
) {
    if let Some(candidate) = response.candidates.iter().find(|candidate| {
        discovered_imap_security(&candidate.imap.security).is_some()
            && discovered_smtp_security(&candidate.smtp.security).is_some()
    }) {
        modal.imap_use_ssl = Some(true);
        modal.smtp_security = discovered_smtp_security(&candidate.smtp.security);
        modal
            .imap_host_input
            .update(cx, |input, cx| input.set_value(&candidate.imap.host, cx));
        modal.imap_port_input.update(cx, |input, cx| {
            input.set_value(candidate.imap.port.to_string(), cx)
        });
        modal
            .smtp_host_input
            .update(cx, |input, cx| input.set_value(&candidate.smtp.host, cx));
        modal.smtp_port_input.update(cx, |input, cx| {
            input.set_value(candidate.smtp.port.to_string(), cx)
        });
        modal.status = Some((format!("Found settings via {}.", candidate.source), true));
    } else {
        modal.imap_use_ssl = None;
        modal.smtp_security = None;
        modal.status = Some((
            if response.candidates.is_empty() {
                "No mail settings were found; enter them manually.".into()
            } else {
                "Discovery found only STARTTLS IMAP or unencrypted settings, which aren't supported; enter details manually.".into()
            },
            false,
        ));
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;
    use email_client::{AccountCandidate, DiscoveryResponse, MailEndpoint};

    fn endpoint_candidate(provider_type: &str, security: &str) -> AccountCandidate {
        AccountCandidate {
            provider_type: provider_type.into(),
            imap: MailEndpoint {
                host: "imap.example.test".into(),
                port: 993,
                security: security.into(),
            },
            smtp: MailEndpoint {
                host: "smtp.example.test".into(),
                port: 465,
                security: security.into(),
            },
            source: "test".into(),
        }
    }

    fn response(candidates: Vec<AccountCandidate>) -> DiscoveryResponse {
        DiscoveryResponse {
            email: "me@example.test".into(),
            domain: "example.test".into(),
            candidates,
        }
    }

    #[test]
    fn discovery_route_prefers_oauth_providers() {
        assert_eq!(
            discovery_route(&response(vec![endpoint_candidate("gmail", "ssl")])),
            DiscoveryRoute::OAuth(AccountSetupProvider::Gmail)
        );
        assert_eq!(
            discovery_route(&response(vec![
                endpoint_candidate("imap", "ssl"),
                endpoint_candidate("microsoft365", "ssl"),
            ])),
            DiscoveryRoute::OAuth(AccountSetupProvider::Microsoft)
        );
        assert_eq!(
            discovery_route(&response(vec![endpoint_candidate("imap", "ssl")])),
            DiscoveryRoute::Basic
        );
        assert_eq!(
            discovery_route(&response(vec![endpoint_candidate("imap", "plain")])),
            DiscoveryRoute::Manual
        );
        assert_eq!(discovery_route(&response(vec![])), DiscoveryRoute::Manual);
    }

    #[gpui::test]
    fn wizard_hands_off_oauth_accounts(cx: &mut gpui::TestAppContext) {
        fluent_test_utils::init_fluent_test(cx);
        let state = cx.new(|_| NativeAppState::default());
        let modal = cx.new(|cx| AccountSetupModal::new(cx, state));
        modal.update(cx, |modal, cx| {
            let provider = apply_discovery_wizard(
                modal,
                "me@gmail.com",
                &response(vec![endpoint_candidate("gmail", "ssl")]),
                cx,
            );
            assert_eq!(provider, Some(AccountSetupProvider::Gmail));
            assert_eq!(modal.mode, AccountSetupMode::Choice);
            assert!(modal.status.as_ref().unwrap().1);
        });
    }

    #[gpui::test]
    fn wizard_prefills_basic_accounts(cx: &mut gpui::TestAppContext) {
        fluent_test_utils::init_fluent_test(cx);
        let state = cx.new(|_| NativeAppState::default());
        let modal = cx.new(|cx| AccountSetupModal::new(cx, state));
        modal.update(cx, |modal, cx| {
            let provider = apply_discovery_wizard(
                modal,
                "me@example.test",
                &response(vec![endpoint_candidate("imap", "ssl")]),
                cx,
            );
            assert_eq!(provider, None);
            assert_eq!(modal.mode, AccountSetupMode::ManualImap);
            assert_eq!(modal.email_input.read(cx).text(), "me@example.test");
            assert_eq!(modal.imap_host_input.read(cx).text(), "imap.example.test");
            assert_eq!(modal.smtp_port_input.read(cx).text(), "465");
            assert_eq!(modal.imap_use_ssl, Some(true));
            assert_eq!(modal.smtp_security, Some("implicit"));
        });
    }

    #[gpui::test]
    fn wizard_falls_back_to_manual_form(cx: &mut gpui::TestAppContext) {
        fluent_test_utils::init_fluent_test(cx);
        let state = cx.new(|_| NativeAppState::default());
        let modal = cx.new(|cx| AccountSetupModal::new(cx, state));
        modal.update(cx, |modal, cx| {
            let provider = apply_discovery_wizard(modal, "me@example.test", &response(vec![]), cx);
            assert_eq!(provider, None);
            assert_eq!(modal.mode, AccountSetupMode::ManualImap);
            assert_eq!(modal.email_input.read(cx).text(), "me@example.test");
            assert_eq!(modal.imap_host_input.read(cx).text(), "");
            assert!(!modal.status.as_ref().unwrap().1);
        });
    }

    #[gpui::test]
    fn discovery_fills_implicit_tls_imap_candidates(cx: &mut gpui::TestAppContext) {
        fluent_test_utils::init_fluent_test(cx);
        let state = cx.new(|_| NativeAppState::default());
        let modal = cx.new(|cx| AccountSetupModal::new(cx, state));
        let candidate = |security: &str| AccountCandidate {
            provider_type: "imap".into(),
            imap: MailEndpoint {
                host: "imap.example.test".into(),
                port: 993,
                security: security.into(),
            },
            smtp: MailEndpoint {
                host: "smtp.example.test".into(),
                port: 465,
                security: security.into(),
            },
            source: "test".into(),
        };
        for security in ["starttls", "plain", "ssl"] {
            modal.update(cx, |modal, cx| {
                let response = DiscoveryResponse {
                    email: "me@example.test".into(),
                    domain: "example.test".into(),
                    candidates: vec![candidate(security)],
                };
                apply_account_discovery(modal, &response, cx);
                let filled = security == "ssl";
                assert_eq!(
                    modal.imap_host_input.read(cx).text(),
                    if filled { "imap.example.test" } else { "" }
                );
                assert_eq!(
                    modal.smtp_host_input.read(cx).text(),
                    if filled { "smtp.example.test" } else { "" }
                );
                assert_eq!(
                    modal.imap_port_input.read(cx).text(),
                    if filled { "993" } else { "" }
                );
                assert_eq!(
                    modal.smtp_port_input.read(cx).text(),
                    if filled { "465" } else { "" }
                );
                assert_eq!(modal.imap_use_ssl, filled.then_some(true));
                assert_eq!(modal.smtp_security, filled.then_some("implicit"));
                let (message, success) = modal.status.as_ref().unwrap();
                assert_eq!(*success, filled);
                if !filled {
                    assert!(message.contains("aren't supported"));
                }
            });
        }
        modal.update(cx, |modal, cx| {
            let mut incompatible = candidate("ssl");
            incompatible.imap.security = "starttls".into();
            let mut compatible = candidate("ssl");
            compatible.imap.host = "compatible.example.test".into();
            apply_account_discovery(
                modal,
                &DiscoveryResponse {
                    email: "me@example.test".into(),
                    domain: "example.test".into(),
                    candidates: vec![candidate("plain"), incompatible, compatible],
                },
                cx,
            );
            assert_eq!(
                modal.imap_host_input.read(cx).text(),
                "compatible.example.test"
            );
        });
        modal.update(cx, |modal, cx| {
            let mut submission = candidate("ssl");
            submission.smtp.port = 587;
            submission.smtp.security = "STARTTLS".into();
            apply_account_discovery(
                modal,
                &DiscoveryResponse {
                    email: "me@example.test".into(),
                    domain: "example.test".into(),
                    candidates: vec![submission],
                },
                cx,
            );
            assert_eq!(modal.smtp_port_input.read(cx).text(), "587");
            assert_eq!(modal.smtp_security, Some("starttls"));
            assert_eq!(modal.imap_use_ssl, Some(true));
        });
    }
}
