use crate::prelude::*;
use crate::*;

pub(crate) fn start_new_compose(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    let load = state_entity.update(app_cx, |state, cx| {
        let Some(account_id) = state.accounts.first().map(|account| account.id.clone()) else {
            let message = "Add an account before composing a message.".to_string();
            state.compose.error = Some(message.clone());
            state.last_error = Some(message);
            cx.notify();
            return None;
        };

        state.compose = ComposeState {
            open: true,
            mode: Some("compose".to_string()),
            account_id: Some(account_id.clone()),
            revision: state.compose.revision.saturating_add(1),
            session_generation: state.compose.session_generation.saturating_add(1),
            signature_loading: true,
            ..ComposeState::default()
        };
        state.selected_view = SelectedView::Mail;
        state.last_error = None;
        cx.notify();
        Some((
            state.api_base_url.clone(),
            account_id,
            state.compose.revision,
        ))
    });

    if let Some((base_url, account_id, revision)) = load {
        start_compose_signature_load(
            state_entity,
            base_url.clone(),
            account_id.clone(),
            revision,
            app_cx,
        );
        start_compose_identities_load(state_entity, base_url, account_id, revision, app_cx);
    }
}

pub(crate) fn start_reply_draft(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    let load = state_entity.update(app_cx, |state, cx| {
        let Some(seed) = selected_reply_seed(state) else {
            let message = "Select a message before replying.".to_string();
            state.compose.error = Some(message.clone());
            state.last_error = Some(message);
            cx.notify();
            return None;
        };
        let Some(account_id) = selected_account_id(state) else {
            let message = "No account is available for this message.".to_string();
            state.compose.error = Some(message.clone());
            state.last_error = Some(message);
            cx.notify();
            return None;
        };

        let own_addresses: Vec<String> = state
            .accounts
            .iter()
            .filter(|account| account.id == account_id)
            .map(|account| account.email.clone())
            .collect();
        state.compose = ComposeState {
            open: true,
            mode: Some("reply".to_string()),
            account_id: Some(account_id.clone()),
            to: reply_recipients(
                seed.recipients
                    .into_iter()
                    .map(|(value, _)| value)
                    .next()
                    .unwrap_or_default(),
                state
                    .selected_full_message
                    .as_ref()
                    .and_then(|message| message.to.as_deref()),
                &own_addresses,
                state.reply_all_default,
            ),
            subject: Some(reply_subject(selected_subject(state))),
            body: String::new(),
            in_reply_to: selected_in_reply_to(state),
            quoted_text: selected_quote_text(state),
            quoted_from: Some(selected_sender(state)),
            signature_loading: true,
            revision: state.compose.revision.saturating_add(1),
            session_generation: state.compose.session_generation.saturating_add(1),
            ..ComposeState::default()
        };
        state.selected_view = SelectedView::Mail;
        state.last_error = None;
        cx.notify();
        Some((
            state.api_base_url.clone(),
            account_id,
            state.compose.revision,
        ))
    });

    if let Some((base_url, account_id, revision)) = load {
        start_compose_signature_load(
            state_entity,
            base_url.clone(),
            account_id.clone(),
            revision,
            app_cx,
        );
        start_compose_identities_load(state_entity, base_url, account_id, revision, app_cx);
    }
}

pub(crate) fn start_forward_draft(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    let load = state_entity.update(app_cx, |state, cx| {
        if state.selected_message.is_none() {
            let message = "Select a message before forwarding.".to_string();
            state.compose.error = Some(message.clone());
            state.last_error = Some(message);
            cx.notify();
            return None;
        }
        let Some(account_id) = selected_account_id(state) else {
            let message = "No account is available for this message.".to_string();
            state.compose.error = Some(message.clone());
            state.last_error = Some(message);
            cx.notify();
            return None;
        };

        state.compose = ComposeState {
            open: true,
            mode: Some("forward".to_string()),
            account_id: Some(account_id.clone()),
            subject: Some(forward_subject(selected_subject(state))),
            body: selected_forward_body(state),
            quoted_text: selected_quote_text(state),
            quoted_from: Some(selected_sender(state)),
            signature_loading: true,
            revision: state.compose.revision.saturating_add(1),
            session_generation: state.compose.session_generation.saturating_add(1),
            ..ComposeState::default()
        };
        state.selected_view = SelectedView::Mail;
        state.last_error = None;
        cx.notify();
        Some((
            state.api_base_url.clone(),
            account_id,
            state.compose.revision,
        ))
    });

    if let Some((base_url, account_id, revision)) = load {
        start_compose_signature_load(
            state_entity,
            base_url.clone(),
            account_id.clone(),
            revision,
            app_cx,
        );
        start_compose_identities_load(state_entity, base_url, account_id, revision, app_cx);
    }
}

