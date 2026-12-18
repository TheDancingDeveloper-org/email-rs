//! OS notification dispatch and the unread badge (#89).
//!
//! Notifications go through a [`NotificationSink`] so the app tick can be
//! driven by a recording sink in headless tests. The OS sink uses platform
//! commands (`notify-send`, PowerShell toasts, `osascript`) rather than a
//! native crate, so nothing extra links into headless CI builds. Where the
//! platform reports a click (`notify-send --wait --action`), the message id is
//! queued and the app tick opens that message.

use crate::prelude::*;
use crate::*;
use std::sync::Mutex;

/// Message ids whose notification the user clicked, drained by the app tick.
static CLICKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) fn push_clicked_notification(message_id: String) {
    if let Ok(mut clicked) = CLICKED.lock() {
        clicked.push(message_id);
    }
}

pub(crate) fn take_clicked_notifications() -> Vec<String> {
    CLICKED
        .lock()
        .map(|mut clicked| std::mem::take(&mut *clicked))
        .unwrap_or_default()
}

/// Where desktop notifications and the unread badge go.
pub(crate) trait NotificationSink {
    fn notify(&mut self, notification: &DesktopNotification) -> Result<()>;
    /// Updates the OS badge (taskbar / tray / dock). The window title badge is
    /// kept by `native_window_title`; this hook is for the platform extras.
    fn set_badge(&mut self, unread: i64);
}

/// The platform sink. Failures (no notification daemon, headless session) are
/// returned, never panicked on.
#[derive(Default)]
pub(crate) struct OsNotificationSink {
    last_badge: Option<i64>,
}

impl NotificationSink for OsNotificationSink {
    fn notify(&mut self, notification: &DesktopNotification) -> Result<()> {
        show_desktop_notification(notification)
    }

    fn set_badge(&mut self, unread: i64) {
        if self.last_badge == Some(unread) {
            return;
        }
        self.last_badge = Some(unread);
        tracing::debug!(unread, "unread badge updated");
    }
}

/// Records every call, for tests.
#[cfg(test)]
#[derive(Default, Debug)]
pub(crate) struct RecordingNotificationSink {
    pub(crate) notifications: Vec<DesktopNotification>,
    pub(crate) badges: Vec<i64>,
}

#[cfg(test)]
impl NotificationSink for RecordingNotificationSink {
    fn notify(&mut self, notification: &DesktopNotification) -> Result<()> {
        self.notifications.push(notification.clone());
        Ok(())
    }

    fn set_badge(&mut self, unread: i64) {
        self.badges.push(unread);
    }
}

/// Sends the queued notifications and the current badge to `sink`.
pub(crate) fn dispatch_notifications(
    sink: &mut dyn NotificationSink,
    notifications: Vec<DesktopNotification>,
    unread: i64,
) {
    for notification in &notifications {
        if let Err(err) = sink.notify(notification) {
            tracing::warn!("desktop notification failed: {err:#}");
        }
    }
    sink.set_badge(unread);
}

/// Unread count for the badge: every folder of every account that is not
/// muted.
pub(crate) fn unread_badge_count(
    folders_by_account: &BTreeMap<String, Vec<Folder>>,
    muted_accounts: &BTreeSet<String>,
) -> i64 {
    folders_by_account
        .iter()
        .filter(|(account_id, _)| !muted_accounts.contains(*account_id))
        .flat_map(|(_, folders)| folders.iter())
        .map(|folder| folder.unread_count.max(0))
        .sum()
}

