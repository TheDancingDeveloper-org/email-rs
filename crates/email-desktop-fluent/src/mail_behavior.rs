//! Behaviour driven by the "Mail behavior" settings: the mark-as-read delay,
//! the reply-all default and new-mail notification rules.

use crate::prelude::*;
use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) const DEFAULT_NOTIFY_INBOX_ONLY: bool = true;

/// Most notifications one refresh may raise, so a large sync cannot flood the
/// desktop.
const MAX_NOTIFICATIONS_PER_REFRESH: usize = 3;

static DEFER_MARK_READ: AtomicBool = AtomicBool::new(false);

/// Mirrors `mark_read_delay_secs > 0` so message loads on background threads
/// know whether the server should leave the message unread.
pub(crate) fn set_defer_mark_read(defer: bool) {
    DEFER_MARK_READ.store(defer, Ordering::Relaxed);
}

pub(crate) fn defer_mark_read() -> bool {
    DEFER_MARK_READ.load(Ordering::Relaxed)
}

/// Opens a message, leaving it unread when a mark-read delay is configured.
pub(crate) async fn open_message(
    client: &EmailClient,
    message_id: &str,
) -> Result<FullMessage, email_client::EmailClientError> {
    if defer_mark_read() {
        client.get_message_unmarked(message_id).await
    } else {
        client.get_message(message_id).await
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingMarkRead {
    pub(crate) message_id: String,
    pub(crate) due: Instant,
}

/// Starts (or keeps) the mark-read timer for a freshly opened message.
pub(crate) fn schedule_mark_read(
    pending: &mut Option<PendingMarkRead>,
    message_id: &str,
    is_read: bool,
    delay_secs: u8,
    now: Instant,
) {
    if is_read || delay_secs == 0 {
        if pending.as_ref().is_some_and(|p| p.message_id == message_id) || is_read {
            *pending = None;
        }
        return;
    }
    if pending.as_ref().is_some_and(|p| p.message_id == message_id) {
        return;
    }
    *pending = Some(PendingMarkRead {
        message_id: message_id.to_string(),
        due: now + Duration::from_secs(clamp_mark_read_delay(delay_secs).into()),
    });
}

/// Returns the message to mark read once its delay has elapsed and it is still
/// the selected, unread message.
pub(crate) fn take_due_mark_read(state: &mut NativeAppState, now: Instant) -> Option<String> {
    let due = state
        .pending_mark_read
        .as_ref()
        .is_some_and(|p| now >= p.due);
    if !due {
        return None;
    }
    let pending = state.pending_mark_read.take()?;
    let still_unread = state.selected_message.as_deref() == Some(pending.message_id.as_str())
        && state
            .selected_full_message
            .as_ref()
            .is_some_and(|message| message.id == pending.message_id && !message.is_read);
    still_unread.then_some(pending.message_id)
}

pub(crate) fn take_due_mark_read_mutation(
    state_entity: &Entity<NativeAppState>,
    app_cx: &mut App,
) -> Option<NativeMessageMutation> {
    state_entity.update(app_cx, |state, cx| {
        let message_id = take_due_mark_read(state, Instant::now())?;
        cx.notify();
        Some(NativeMessageMutation::SetRead {
            message_id,
            is_read: true,
        })
    })
}

/// Bare address from `Name <addr>` or `addr`, lower-cased.
fn bare_address(raw: &str) -> String {
    let raw = raw.trim();
    let inner = match (raw.rfind('<'), raw.rfind('>')) {
        (Some(open), Some(close)) if open < close => &raw[open + 1..close],
        _ => raw,
    };
    inner.trim().to_ascii_lowercase()
}

/// Entries of a stored recipient list: a JSON array of strings, or a plain
/// comma-separated list.
fn split_recipients(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') {
        return trimmed.split(',').map(str::to_string).collect();
    }
    let mut entries = Vec::new();
    let mut current: Option<String> = None;
    let mut escaped = false;
    for ch in trimmed.chars() {
        match (&mut current, ch) {
            (Some(entry), _) if escaped => {
                entry.push(ch);
                escaped = false;
            }
            (Some(_), '\\') => escaped = true,
            (Some(entry), '"') => {
                entries.push(std::mem::take(entry));
                current = None;
            }
            (Some(entry), _) => entry.push(ch),
            (None, '"') => current = Some(String::new()),
            (None, _) => {}
        }
    }
    entries
}

/// Recipients of a reply. A plain reply goes to the sender; reply-all adds the
/// original `To` recipients, minus the user's own addresses and duplicates.
pub(crate) fn reply_recipients(
    sender: String,
    original_to: Option<&str>,
    own_addresses: &[String],
    reply_all: bool,
) -> Vec<String> {
    let mut recipients = vec![sender];
    if !reply_all {
        return recipients;
    }
    let listed: Vec<String> = original_to.map(split_recipients).unwrap_or_default();
    let mut seen: BTreeSet<String> = recipients.iter().map(|r| bare_address(r)).collect();
    let own: BTreeSet<String> = own_addresses.iter().map(|a| bare_address(a)).collect();
    for entry in listed {
        let address = bare_address(&entry);
        if address.is_empty() || own.contains(&address) || !seen.insert(address) {
            continue;
        }
        recipients.push(entry.trim().to_string());
    }
    recipients
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopNotification {
    pub(crate) title: String,
    pub(crate) body: String,
    /// The message to open when the notification is clicked.
    pub(crate) message_id: String,
    pub(crate) account_id: String,
}

/// Notifications for unread messages that appeared between two loads of the
/// same list, according to the notification rules.
pub(crate) fn new_mail_notifications(
    previous: &[Message],
    next: &[Message],
    enabled: bool,
    inbox_only: bool,
    muted_accounts: &BTreeSet<String>,
    folders_by_account: &BTreeMap<String, Vec<Folder>>,
) -> Vec<DesktopNotification> {
    if !enabled || previous.is_empty() {
        return Vec::new();
    }
    let known: BTreeSet<&str> = previous.iter().map(|m| m.id.as_str()).collect();
    next.iter()
        .filter(|message| !message.is_read && !message.is_draft)
        .filter(|message| !known.contains(message.id.as_str()))
        .filter(|message| !muted_accounts.contains(&message.account_id))
        .filter(|message| {
            !inbox_only
                || folders_by_account
                    .get(&message.account_id)
                    .and_then(|folders| folders.iter().find(|f| f.id == message.folder_id))
                    .is_some_and(|folder| folder.special_use.as_deref() == Some("inbox"))
        })
        .take(MAX_NOTIFICATIONS_PER_REFRESH)
        .map(|message| DesktopNotification {
            title: message
                .from_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .or_else(|| message.from_email.clone())
                .unwrap_or_else(|| "New message".to_string()),
            body: message
                .subject
                .clone()
                .filter(|subject| !subject.trim().is_empty())
                .unwrap_or_else(|| "(no subject)".to_string()),
            message_id: message.id.clone(),
            account_id: message.account_id.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, folder: &str, is_read: bool) -> Message {
        Message {
            id: id.into(),
            occurrence_id: id.into(),
            logical_id: id.into(),
            account_id: "acc".into(),
            folder_id: folder.into(),
            uid: 1,
            message_id: None,
            thread_id: None,
            subject: Some(format!("subject {id}")),
            from_name: Some("Ann".into()),
            from_email: Some("ann@example.test".into()),
            to_json: None,
            date: None,
            is_read,
            is_flagged: false,
            is_draft: false,
            has_attachments: false,
            preview: None,
            snoozed_until: None,
        }
    }

    fn folders() -> BTreeMap<String, Vec<Folder>> {
        let folder = |id: &str, special: Option<&str>| Folder {
            id: id.into(),
            account_id: "acc".into(),
            name: id.into(),
            full_path: id.into(),
            special_use: special.map(str::to_string),
            delimiter: None,
            unread_count: 0,
            total_count: 0,
            synced_at: None,
            is_excluded: false,
            is_subscribed: true,
        };
        BTreeMap::from([(
            "acc".to_string(),
            vec![folder("inbox", Some("inbox")), folder("news", None)],
        )])
    }

    #[test]
    fn mark_read_timer_starts_once_and_clears_when_read() {
        let now = Instant::now();
        let mut pending = None;
        schedule_mark_read(&mut pending, "m1", false, 3, now);
        let due = pending.clone().expect("timer set").due;
        assert_eq!(due, now + Duration::from_secs(3));
        // A refresh of the same message must not restart the timer.
        schedule_mark_read(&mut pending, "m1", false, 3, now + Duration::from_secs(2));
        assert_eq!(pending.as_ref().unwrap().due, due);
        // Opening another message replaces it; a read message clears it.
        schedule_mark_read(&mut pending, "m2", false, 3, now);
        assert_eq!(pending.as_ref().unwrap().message_id, "m2");
        schedule_mark_read(&mut pending, "m2", true, 3, now);
        assert!(pending.is_none());
    }

    #[test]
    fn zero_delay_schedules_nothing() {
        let mut pending = None;
        schedule_mark_read(&mut pending, "m1", false, 0, Instant::now());
        assert!(pending.is_none());
    }

    #[test]
    fn due_mark_read_requires_elapsed_delay_and_same_unread_selection() {
        let now = Instant::now();
        let mut state = NativeAppState {
            selected_message: Some("m1".into()),
            ..NativeAppState::default()
        };
        state.pending_mark_read = Some(PendingMarkRead {
            message_id: "m1".into(),
            due: now + Duration::from_secs(5),
        });
        assert_eq!(take_due_mark_read(&mut state, now), None);
        assert!(state.pending_mark_read.is_some(), "not yet due: kept");

        let later = now + Duration::from_secs(6);
        // Selection moved on: dropped without marking.
        state.selected_message = Some("other".into());
        assert_eq!(take_due_mark_read(&mut state, later), None);
        assert!(state.pending_mark_read.is_none());

        // Still selected and unread: fires.
        let full = crate::tests::full_message("m1", "f", false, false);
        state.selected_message = Some("m1".into());
        state.selected_full_message = Some(full);
        state.pending_mark_read = Some(PendingMarkRead {
            message_id: "m1".into(),
            due: now,
        });
        assert_eq!(take_due_mark_read(&mut state, later), Some("m1".into()));
    }

    #[test]
    fn plain_reply_goes_to_sender_only() {
        let to = r#"["me@example.test","bob@example.test"]"#;
        assert_eq!(
            reply_recipients("ann@example.test".into(), Some(to), &[], false),
            vec!["ann@example.test"]
        );
    }

    #[test]
    fn reply_all_adds_other_recipients_without_self_or_duplicates() {
        let to = r#"["Me <me@example.test>","Bob <bob@example.test>","ANN@example.test","bob@example.test"]"#;
        assert_eq!(
            reply_recipients(
                "ann@example.test".into(),
                Some(to),
                &["me@example.test".into()],
                true
            ),
            vec!["ann@example.test", "Bob <bob@example.test>"]
        );
        assert_eq!(
            reply_recipients(
                "ann@example.test".into(),
                Some("me@example.test, carol@example.test"),
                &["ME@example.test".into()],
                true
            ),
            vec!["ann@example.test", "carol@example.test"]
        );
    }

    #[test]
    fn notifications_follow_the_rules() {
        let folders = folders();
        let none = BTreeSet::new();
        let before = vec![message("a", "inbox", true)];
        let after = vec![
            message("a", "inbox", true),
            message("b", "inbox", false),
            message("c", "news", false),
            message("d", "inbox", true),
        ];
        // Master switch off.
        assert!(new_mail_notifications(&before, &after, false, true, &none, &folders).is_empty());
        // Inbox only: just the unread inbox arrival.
        let only_inbox = new_mail_notifications(&before, &after, true, true, &none, &folders);
        assert_eq!(
            only_inbox,
            vec![DesktopNotification {
                title: "Ann".into(),
                body: "subject b".into(),
                message_id: "b".into(),
                account_id: "acc".into(),
            }]
        );
        // All folders: both unread arrivals, read ones never notify.
        assert_eq!(
            new_mail_notifications(&before, &after, true, false, &none, &folders).len(),
            2
        );
        // First load (nothing known yet) never floods.
        assert!(new_mail_notifications(&[], &after, true, false, &none, &folders).is_empty());
        // A muted account never notifies, whatever the folder.
        let muted = BTreeSet::from(["acc".to_string()]);
        assert!(new_mail_notifications(&before, &after, true, false, &muted, &folders).is_empty());
    }
}