pub(crate) fn start_compose_signature_load(
    state_entity: &Entity<NativeAppState>,
    base_url: String,
    account_id: String,
    revision: u64,
    app_cx: &mut App,
) {
    let task = app_cx.background_executor().spawn(async move {
        load_account_signature(base_url, account_id.clone())
            .map(|signature| (account_id, signature))
    });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                state_entity.update(&mut async_cx, |state, cx| {
                    if state.compose.revision != revision || !state.compose.open {
                        return;
                    }
                    state.compose.signature_loading = false;
                    match result {
                        Ok((account_id, settings)) => {
                            if state.compose.account_id.as_deref() == Some(account_id.as_str()) {
                                state.compose.signature = settings
                                    .signature
                                    .filter(|signature| !signature.trim().is_empty());
                            }
                        }
                        Err(err) => {
                            tracing::warn!("failed to load native compose signature: {err:#}");
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
}

/// The identity to send From: `None` (the account default) unless the user
/// picked another identity that is still offered.
pub(crate) fn selected_send_identity(compose: &ComposeState) -> Option<String> {
    let id = compose.identity_id.as_deref()?;
    if id == email_types::DEFAULT_IDENTITY_ID {
        return None;
    }
    compose
        .identities
        .iter()
        .any(|identity| identity.id == id)
        .then(|| id.to_string())
}

pub(crate) fn set_compose_identity(
    state_entity: &Entity<NativeAppState>,
    identity_id: String,
    app_cx: &mut App,
) {
    state_entity.update(app_cx, |state, cx| {
        select_compose_identity(&mut state.compose, &identity_id);
        cx.notify();
    });
}

/// The signing/encryption scheme chosen in compose (OpenPGP by default).
pub(crate) fn compose_crypto_protocol(compose: &ComposeState) -> SignatureProtocol {
    compose
        .crypto_protocol
        .unwrap_or(SignatureProtocol::Openpgp)
}

/// `cryptoProtocol` for the send request: set only when signing or
/// encrypting, so plain sends stay unchanged on the wire.
pub(crate) fn compose_request_protocol(compose: &ComposeState) -> Option<SignatureProtocol> {
    (compose.crypto_sign || compose.crypto_encrypt).then(|| compose_crypto_protocol(compose))
}

pub(crate) fn toggle_compose_sign(compose: &mut ComposeState) {
    compose.crypto_sign = !compose.crypto_sign;
}

pub(crate) fn toggle_compose_encrypt(compose: &mut ComposeState) {
    compose.crypto_encrypt = !compose.crypto_encrypt;
}

pub(crate) fn set_compose_crypto_protocol(compose: &mut ComposeState, protocol: SignatureProtocol) {
    compose.crypto_protocol = Some(protocol);
}

pub(crate) fn update_compose_crypto(
    state_entity: &Entity<NativeAppState>,
    app_cx: &mut App,
    change: impl FnOnce(&mut ComposeState),
) {
    state_entity.update(app_cx, |state, cx| {
        change(&mut state.compose);
        cx.notify();
    });
}

pub(crate) fn select_compose_identity(compose: &mut ComposeState, identity_id: &str) -> bool {
    if !compose
        .identities
        .iter()
        .any(|identity| identity.id == identity_id)
    {
        return false;
    }
    compose.identity_id = Some(identity_id.to_string());
    true
}

/// Applies a finished identity load; stale results (another compose, or a
/// different account) are ignored.
pub(crate) fn apply_loaded_identities(
    state: &mut NativeAppState,
    revision: u64,
    account_id: &str,
    identities: Vec<Identity>,
) -> bool {
    if state.compose.revision != revision
        || !state.compose.open
        || state.compose.account_id.as_deref() != Some(account_id)
    {
        return false;
    }
    if state
        .compose
        .identity_id
        .as_deref()
        .is_some_and(|id| !identities.iter().any(|identity| identity.id == id))
    {
        state.compose.identity_id = None;
    }
    state.compose.identities = identities;
    true
}

pub(crate) fn start_compose_identities_load(
    state_entity: &Entity<NativeAppState>,
    base_url: String,
    account_id: String,
    revision: u64,
    app_cx: &mut App,
) {
    let task_account = account_id.clone();
    let task = app_cx
        .background_executor()
        .spawn(async move { load_account_identities(base_url, task_account) });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                match task.await {
                    Ok(identities) => {
                        state_entity.update(&mut async_cx, |state, cx| {
                            if apply_loaded_identities(state, revision, &account_id, identities) {
                                cx.notify();
                            }
                        });
                    }
                    Err(err) => {
                        tracing::warn!("failed to load native compose identities: {err:#}");
                    }
                }
            }
        })
        .detach();
}

pub(crate) fn load_account_identities(
    base_url: String,
    account_id: String,
) -> Result<Vec<Identity>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        client
            .list_identities(&account_id)
            .await
            .with_context(|| format!("list identities for {account_id}"))
    })
}

pub(crate) fn load_account_signature(
    base_url: String,
    account_id: String,
) -> Result<AccountSettings> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        client
            .account_settings(&account_id)
            .await
            .with_context(|| format!("get account settings for {account_id}"))
    })
}

