//! Calendar invite card in the reading pane (#87, backed by #65): the
//! server parses the message's `.ics` part and answers RSVPs with an iTIP
//! REPLY.

use crate::prelude::*;
use crate::*;
use email_client::Invitation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RsvpResponse {
    Accepted,
    Tentative,
    Declined,
}

impl RsvpResponse {
    pub(crate) const ALL: [Self; 3] = [Self::Accepted, Self::Tentative, Self::Declined];

    /// The server's `responseStatus` value.
    pub(crate) fn as_param(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Tentative => "TENTATIVE",
            Self::Declined => "DECLINED",
        }
    }

    pub(crate) fn from_param(value: &str) -> Option<Self> {
        match value.trim().to_ascii_uppercase().as_str() {
            "ACCEPTED" => Some(Self::Accepted),
            "TENTATIVE" => Some(Self::Tentative),
            "DECLINED" => Some(Self::Declined),
            _ => None,
        }
    }

    pub(crate) fn button_label(self) -> &'static str {
        match self {
            Self::Accepted => "Accept",
            Self::Tentative => "Tentative",
            Self::Declined => "Decline",
        }
    }

    pub(crate) fn status_label(self) -> &'static str {
        match self {
            Self::Accepted => "Accepted",
            Self::Tentative => "Tentatively accepted",
            Self::Declined => "Declined",
        }
    }

    fn element_id(self) -> &'static str {
        match self {
            Self::Accepted => "invite-rsvp-accept",
            Self::Tentative => "invite-rsvp-tentative",
            Self::Declined => "invite-rsvp-decline",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InviteCardState {
    pub(crate) message_id: String,
    pub(crate) invitation: Invitation,
    /// The signed-in account's address, used to find our attendee row.
    pub(crate) account_email: Option<String>,
    /// The answer the user gave in this session; wins over the parsed status.
    pub(crate) responded: Option<RsvpResponse>,
    pub(crate) pending: Option<RsvpResponse>,
    pub(crate) error: Option<String>,
}

impl InviteCardState {
    pub(crate) fn new(
        message_id: impl Into<String>,
        invitation: Invitation,
        account_email: Option<String>,
    ) -> Self {
        Self {
            message_id: message_id.into(),
            invitation,
            account_email,
            responded: None,
            pending: None,
            error: None,
        }
    }

    /// Our current answer: this session's RSVP, else the attendee's
    /// `PARTSTAT` from the parsed invitation.
    pub(crate) fn current_response(&self) -> Option<RsvpResponse> {
        self.responded.or_else(|| {
            let email = self.account_email.as_deref()?;
            self.invitation
                .attendees
                .iter()
                .find(|attendee| attendee.email.eq_ignore_ascii_case(email))
                .and_then(|attendee| attendee.response_status.as_deref())
                .and_then(RsvpResponse::from_param)
        })
    }

    /// Only `REQUEST` invitations can be answered (the server refuses others).
    pub(crate) fn can_respond(&self) -> bool {
        self.invitation.method.eq_ignore_ascii_case("REQUEST") && self.pending.is_none()
    }

    pub(crate) fn status_text(&self) -> String {
        if let Some(pending) = self.pending {
            return format!("Sending {}...", pending.button_label().to_lowercase());
        }
        match self.current_response() {
            Some(response) => response.status_label().to_string(),
            None if self.invitation.method.eq_ignore_ascii_case("REQUEST") => {
                "Awaiting your response".to_string()
            }
            None => match self.invitation.method.to_ascii_uppercase().as_str() {
                "CANCEL" => "This event was cancelled".to_string(),
                method => format!("Calendar {}", method.to_ascii_lowercase()),
            },
        }
    }

    pub(crate) fn title(&self) -> String {
        self.invitation
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("(untitled event)")
            .to_string()
    }

    pub(crate) fn when_text(&self) -> String {
        invite_time_range(&self.invitation.start_at, &self.invitation.end_at)
    }

    pub(crate) fn organizer_text(&self) -> Option<String> {
        self.invitation
            .organizer
            .as_deref()
            .map(|value| value.trim().trim_start_matches("mailto:").to_string())
            .filter(|value| !value.is_empty())
    }
}

/// Whether the message carries a calendar part worth asking the server about.
pub(crate) fn message_has_calendar_part(message: &FullMessage) -> bool {
    message.attachments.iter().any(|attachment| {
        let content_type = attachment.content_type.to_ascii_lowercase();
        content_type.starts_with("text/calendar")
            || content_type.starts_with("application/ics")
            || attachment.filename.to_ascii_lowercase().ends_with(".ics")
    })
}

fn invite_time_range(start: &str, end: &str) -> String {
    let parse = |value: &str| chrono::DateTime::parse_from_rfc3339(value.trim()).ok();
    match (parse(start), parse(end)) {
        (Some(start), Some(end)) => {
            let start = start.with_timezone(&chrono::Local);
            let end = end.with_timezone(&chrono::Local);
            if start.date_naive() == end.date_naive() {
                format!(
                    "{} - {}",
                    start.format("%a %-d %b %Y, %H:%M"),
                    end.format("%H:%M")
                )
            } else {
                format!(
                    "{} - {}",
                    start.format("%a %-d %b %Y, %H:%M"),
                    end.format("%a %-d %b %Y, %H:%M")
                )
            }
        }
        _ if end.trim().is_empty() || end == start => start.to_string(),
        _ => format!("{start} - {end}"),
    }
}

fn account_email_for_message(state: &NativeAppState, message_id: &str) -> Option<String> {
    let account_id = state
        .selected_full_message
        .as_ref()
        .filter(|message| message.id == message_id)
        .map(|message| message.account_id.clone())?;
    state
        .accounts
        .iter()
        .find(|account| account.id == account_id)
        .map(|account| account.email.clone())
}

/// Store a freshly loaded invitation if the message is still selected.
pub(crate) fn apply_loaded_invitation(
    state: &mut NativeAppState,
    message_id: &str,
    invitation: Invitation,
) -> bool {
    if state.selected_message.as_deref() != Some(message_id) {
        return false;
    }
    let account_email = account_email_for_message(state, message_id);
    state.selected_invitation = Some(InviteCardState::new(message_id, invitation, account_email));
    true
}

/// Mark an RSVP as in flight. Returns false when it cannot be sent.
pub(crate) fn begin_invitation_rsvp(
    state: &mut NativeAppState,
    message_id: &str,
    response: RsvpResponse,
) -> bool {
    let Some(card) = state
        .selected_invitation
        .as_mut()
        .filter(|card| card.message_id == message_id)
    else {
        return false;
    };
    if !card.can_respond() {
        return false;
    }
    card.pending = Some(response);
    card.error = None;
    true
}

pub(crate) fn finish_invitation_rsvp(
    state: &mut NativeAppState,
    message_id: &str,
    response: RsvpResponse,
    result: std::result::Result<(), String>,
) -> bool {
    let Some(card) = state
        .selected_invitation
        .as_mut()
        .filter(|card| card.message_id == message_id && card.pending == Some(response))
    else {
        return false;
    };
    card.pending = None;
    match result {
        Ok(()) => {
            card.responded = Some(response);
            card.error = None;
        }
        Err(error) => card.error = Some(error),
    }
    true
}

pub(crate) fn start_invitation_load(
    state_entity: &Entity<NativeAppState>,
    message_id: &str,
    app_cx: &mut App,
) {
    let message_id = message_id.to_string();
    let base_url = state_entity.read(app_cx).api_base_url.clone();
    let load_id = message_id.clone();
    let task = app_cx.background_executor().spawn(async move {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async move {
            let client = EmailClient::new(&base_url)?;
            client
                .get_invitation(&load_id)
                .await
                .map_err(anyhow::Error::from)
        })
    });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                match task.await {
                    Ok(invitation) => {
                        state_entity.update(&mut async_cx, |state, cx| {
                            if apply_loaded_invitation(state, &message_id, invitation) {
                                cx.notify();
                            }
                        });
                    }
                    // Not every calendar part is an invitation; the card
                    // simply stays hidden.
                    Err(error) => {
                        tracing::debug!("no invitation for message {message_id}: {error}")
                    }
                }
            }
        })
        .detach();
}