pub(crate) fn show_desktop_notification(notification: &DesktopNotification) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification {:?} with title {:?}",
            notification.body, notification.title
        );
        Command::new("osascript")
            .args(["-e", &script])
            .spawn()
            .context("launch osascript")?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        background_command("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                WINDOWS_TOAST_SCRIPT,
            ])
            .env("EMAIL_RS_TOAST_TITLE", &notification.title)
            .env("EMAIL_RS_TOAST_BODY", &notification.body)
            .spawn()
            .context("launch powershell toast")?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::process::Stdio;
        // `--wait` with an action prints the action key when the user clicks
        // the notification; a thread waits so the UI never blocks.
        let mut child = Command::new("notify-send")
            .args([
                "--app-name=email-rs",
                "--wait",
                "--action=default=Open",
                "--",
            ])
            .arg(&notification.title)
            .arg(&notification.body)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("launch notify-send")?;
        let message_id = notification.message_id.clone();
        std::thread::spawn(move || {
            let mut out = String::new();
            if let Some(mut stdout) = child.stdout.take() {
                use std::io::Read;
                let _ = stdout.read_to_string(&mut out);
            }
            let _ = child.wait();
            if notification_was_clicked(&out) {
                push_clicked_notification(message_id);
            }
        });
        return Ok(());
    }

    #[allow(unreachable_code)]
    Err(anyhow!(
        "desktop notifications are not supported on this platform"
    ))
}

/// `notify-send --wait` prints the invoked action key on stdout.
pub(crate) fn notification_was_clicked(stdout: &str) -> bool {
    stdout.lines().any(|line| line.trim() == "default")
}

/// Title and body come from the environment, so no message text is ever
/// interpolated into the script.
#[cfg(target_os = "windows")]
const WINDOWS_TOAST_SCRIPT: &str = r#"
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
$t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$n = $t.GetElementsByTagName('text')
$n.Item(0).AppendChild($t.CreateTextNode($env:EMAIL_RS_TOAST_TITLE)) | Out-Null
$n.Item(1).AppendChild($t.CreateTextNode($env:EMAIL_RS_TOAST_BODY)) | Out-Null
$toast = [Windows.UI.Notifications.ToastNotification]::new($t)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('email-rs').Show($toast)
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(account: &str, id: &str, unread: i64) -> Folder {
        Folder {
            id: id.into(),
            account_id: account.into(),
            name: id.into(),
            full_path: id.into(),
            special_use: None,
            delimiter: None,
            unread_count: unread,
            total_count: 0,
            synced_at: None,
            is_excluded: false,
            is_subscribed: true,
        }
    }

    fn note(id: &str) -> DesktopNotification {
        DesktopNotification {
            title: "Ann".into(),
            body: "hi".into(),
            message_id: id.into(),
            account_id: "a".into(),
        }
    }

    #[test]
    fn badge_sums_unread_and_skips_muted_accounts() {
        let folders = BTreeMap::from([
            (
                "a".to_string(),
                vec![folder("a", "in", 3), folder("a", "x", -1)],
            ),
            ("b".to_string(), vec![folder("b", "in", 4)]),
        ]);
        assert_eq!(unread_badge_count(&folders, &BTreeSet::new()), 7);
        let muted = BTreeSet::from(["b".to_string()]);
        assert_eq!(unread_badge_count(&folders, &muted), 3);
        assert_eq!(unread_badge_count(&BTreeMap::new(), &muted), 0);
    }

    #[test]
    fn dispatch_sends_every_notification_then_the_badge() {
        let mut sink = RecordingNotificationSink::default();
        dispatch_notifications(&mut sink, vec![note("m1"), note("m2")], 5);
        assert_eq!(sink.notifications, vec![note("m1"), note("m2")]);
        assert_eq!(sink.badges, vec![5]);
        dispatch_notifications(&mut sink, Vec::new(), 0);
        assert_eq!(sink.notifications.len(), 2);
        assert_eq!(sink.badges, vec![5, 0]);
    }

    #[test]
    fn click_detection_and_queue() {
        assert!(notification_was_clicked("default\n"));
        assert!(!notification_was_clicked(""));
        assert!(!notification_was_clicked("dismissed\n"));
        push_clicked_notification("m9".into());
        assert!(take_clicked_notifications().contains(&"m9".to_string()));
    }
}