pub(crate) fn start_recipient_suggestions_load(
    state_entity: &Entity<NativeAppState>,
    query: String,
    app_cx: &mut App,
) {
    let query = query.trim().to_string();
    let Some((base_url, request)) = state_entity.update(app_cx, |state, cx| {
        if query.len() < 2 {
            clear_recipient_suggestions(&mut state.compose);
            cx.notify();
            return None;
        }

        if state.compose.recipient_suggestions_query.as_deref() == Some(query.as_str())
            && (state.compose.recipient_suggestions_resource.is_loading()
                || state.compose.recipient_suggestions_resource.is_ready())
        {
            return None;
        }

        state.compose.recipient_suggestions_query = Some(query.clone());
        state.compose.recipient_suggestions.clear();
        let request = state.compose.recipient_suggestions_resource.begin_load();
        cx.notify();
        Some((state.api_base_url.clone(), request))
    }) else {
        return;
    };

    let task_query = query.clone();
    let task = app_cx
        .background_executor()
        .spawn(async move { load_recipient_suggestions(base_url, task_query) });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                state_entity.update(&mut async_cx, |state, cx| {
                    match result {
                        Ok(contacts) => {
                            apply_loaded_recipient_suggestions(state, request, &query, contacts);
                        }
                        Err(err) => {
                            reject_recipient_suggestions_load(state, request, &query, err);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
}

pub(crate) fn load_recipient_suggestions(base_url: String, query: String) -> Result<Vec<Contact>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        client
            .suggest_contacts(&query)
            .await
            .with_context(|| format!("suggest contacts for {query}"))
    })
}

pub(crate) fn apply_loaded_recipient_suggestions(
    state: &mut NativeAppState,
    request: ResourceRequest,
    query: &str,
    contacts: Vec<Contact>,
) -> bool {
    if state.compose.recipient_suggestions_query.as_deref() != Some(query) {
        return false;
    }
    if !state
        .compose
        .recipient_suggestions_resource
        .resolve(request, contacts.clone())
    {
        return false;
    }

    state.compose.recipient_suggestions = contacts;
    true
}

pub(crate) fn reject_recipient_suggestions_load(
    state: &mut NativeAppState,
    request: ResourceRequest,
    query: &str,
    err: anyhow::Error,
) -> bool {
    if state.compose.recipient_suggestions_query.as_deref() != Some(query) {
        return false;
    }

    let message = err.to_string();
    if !state
        .compose
        .recipient_suggestions_resource
        .reject(request, message)
    {
        return false;
    }

    state.compose.recipient_suggestions.clear();
    true
}

pub(crate) fn clear_recipient_suggestions(compose: &mut ComposeState) {
    compose.recipient_suggestions_query = None;
    compose.recipient_suggestions.clear();
    compose.recipient_suggestions_resource.reset();
}

pub(crate) fn update_compose_recipients(
    state_entity: &Entity<NativeAppState>,
    field: ComposeRecipientField,
    tokens: Vec<TokenInputToken>,
    app_cx: &mut App,
) {
    let values = tokens
        .into_iter()
        .filter(|token| token.valid)
        .map(|token| token.value.to_string())
        .collect::<Vec<_>>();
    state_entity.update(app_cx, |state, cx| {
        match field {
            ComposeRecipientField::To => state.compose.to = values,
            ComposeRecipientField::Cc => state.compose.cc = values,
            ComposeRecipientField::Bcc => state.compose.bcc = values,
        }
        cx.notify();
    });
}

pub(crate) fn update_compose_subject(
    state_entity: &Entity<NativeAppState>,
    subject: String,
    app_cx: &mut App,
) {
    state_entity.update(app_cx, |state, cx| {
        state.compose.subject = Some(subject);
        state.compose.autosave_dirty = true;
        cx.notify();
    });
    start_draft_autosave(state_entity, app_cx);
}

pub(crate) fn update_compose_body(
    state_entity: &Entity<NativeAppState>,
    body: String,
    app_cx: &mut App,
) {
    state_entity.update(app_cx, |state, cx| {
        state.compose.body = body;
        state.compose.autosave_dirty = true;
        cx.notify();
    });
    start_draft_autosave(state_entity, app_cx);
}

fn start_draft_autosave(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    let Some((base_url, draft_id, request, revision, session_generation)) =
        state_entity.update(app_cx, |state, cx| {
            let request = build_draft_request(state).ok()?;
            state.compose.autosave_dirty = true;
            if !autosave_can_start(state.compose.autosaving) {
                return None;
            }
            state.compose.autosave_dirty = false;
            state.compose.autosaving = true;
            state.compose.notice = Some("Draft saving...".to_string());
            cx.notify();
            Some((
                state.api_base_url.clone(),
                state.compose.draft_id.clone(),
                request,
                state.compose.revision,
                state.compose.session_generation,
            ))
        })
    else {
        return;
    };
    let task = app_cx
        .background_executor()
        .spawn(async move { save_draft_request(base_url, draft_id.as_deref(), request) });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let continue_saving = state_entity.update(&mut async_cx, |state, cx| {
                    if !autosave_reply_is_current(&state.compose, revision, session_generation) {
                        if let Some(orphan) = orphaned_draft_id(&state.compose, &result) {
                            let base_url = state.api_base_url.clone();
                            cx.background_executor()
                                .spawn(async move { delete_draft(base_url, orphan) })
                                .detach();
                        }
                        if state.compose.session_generation == session_generation {
                            state.compose.autosaving = false;
                        }
                        return false;
                    }
                    state.compose.autosaving = false;
                    match result {
                        Ok(response) => {
                            state.compose.draft_id = Some(response.id);
                            state.compose.notice = Some("Draft saved".to_string());
                            state.compose.error = None;
                        }
                        Err(error) => state.compose.error = Some(error.to_string()),
                    }
                    let continue_saving = autosave_needs_follow_up(state.compose.autosave_dirty);
                    cx.notify();
                    continue_saving
                });
                if continue_saving {
                    start_draft_autosave_async(&state_entity, &mut async_cx);
                }
            }
        })
        .detach();
}

fn start_draft_autosave_async(state_entity: &Entity<NativeAppState>, app_cx: &mut gpui::AsyncApp) {
    let Some((base_url, draft_id, request, revision, session_generation)) =
        state_entity.update(app_cx, |state, cx| {
            let request = build_draft_request(state).ok()?;
            if !autosave_can_start(state.compose.autosaving) {
                return None;
            }
            state.compose.autosave_dirty = false;
            state.compose.autosaving = true;
            state.compose.notice = Some("Draft saving...".to_string());
            cx.notify();
            Some((
                state.api_base_url.clone(),
                state.compose.draft_id.clone(),
                request,
                state.compose.revision,
                state.compose.session_generation,
            ))
        })
    else {
        return;
    };
    let task = app_cx
        .background_executor()
        .spawn(async move { save_draft_request(base_url, draft_id.as_deref(), request) });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let continue_saving = state_entity.update(&mut async_cx, |state, cx| {
                    if !autosave_reply_is_current(&state.compose, revision, session_generation) {
                        if let Some(orphan) = orphaned_draft_id(&state.compose, &result) {
                            let base_url = state.api_base_url.clone();
                            cx.background_executor()
                                .spawn(async move { delete_draft(base_url, orphan) })
                                .detach();
                        }
                        if state.compose.session_generation == session_generation {
                            state.compose.autosaving = false;
                        }
                        return false;
                    }
                    state.compose.autosaving = false;
                    match result {
                        Ok(response) => {
                            state.compose.draft_id = Some(response.id);
                            state.compose.notice = Some("Draft saved".to_string());
                            state.compose.error = None;
                        }
                        Err(error) => state.compose.error = Some(error.to_string()),
                    }
                    let continue_saving = autosave_needs_follow_up(state.compose.autosave_dirty);
                    cx.notify();
                    continue_saving
                });
                if continue_saving {
                    start_draft_autosave_async(&state_entity, &mut async_cx);
                }
            }
        })
        .detach();
}

pub(crate) fn save_draft_request(
    base_url: String,
    draft_id: Option<&str>,
    request: DraftRequest,
) -> Result<DraftResponse> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        Ok(match draft_id {
            Some(id) => client.update_draft(id, &request).await?,
            None => client.create_draft(&request).await?,
        })
    })
}

pub(crate) fn build_draft_request(
    state: &NativeAppState,
) -> std::result::Result<DraftRequest, String> {
    let account_id = state
        .compose
        .account_id
        .clone()
        .or_else(|| state.accounts.first().map(|account| account.id.clone()))
        .ok_or_else(|| "No account is available for this draft.".to_string())?;
    Ok(DraftRequest {
        account_id,
        to: normalize_recipients(state.compose.to.clone()),
        cc: normalize_recipients(state.compose.cc.clone()),
        bcc: normalize_recipients(state.compose.bcc.clone()),
        subject: state
            .compose
            .subject
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string(),
        text_body: Some(state.compose.body.clone()),
        html_body: None,
        in_reply_to: state.compose.in_reply_to.clone(),
        attachments: state.compose.attachments.clone(),
    })
}