pub(crate) fn start_invitation_rsvp(
    state_entity: &Entity<NativeAppState>,
    message_id: &str,
    response: RsvpResponse,
    app_cx: &mut App,
) {
    let message_id = message_id.to_string();
    let Some(base_url) = state_entity.update(app_cx, |state, cx| {
        if !begin_invitation_rsvp(state, &message_id, response) {
            return None;
        }
        cx.notify();
        Some(state.api_base_url.clone())
    }) else {
        return;
    };
    let rsvp_id = message_id.clone();
    let task = app_cx.background_executor().spawn(async move {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async move {
            let client = EmailClient::new(&base_url)?;
            client
                .rsvp_invitation(&rsvp_id, response.as_param())
                .await
                .map(|_| ())
                .map_err(anyhow::Error::from)
        })
    });
    let state_entity = state_entity.clone();
    app_cx
        .spawn(move |async_cx: &mut gpui::AsyncApp| {
            let mut async_cx = async_cx.clone();
            async move {
                let result = task.await.map_err(|error| error.to_string());
                state_entity.update(&mut async_cx, |state, cx| {
                    if finish_invitation_rsvp(state, &message_id, response, result) {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
}

pub(crate) fn reading_invite_card(
    state_entity: &Entity<NativeAppState>,
    state: &NativeAppState,
    message_id: &str,
    cx: &mut Context<ReadingPanePlaceholder>,
) -> Option<gpui::AnyElement> {
    let card = state
        .selected_invitation
        .as_ref()
        .filter(|card| card.message_id == message_id)?;
    let theme = cx.theme();
    let colors = theme.colors.clone();
    let typography = theme.typography;
    let current = card.current_response();
    let can_respond = card.can_respond();
    let is_request = card.invitation.method.eq_ignore_ascii_case("REQUEST");

    let caption = |text: String| {
        div()
            .text_size(px(typography.caption.size))
            .text_color(colors.on_subtle)
            .child(text)
    };

    let mut details = div().flex().flex_col().gap(px(2.0)).child(
        div()
            .text_size(px(typography.body.size))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.on_neutral)
            .child(card.title()),
    );
    details = details.child(caption(card.when_text()));
    if let Some(location) = card
        .invitation
        .location
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        details = details.child(caption(format!("Location: {}", location.trim())));
    }
    if let Some(organizer) = card.organizer_text() {
        details = details.child(caption(format!("Organizer: {organizer}")));
    }
    details = details.child(caption(card.status_text()));

    let mut buttons = div().flex().items_center().gap(px(8.0));
    if is_request {
        for response in RsvpResponse::ALL {
            let appearance = if current == Some(response) {
                ButtonAppearance::Accent
            } else {
                ButtonAppearance::Neutral
            };
            buttons = buttons.child(
                Button::new(response.element_id())
                    .label(response.button_label())
                    .appearance(appearance)
                    .size(ButtonSize::Compact)
                    .disabled(!can_respond)
                    .on_click({
                        let state_entity = state_entity.clone();
                        let message_id = message_id.to_string();
                        move |_, _, app_cx| {
                            start_invitation_rsvp(&state_entity, &message_id, response, app_cx);
                        }
                    }),
            );
        }
    }

    Some(
        div()
            .id("reading-invite-card")
            .mt(px(10.0))
            .p(px(12.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(colors.stroke_neutral)
            .bg(colors.surface)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(details)
            .when(is_request, |card_el| card_el.child(buttons))
            .when_some(card.error.clone(), |card_el, error| {
                card_el.child(
                    div()
                        .text_size(px(typography.caption.size))
                        .text_color(colors.status_error)
                        .child(format!("RSVP failed: {error}")),
                )
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use email_client::InvitationAttendee;

    fn invitation(method: &str, partstat: Option<&str>) -> Invitation {
        Invitation {
            message_id: "m1".into(),
            method: method.into(),
            uid: "uid-1".into(),
            sequence: Some(0),
            summary: Some("Planning".into()),
            description: None,
            location: Some("Room 4".into()),
            start_at: "2026-12-07T09:00:00Z".into(),
            end_at: "2026-12-07T10:00:00Z".into(),
            organizer: Some("mailto:boss@example.test".into()),
            attendees: vec![InvitationAttendee {
                email: "Me@Example.test".into(),
                name: None,
                response_status: partstat.map(str::to_string),
            }],
        }
    }

    fn state_with(invite: Invitation) -> NativeAppState {
        let mut state = NativeAppState {
            selected_message: Some("m1".into()),
            ..NativeAppState::default()
        };
        assert!(apply_loaded_invitation(&mut state, "m1", invite));
        state.selected_invitation.as_mut().unwrap().account_email = Some("me@example.test".into());
        state
    }

    #[test]
    fn invitation_ignored_for_other_message() {
        let mut state = NativeAppState {
            selected_message: Some("m2".into()),
            ..NativeAppState::default()
        };
        assert!(!apply_loaded_invitation(
            &mut state,
            "m1",
            invitation("REQUEST", None)
        ));
        assert!(state.selected_invitation.is_none());
    }

    #[test]
    fn current_response_reads_attendee_partstat() {
        let state = state_with(invitation("REQUEST", Some("tentative")));
        let card = state.selected_invitation.as_ref().unwrap();
        assert_eq!(card.current_response(), Some(RsvpResponse::Tentative));
        assert_eq!(card.status_text(), "Tentatively accepted");
        assert_eq!(card.title(), "Planning");
        assert_eq!(card.organizer_text().as_deref(), Some("boss@example.test"));

        let state = state_with(invitation("REQUEST", Some("NEEDS-ACTION")));
        let card = state.selected_invitation.as_ref().unwrap();
        assert_eq!(card.current_response(), None);
        assert_eq!(card.status_text(), "Awaiting your response");
    }

    #[test]
    fn rsvp_success_records_response() {
        let mut state = state_with(invitation("REQUEST", None));
        assert!(begin_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Accepted
        ));
        let card = state.selected_invitation.as_ref().unwrap();
        assert_eq!(card.pending, Some(RsvpResponse::Accepted));
        assert!(!card.can_respond());
        assert_eq!(card.status_text(), "Sending accept...");
        // A second click while in flight is refused.
        assert!(!begin_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Declined
        ));

        assert!(finish_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Accepted,
            Ok(())
        ));
        let card = state.selected_invitation.as_ref().unwrap();
        assert_eq!(card.pending, None);
        assert_eq!(card.current_response(), Some(RsvpResponse::Accepted));
        assert!(card.can_respond());
    }

    #[test]
    fn rsvp_failure_keeps_previous_response() {
        let mut state = state_with(invitation("REQUEST", Some("ACCEPTED")));
        assert!(begin_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Declined
        ));
        assert!(finish_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Declined,
            Err("offline".into())
        ));
        let card = state.selected_invitation.as_ref().unwrap();
        assert_eq!(card.current_response(), Some(RsvpResponse::Accepted));
        assert_eq!(card.error.as_deref(), Some("offline"));
        // A stale completion for a different answer is ignored.
        assert!(!finish_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Tentative,
            Ok(())
        ));
    }

    #[test]
    fn non_request_methods_cannot_be_answered() {
        let mut state = state_with(invitation("CANCEL", None));
        assert!(!begin_invitation_rsvp(
            &mut state,
            "m1",
            RsvpResponse::Accepted
        ));
        let card = state.selected_invitation.as_ref().unwrap();
        assert_eq!(card.status_text(), "This event was cancelled");
    }

    #[test]
    fn rsvp_params_round_trip() {
        for response in RsvpResponse::ALL {
            assert_eq!(
                RsvpResponse::from_param(response.as_param()),
                Some(response)
            );
        }
    }

    #[test]
    fn calendar_part_detection() {
        let attachment = |content_type: &str, filename: &str| email_types::MessageAttachment {
            id: "a".into(),
            message_id: "m1".into(),
            filename: filename.into(),
            content_type: content_type.into(),
            size_bytes: 1,
            dangerous_or_double_extension: false,
        };
        let mut message = crate::tests::full_message("m1", "inbox", false, false);
        message.attachments = vec![attachment("application/pdf", "a.pdf")];
        assert!(!message_has_calendar_part(&message));
        message.attachments = vec![attachment("text/calendar; method=REQUEST", "invite")];
        assert!(message_has_calendar_part(&message));
        message.attachments = vec![attachment("application/octet-stream", "Invite.ICS")];
        assert!(message_has_calendar_part(&message));
    }
}