pub(crate) fn attachment_from_path(path: &Path) -> Result<OutgoingAttachment> {
    const MAX_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("attachment has no valid filename"))?
        .to_string();
    let size = std::fs::metadata(path)
        .with_context(|| format!("stat attachment {}", path.display()))?
        .len();
    if size > MAX_ATTACHMENT_BYTES {
        return Err(anyhow!("attachment exceeds the 25 MiB size limit"));
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("read attachment {}", path.display()))?;
    let content_type = match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" => "text/plain",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "csv" => "text/csv",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
    .to_string();
    Ok(OutgoingAttachment {
        filename,
        content_type,
        content_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

pub(crate) fn add_compose_attachment(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    let Some(path) = rfd::FileDialog::new().set_title("Attach file").pick_file() else {
        return;
    };
    match attachment_from_path(&path) {
        Ok(attachment) => state_entity.update(app_cx, |state, cx| {
            state.compose.attachments.push(attachment);
            state.compose.notice = Some("Attachment added".to_string());
            cx.notify();
        }),
        Err(error) => state_entity.update(app_cx, |state, cx| {
            state.compose.error = Some(error.to_string());
            cx.notify();
        }),
    }
}

pub(crate) fn compose_tokens(values: &[String]) -> Vec<TokenInputToken> {
    values
        .iter()
        .map(|value| TokenInputToken::new(value.clone(), value.clone()))
        .collect()
}

pub(crate) fn start_snooze_from_picker(
    state_entity: &Entity<NativeAppState>,
    snooze_picker: Entity<DateTimePicker>,
    message_id: String,
    app_cx: &mut App,
) {
    let value = snooze_picker
        .read(app_cx)
        .selected_value()
        .unwrap_or_else(default_snooze_value);
    start_snooze_with_value(state_entity, message_id, value, app_cx);
}

pub(crate) fn start_snooze_with_preset(
    state_entity: &Entity<NativeAppState>,
    preset: SnoozePreset,
    message_id: String,
    app_cx: &mut App,
) {
    let value = snooze_preset_value_at(preset, Local::now());
    start_snooze_with_value(state_entity, message_id, value, app_cx);
}

pub(crate) fn start_snooze_with_value(
    state_entity: &Entity<NativeAppState>,
    message_id: String,
    value: DateTimeValue,
    app_cx: &mut App,
) {
    let until = match date_time_value_to_utc_iso(value) {
        Ok(until) => until,
        Err(err) => {
            state_entity.update(app_cx, |state, cx| {
                state.last_error = Some(err.to_string());
                cx.notify();
            });
            return;
        }
    };

    start_message_mutation_and_refresh(
        state_entity,
        NativeMessageMutation::Snooze { message_id, until },
        app_cx,
    );
}

pub(crate) fn start_quick_reply_send(
    state_entity: &Entity<NativeAppState>,
    recipient_input: Entity<TokenInput>,
    quick_reply_input: Entity<Textarea>,
    app_cx: &mut App,
) {
    let recipients = recipient_input
        .read(app_cx)
        .values()
        .iter()
        .filter(|token| token.valid)
        .map(|token| token.value.to_string())
        .collect::<Vec<_>>();
    let body = quick_reply_input.read(app_cx).text().trim().to_string();

    let Some((base_url, request, draft_id)) = state_entity.update(app_cx, |state, cx| {
        match build_quick_reply_request(state, recipients, body) {
            Ok(request) => {
                state.compose.sending = true;
                state.compose.error = None;
                state.compose.notice = None;
                state.last_error = None;
                cx.notify();
                Some((
                    state.api_base_url.clone(),
                    request,
                    state.compose.draft_id.clone(),
                ))
            }
            Err(message) => {
                state.compose.error = Some(message.clone());
                state.last_error = Some(message);
                cx.notify();
                None
            }
        }
    }) else {
        return;
    };

    let delete_base_url = base_url.clone();
    let task = app_cx
        .background_executor()
        .spawn(async move { send_quick_reply(base_url, request) });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let sent = result.is_ok();
                let response = result.as_ref().ok().cloned();
                let error = result.err().map(|err| err.to_string());

                state_entity.update(&mut async_cx, |state, cx| {
                    state.compose.sending = false;
                    if sent {
                        state.pending_send = response.as_ref().and_then(|response| {
                            pending_send_from_response(response, Utc::now(), Instant::now())
                        });
                        state.compose.open = false;
                        state.compose.error = None;
                        state.compose.notice = Some("Reply sent".to_string());
                        state.last_error = None;
                    } else if let Some(error) = error.clone() {
                        state.compose.error = Some(error.clone());
                        state.last_error = Some(error);
                    }
                    cx.notify();
                });

                if sent {
                    if let Some(draft_id) = draft_id_to_delete(draft_id, sent) {
                        let delete_task = async_cx
                            .background_executor()
                            .spawn(async move { delete_draft(delete_base_url, draft_id) });
                        if let Err(error) = delete_task.await {
                            tracing::warn!("failed to delete draft after reply: {error:#}");
                        }
                    }
                    quick_reply_input.update(&mut async_cx, |input, cx| {
                        input.set_value("", cx);
                    });
                    recipient_input.update(&mut async_cx, |input, cx| {
                        input.set_tokens(Vec::<TokenInputToken>::new(), cx);
                    });
                }
            }
        })
        .detach();
}

/// Moves a half-written inline reply into the full composer, keeping its
/// text and any recipients typed in the inline To field.
pub(crate) fn expand_inline_reply(
    state_entity: &Entity<NativeAppState>,
    recipient_input: Entity<TokenInput>,
    quick_reply_input: Entity<Textarea>,
    app_cx: &mut App,
) {
    let to = token_input_values(&recipient_input, app_cx);
    let body = quick_reply_input.read(app_cx).text().to_string();
    start_reply_draft(state_entity, app_cx);
    let carried = state_entity.update(app_cx, |state, cx| {
        let carried = carry_inline_reply(&mut state.compose, to, body);
        cx.notify();
        carried
    });
    if carried {
        quick_reply_input.update(app_cx, |input, cx| input.set_value("", cx));
        recipient_input.update(app_cx, |input, cx| {
            input.set_tokens(Vec::<TokenInputToken>::new(), cx);
        });
    }
}

/// Copies inline-reply text and recipients into a freshly opened reply
/// composer. Does nothing when no composer opened.
pub(crate) fn carry_inline_reply(
    compose: &mut ComposeState,
    to: Vec<String>,
    body: String,
) -> bool {
    if !compose.open {
        return false;
    }
    let to = normalize_recipients(to);
    if !to.is_empty() {
        compose.to = to;
    }
    compose.body = body;
    true
}

pub(crate) fn start_compose_send(
    state_entity: &Entity<NativeAppState>,
    to_input: Entity<TokenInput>,
    cc_input: Entity<TokenInput>,
    bcc_input: Entity<TokenInput>,
    subject_input: Entity<TextInput>,
    body_input: Entity<Textarea>,
    app_cx: &mut App,
) {
    let to = token_input_values(&to_input, app_cx);
    let cc = token_input_values(&cc_input, app_cx);
    let bcc = token_input_values(&bcc_input, app_cx);
    let subject = subject_input.read(app_cx).text().to_string();
    let body = body_input.read(app_cx).text().to_string();

    let Some((base_url, request, draft_id)) = state_entity.update(app_cx, |state, cx| {
        match build_compose_request(state, to, cc, bcc, subject, body) {
            Ok(request) => {
                state.compose.sending = true;
                state.compose.error = None;
                state.compose.notice = None;
                state.last_error = None;
                cx.notify();
                Some((
                    state.api_base_url.clone(),
                    request,
                    state.compose.draft_id.clone(),
                ))
            }
            Err(message) => {
                state.compose.error = Some(message.clone());
                state.last_error = Some(message);
                cx.notify();
                None
            }
        }
    }) else {
        return;
    };

    let delete_base_url = base_url.clone();
    let task = app_cx
        .background_executor()
        .spawn(async move { send_message_request(base_url, request) });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await;
                let sent = result.is_ok();
                let response = result.as_ref().ok().cloned();
                let error = result.err().map(|err| err.to_string());

                state_entity.update(&mut async_cx, |state, cx| {
                    state.compose.sending = false;
                    if sent {
                        reset_compose_state(state, Some("Message sent".to_string()));
                        state.pending_send = response.as_ref().and_then(|response| {
                            pending_send_from_response(response, Utc::now(), Instant::now())
                        });
                        state.last_error = None;
                    } else if let Some(error) = error.clone() {
                        state.compose.error = Some(error.clone());
                        state.last_error = Some(error);
                    }
                    cx.notify();
                });

                if sent {
                    if let Some(draft_id) = draft_id_to_delete(draft_id, sent) {
                        let delete_task = async_cx
                            .background_executor()
                            .spawn(async move { delete_draft(delete_base_url, draft_id) });
                        if let Err(error) = delete_task.await {
                            tracing::warn!("failed to delete draft after send: {error:#}");
                        }
                    }
                    to_input.update(&mut async_cx, |input, cx| {
                        input.set_tokens(Vec::<TokenInputToken>::new(), cx);
                    });
                    cc_input.update(&mut async_cx, |input, cx| {
                        input.set_tokens(Vec::<TokenInputToken>::new(), cx);
                    });
                    bcc_input.update(&mut async_cx, |input, cx| {
                        input.set_tokens(Vec::<TokenInputToken>::new(), cx);
                    });
                    subject_input.update(&mut async_cx, |input, cx| {
                        input.set_value("", cx);
                    });
                    body_input.update(&mut async_cx, |input, cx| {
                        input.set_value("", cx);
                    });
                }
            }
        })
        .detach();
}

pub(crate) fn discard_compose(state_entity: &Entity<NativeAppState>, app_cx: &mut App) {
    state_entity.update(app_cx, |state, cx| {
        if state.compose.open && !state.compose.sending {
            state.compose.discard_pending = true;
        }
        cx.notify();
    });
}

pub(crate) fn resolve_compose_discard(
    state_entity: &Entity<NativeAppState>,
    discard: bool,
    app_cx: &mut App,
) {
    let draft_id = state_entity.update(app_cx, |state, cx| {
        let mut draft_id = None;
        if state.compose.discard_pending && !state.compose.sending {
            if discard {
                draft_id = state.compose.draft_id.clone();
                reset_compose_state(state, None);
                state.last_error = None;
            } else {
                state.compose.discard_pending = false;
            }
        }
        cx.notify();
        draft_id
    });
    if let Some(draft_id) = draft_id {
        let base_url = state_entity.read(app_cx).api_base_url.clone();
        let task = app_cx
            .background_executor()
            .spawn(async move { delete_draft(base_url, draft_id) });
        app_cx
            .spawn(move |_async_cx: &mut gpui::AsyncApp| async move {
                if let Err(error) = task.await {
                    tracing::warn!("failed to delete discarded draft: {error:#}");
                }
            })
            .detach();
    }
}

pub(crate) fn token_input_values(input: &Entity<TokenInput>, app_cx: &App) -> Vec<String> {
    input
        .read(app_cx)
        .values()
        .iter()
        .filter(|token| token.valid)
        .map(|token| token.value.to_string())
        .collect()
}

pub(crate) fn reset_compose_state(state: &mut NativeAppState, notice: Option<String>) {
    let revision = state.compose.revision.saturating_add(1);
    let session_generation = state.compose.session_generation.saturating_add(1);
    state.compose = ComposeState {
        revision,
        session_generation,
        notice,
        ..ComposeState::default()
    };
}

fn autosave_reply_is_current(
    compose: &ComposeState,
    revision: u64,
    session_generation: u64,
) -> bool {
    compose.open && compose.revision == revision && compose.session_generation == session_generation
}

/// A stale autosave reply that created a draft the current compose does not
/// own (send or discard ended its session first) must be deleted.
fn orphaned_draft_id(compose: &ComposeState, result: &Result<DraftResponse>) -> Option<String> {
    let response = result.as_ref().ok()?;
    (compose.draft_id.as_deref() != Some(response.id.as_str())).then(|| response.id.clone())
}

fn autosave_can_start(autosaving: bool) -> bool {
    !autosaving
}

fn autosave_needs_follow_up(dirty: bool) -> bool {
    dirty
}

fn draft_id_to_delete(draft_id: Option<String>, operation_succeeded: bool) -> Option<String> {
    operation_succeeded.then_some(draft_id).flatten()
}

fn delete_draft(base_url: String, draft_id: String) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        EmailClient::new(&base_url)?.delete_draft(&draft_id).await?;
        Ok(())
    })
}

pub(crate) fn send_quick_reply(base_url: String, request: SendRequest) -> Result<SendResponse> {
    send_message_request(base_url, request)
}

pub(crate) fn send_message_request(base_url: String, request: SendRequest) -> Result<SendResponse> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let client = EmailClient::new(&base_url)?;
        Ok(client.send_message(&request).await?)
    })
}

pub(crate) fn build_quick_reply_request(
    state: &NativeAppState,
    recipients: Vec<String>,
    body: String,
) -> std::result::Result<SendRequest, String> {
    let mut body = body.trim().to_string();
    if body.is_empty() {
        return Err("Write a message before sending.".to_string());
    }

    let mode = state.compose.mode.as_deref().unwrap_or("reply");
    if mode == "reply" {
        if let Some(quote) = selected_quote_text(state) {
            body.push_str("\n\n");
            body.push_str(&build_quoted_block(&quote, Some(&selected_sender(state))));
        }
    }
    let mut to = normalize_recipients(recipients);
    if to.is_empty() && mode != "forward" {
        if let Some(email) = selected_from_email(state) {
            to.push(email);
        }
    }
    if to.is_empty() {
        return Err("Add at least one recipient.".to_string());
    }

    let account_id = state
        .compose
        .account_id
        .clone()
        .or_else(|| selected_account_id(state))
        .ok_or_else(|| "No account is available for this message.".to_string())?;
    let subject = state.compose.subject.clone().unwrap_or_else(|| {
        if mode == "forward" {
            forward_subject(selected_subject(state))
        } else {
            reply_subject(selected_subject(state))
        }
    });
    let in_reply_to = if mode == "forward" {
        None
    } else {
        state
            .compose
            .in_reply_to
            .clone()
            .or_else(|| selected_in_reply_to(state))
    };

    Ok(SendRequest {
        account_id,
        to,
        cc: Vec::new(),
        bcc: Vec::new(),
        subject,
        text_body: Some(body),
        html_body: None,
        in_reply_to,
        attachments: state.compose.attachments.clone(),
        send_at: None,
        send_delay_seconds: Some(clamp_undo_window(state.undo_window_secs).into()),
        identity_id: None,
        sign: state.compose.crypto_sign,
        encrypt: state.compose.crypto_encrypt,
        crypto_protocol: compose_request_protocol(&state.compose),
    })
}

pub(crate) fn build_compose_request(
    state: &NativeAppState,
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
    subject: String,
    body: String,
) -> std::result::Result<SendRequest, String> {
    let mode = state.compose.mode.as_deref().unwrap_or("compose");
    if state.compose.signature_loading {
        return Err("Wait for the account signature to load.".to_string());
    }

    let mut to = normalize_recipients(to);
    if to.is_empty() && mode == "reply" {
        if let Some(email) = selected_from_email(state) {
            to.push(email);
        }
    }
    if to.is_empty() {
        return Err("Add at least one recipient.".to_string());
    }

    let text_body = build_compose_text_body(state, mode, body)?;
    let account_id = state
        .compose
        .account_id
        .clone()
        .or_else(|| selected_account_id(state))
        .or_else(|| state.accounts.first().map(|account| account.id.clone()))
        .ok_or_else(|| "No account is available for this message.".to_string())?;
    let subject = subject.trim().to_string();
    let in_reply_to = if mode == "reply" {
        state
            .compose
            .in_reply_to
            .clone()
            .or_else(|| selected_in_reply_to(state))
    } else {
        None
    };

    Ok(SendRequest {
        account_id,
        to,
        cc: normalize_recipients(cc),
        bcc: normalize_recipients(bcc),
        subject,
        text_body: Some(text_body),
        html_body: None,
        in_reply_to,
        attachments: state.compose.attachments.clone(),
        send_at: None,
        send_delay_seconds: Some(clamp_undo_window(state.undo_window_secs).into()),
        identity_id: selected_send_identity(&state.compose),
        sign: state.compose.crypto_sign,
        encrypt: state.compose.crypto_encrypt,
        crypto_protocol: compose_request_protocol(&state.compose),
    })
}

pub(crate) fn build_compose_text_body(
    state: &NativeAppState,
    mode: &str,
    body: String,
) -> std::result::Result<String, String> {
    let mut text_body = body.trim().to_string();
    if text_body.is_empty() {
        return Err("Write a message before sending.".to_string());
    }

    if mode == "reply" {
        if let Some(quote) = state
            .compose
            .quoted_text
            .as_deref()
            .map(str::trim)
            .filter(|quote| !quote.is_empty())
        {
            text_body.push_str("\n\n");
            text_body.push_str(&build_quoted_block(
                quote,
                state.compose.quoted_from.as_deref(),
            ));
        }
    }

    if let Some(signature) = state
        .compose
        .signature
        .as_deref()
        .map(str::trim)
        .filter(|signature| !signature.is_empty())
    {
        text_body.push_str("\n\n-- \n");
        text_body.push_str(signature);
    }

    Ok(text_body)
}

pub(crate) fn build_quoted_block(text: &str, from: Option<&str>) -> String {
    let prefix = from
        .map(str::trim)
        .filter(|from| !from.is_empty())
        .map(|from| format!("{from} wrote:\n"))
        .unwrap_or_else(|| "Original message:\n".to_string());
    format!(
        "{prefix}{}",
        text.lines()
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

pub(crate) fn build_forward_body(text: &str, from: Option<&str>) -> String {
    let header = from
        .map(str::trim)
        .filter(|from| !from.is_empty())
        .map(|from| format!("---------- Forwarded message from {from} ----------\n\n"))
        .unwrap_or_else(|| "---------- Forwarded message ----------\n\n".to_string());
    format!("{header}{}", text.trim())
}

pub(crate) fn selected_reply_seed(state: &NativeAppState) -> Option<NativeDraftSeed> {
    let email = selected_from_email(state)?;
    let label = selected_sender(state);
    Some(NativeDraftSeed {
        recipients: vec![(email, label)],
    })
}

pub(crate) fn selected_account_id(state: &NativeAppState) -> Option<String> {
    state
        .selected_full_message
        .as_ref()
        .map(|message| message.account_id.clone())
        .or_else(|| selected_summary(state).map(|message| message.account_id.clone()))
}

pub(crate) fn selected_in_reply_to(state: &NativeAppState) -> Option<String> {
    state
        .selected_full_message
        .as_ref()
        .and_then(|message| message.message_id.clone())
        .or_else(|| selected_summary(state).and_then(|message| message.message_id.clone()))
}

pub(crate) fn selected_from_email(state: &NativeAppState) -> Option<String> {
    state
        .selected_full_message
        .as_ref()
        .and_then(|message| message.from_email.clone())
        .or_else(|| selected_summary(state).and_then(|message| message.from_email.clone()))
        .map(|email| email.trim().to_string())
        .filter(|email| !email.is_empty())
}

pub(crate) fn selected_sender_email(state: &NativeAppState) -> Option<String> {
    selected_from_email(state)
}

pub(crate) fn selected_forward_body(state: &NativeAppState) -> String {
    let body = selected_quote_text(state).unwrap_or_default();

    if body.is_empty() {
        return String::new();
    }

    build_forward_body(&body, Some(&selected_sender(state)))
}

pub(crate) fn selected_quote_text(state: &NativeAppState) -> Option<String> {
    state
        .selected_full_message
        .as_ref()
        .and_then(|message| message.body.as_ref())
        .and_then(|body| body.text_body.as_ref())
        .or_else(|| selected_summary(state).and_then(|message| message.preview.as_ref()))
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

pub(crate) fn reply_subject(subject: String) -> String {
    if subject.trim_start().to_ascii_lowercase().starts_with("re:") {
        subject
    } else {
        format!("Re: {subject}")
    }
}

pub(crate) fn forward_subject(subject: String) -> String {
    if subject
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("fwd:")
    {
        subject
    } else {
        format!("Fwd: {subject}")
    }
}

pub(crate) fn normalize_recipients(recipients: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    recipients
        .into_iter()
        .map(|recipient| recipient.trim().to_string())
        .filter(|recipient| !recipient.is_empty())
        .filter(|recipient| seen.insert(recipient.to_ascii_lowercase()))
        .collect()
}

pub(crate) fn date_time_value_to_utc_iso(value: DateTimeValue) -> Result<String> {
    let local = Local
        .with_ymd_and_hms(
            value.year,
            value.month.into(),
            value.day.into(),
            value.hour.into(),
            value.minute.into(),
            0,
        )
        .single()
        .ok_or_else(|| anyhow!("invalid local snooze time {}", value.display_value()))?;
    Ok(local.with_timezone(&Utc).to_rfc3339())
}

pub(crate) fn recipient_suggestions(state: &NativeAppState) -> Vec<TokenInputSuggestion> {
    let mut seen = BTreeSet::new();
    let mut suggestions = Vec::new();

    for contact in &state.compose.recipient_suggestions {
        push_recipient_suggestion(
            &mut suggestions,
            &mut seen,
            contact.email.as_str(),
            contact.name.as_deref(),
        );
    }

    for message in &state.messages {
        let Some(email) = message.from_email.as_deref().map(str::trim) else {
            continue;
        };
        push_recipient_suggestion(
            &mut suggestions,
            &mut seen,
            email,
            message.from_name.as_deref(),
        );
    }

    suggestions
}

pub(crate) fn push_recipient_suggestion(
    suggestions: &mut Vec<TokenInputSuggestion>,
    seen: &mut BTreeSet<String>,
    email: &str,
    name: Option<&str>,
) {
    let email = email.trim();
    if email.is_empty() || !seen.insert(email.to_lowercase()) {
        return;
    }

    let label = name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(email)
        .to_string();

    let mut suggestion = TokenInputSuggestion::new(email.to_string(), label.clone());
    if label != email {
        suggestion = suggestion.detail(email.to_string());
    }
    suggestions.push(suggestion);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_and_forward_subjects_are_not_double_prefixed() {
        assert_eq!(reply_subject("Hello".into()), "Re: Hello");
        assert_eq!(reply_subject("  RE: Hello".into()), "  RE: Hello");
        assert_eq!(forward_subject("Hello".into()), "Fwd: Hello");
        assert_eq!(forward_subject("fwd: Hello".into()), "fwd: Hello");
    }

    fn identity(id: &str, email: &str, is_default: bool) -> Identity {
        Identity {
            id: id.to_string(),
            account_id: "a1".to_string(),
            name: if is_default {
                "Me".into()
            } else {
                String::new()
            },
            email: email.to_string(),
            is_default,
            signature: None,
            signature_html: None,
            signature_placement: "below".into(),
        }
    }

    fn open_compose(identities: Vec<Identity>) -> NativeAppState {
        NativeAppState {
            compose: ComposeState {
                open: true,
                mode: Some("compose".into()),
                account_id: Some("a1".into()),
                revision: 3,
                identities,
                ..ComposeState::default()
            },
            ..NativeAppState::default()
        }
    }

    fn built(state: &NativeAppState) -> SendRequest {
        build_compose_request(
            state,
            vec!["x@example.com".into()],
            vec![],
            vec![],
            "Hi".into(),
            "Body".into(),
        )
        .unwrap()
    }

    #[test]
    fn compose_crypto_toggles_flow_into_send_request() {
        let mut state = open_compose(vec![]);
        let plain = built(&state);
        assert!(!plain.sign && !plain.encrypt);
        assert_eq!(plain.crypto_protocol, None);

        toggle_compose_sign(&mut state.compose);
        let signed = built(&state);
        assert!(signed.sign && !signed.encrypt);
        assert_eq!(signed.crypto_protocol, Some(SignatureProtocol::Openpgp));

        toggle_compose_encrypt(&mut state.compose);
        set_compose_crypto_protocol(&mut state.compose, SignatureProtocol::Smime);
        let both = built(&state);
        assert!(both.sign && both.encrypt);
        assert_eq!(both.crypto_protocol, Some(SignatureProtocol::Smime));

        toggle_compose_sign(&mut state.compose);
        toggle_compose_encrypt(&mut state.compose);
        let off = built(&state);
        assert!(!off.sign && !off.encrypt);
        // The protocol choice is remembered but not sent when unused.
        assert_eq!(off.crypto_protocol, None);
        assert_eq!(
            compose_crypto_protocol(&state.compose),
            SignatureProtocol::Smime
        );
    }

    #[test]
    fn draft_request_carries_recipients_body_and_attachments() {
        let mut state = open_compose(vec![]);
        state.compose.to = vec!["to@example.com".into()];
        state.compose.subject = Some(" Subject ".into());
        state.compose.body = "Body".into();
        state.compose.attachments.push(OutgoingAttachment {
            filename: "a.txt".into(),
            content_type: "text/plain".into(),
            content_base64: "YQ==".into(),
        });
        let request = build_draft_request(&state).unwrap();
        assert_eq!(request.subject, "Subject");
        assert_eq!(request.to, vec!["to@example.com"]);
        assert_eq!(request.attachments.len(), 1);
    }

    #[test]
    fn attachment_from_path_encodes_bytes_and_detects_type() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("note.txt");
        std::fs::write(&path, b"hello").unwrap();
        let attachment = attachment_from_path(&path).unwrap();
        assert_eq!(attachment.filename, "note.txt");
        assert_eq!(attachment.content_type, "text/plain");
        assert_eq!(attachment.content_base64, "aGVsbG8=");
    }

    #[test]
    fn autosave_serializes_and_coalesces_edits() {
        assert!(autosave_can_start(false));
        assert!(!autosave_can_start(true));
        assert!(autosave_needs_follow_up(true));
        assert!(!autosave_needs_follow_up(false));
    }

    #[test]
    fn stale_autosave_reply_is_ignored_after_new_compose() {
        let mut state = open_compose(vec![]);
        state.compose.session_generation = 7;
        assert!(autosave_reply_is_current(&state.compose, 3, 7));
        assert!(!autosave_reply_is_current(&state.compose, 2, 7));

        state.compose.session_generation = 8;
        assert!(!autosave_reply_is_current(&state.compose, 3, 7));
    }

    #[test]
    fn stale_create_reply_after_send_or_discard_is_deleted() {
        let created = |id: &str| {
            Ok(DraftResponse {
                id: id.into(),
                occurrence_id: "o".into(),
                logical_id: "l".into(),
                message_id: "m".into(),
                status: "draft".into(),
            })
        };
        let mut state = open_compose(vec![]);
        // Session ended in send/discard while the first create was in flight:
        // no draft is owned, so the created one is an orphan.
        state.compose.draft_id = None;
        assert_eq!(
            orphaned_draft_id(&state.compose, &created("d1")).as_deref(),
            Some("d1")
        );
        // A reply for the draft the compose already owns is not an orphan.
        state.compose.draft_id = Some("d1".into());
        assert_eq!(orphaned_draft_id(&state.compose, &created("d1")), None);
        // Failed saves create nothing to delete.
        let failed: Result<DraftResponse> = Err(anyhow::anyhow!("boom"));
        assert_eq!(orphaned_draft_id(&state.compose, &failed), None);
    }

    #[test]
    fn successful_send_or_discard_deletes_existing_draft_only() {
        assert_eq!(
            draft_id_to_delete(Some("draft-1".into()), true).as_deref(),
            Some("draft-1")
        );
        assert_eq!(draft_id_to_delete(Some("draft-1".into()), false), None);
        assert_eq!(draft_id_to_delete(None, true), None);
    }

    #[test]
    fn send_carries_the_picked_identity_only() {
        let mut state = open_compose(vec![
            identity("default", "me@example.com", true),
            identity("i1", "alias@example.com", false),
        ]);
        assert_eq!(built(&state).identity_id, None);

        assert!(select_compose_identity(&mut state.compose, "i1"));
        assert_eq!(built(&state).identity_id.as_deref(), Some("i1"));

        // The default identity is sent as "omitted", as the server expects.
        assert!(select_compose_identity(&mut state.compose, "default"));
        assert_eq!(built(&state).identity_id, None);
    }

    #[test]
    fn unknown_identity_cannot_be_selected_or_sent() {
        let mut state = open_compose(vec![identity("default", "me@example.com", true)]);
        assert!(!select_compose_identity(&mut state.compose, "ghost"));
        state.compose.identity_id = Some("ghost".into());
        assert_eq!(built(&state).identity_id, None);
    }

    #[test]
    fn loaded_identities_apply_only_to_the_same_open_compose() {
        let list = vec![identity("default", "me@example.com", true)];
        let mut state = open_compose(vec![]);
        assert!(!apply_loaded_identities(&mut state, 2, "a1", list.clone()));
        assert!(!apply_loaded_identities(
            &mut state,
            3,
            "other",
            list.clone()
        ));
        assert!(state.compose.identities.is_empty());
        assert!(apply_loaded_identities(&mut state, 3, "a1", list.clone()));
        assert_eq!(state.compose.identities, list);

        state.compose.open = false;
        assert!(!apply_loaded_identities(&mut state, 3, "a1", vec![]));
    }

    #[test]
    fn a_vanished_identity_selection_falls_back_to_default() {
        let mut state = open_compose(vec![identity("i1", "alias@example.com", false)]);
        state.compose.identity_id = Some("i1".into());
        assert!(apply_loaded_identities(
            &mut state,
            3,
            "a1",
            vec![identity("default", "me@example.com", true)]
        ));
        assert_eq!(state.compose.identity_id, None);
    }

    #[test]
    fn picker_shows_default_until_another_is_chosen() {
        let mut state = open_compose(vec![
            identity("i1", "alias@example.com", false),
            identity("default", "me@example.com", true),
        ]);
        assert_eq!(
            effective_identity_id(&state.compose).as_deref(),
            Some("default")
        );
        select_compose_identity(&mut state.compose, "i1");
        assert_eq!(effective_identity_id(&state.compose).as_deref(), Some("i1"));
        assert_eq!(
            identity_label(&state.compose.identities[1]),
            "Me <me@example.com>"
        );
        assert_eq!(
            identity_label(&state.compose.identities[0]),
            "alias@example.com"
        );
    }
}
