//! Opt-in, local-first crash reporting.
//!
//! When the user enables it (default off), a panic hook writes a redacted,
//! structured text report into the app's local crash directory. Nothing is
//! sent over the network and no third-party telemetry is involved.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const REDACTED: &str = "[REDACTED]";
const MAX_REPORTS: usize = 20;
const SENSITIVE_KEYS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "authorization",
    "api_key",
    "apikey",
    "api-key",
    "cookie",
    "credential",
];

static ENABLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_crash_reporting_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
}

pub(crate) fn crash_reporting_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Directory holding local crash reports.
pub(crate) fn crash_dir() -> PathBuf {
    if let Ok(path) = std::env::var("EMAIL_RS_CRASH_DIR") {
        return PathBuf::from(path);
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("APPDATA"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join("email-rs").join("crashes")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join("Library/Application Support/email-rs/crashes")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let base = std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                std::env::var("HOME")
                    .map(|home| PathBuf::from(home).join(".local/share"))
                    .unwrap_or_else(|_| PathBuf::from("."))
            });
        base.join("email-rs").join("crashes")
    }
}

fn is_sensitive_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    SENSITIVE_KEYS.iter().any(|needle| key.contains(needle))
}

fn looks_like_secret(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
    if word.starts_with("eyJ") && word.len() >= 16 {
        return true;
    }
    word.len() >= 32
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

/// Mask tokens, credentials and secret-looking values in free text.
pub(crate) fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut redact_next = false;
    let mut rest = input;
    while !rest.is_empty() {
        let ws_len = rest
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(rest.len());
        out.push_str(&rest[..ws_len]);
        rest = &rest[ws_len..];
        if rest.is_empty() {
            break;
        }
        let word_len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..word_len];
        rest = &rest[word_len..];

        if redact_next {
            if matches!(word.to_ascii_lowercase().as_str(), "bearer" | "basic") {
                out.push_str(word);
                continue;
            }
            redact_next = false;
            out.push_str(REDACTED);
            continue;
        }
        let lower = word.to_ascii_lowercase();
        if lower == "bearer" || lower == "basic" {
            redact_next = true;
            out.push_str(word);
            continue;
        }
        if let Some(pos) = word.find(['=', ':']) {
            let (key, value) = word.split_at(pos);
            let sep = &value[..1];
            let value = &value[1..];
            if is_sensitive_key(key) {
                out.push_str(key);
                out.push_str(sep);
                if value.is_empty() {
                    redact_next = true;
                } else {
                    out.push_str(REDACTED);
                }
                continue;
            }
        }
        if looks_like_secret(word) {
            out.push_str(REDACTED);
        } else {
            out.push_str(word);
        }
    }
    out
}

pub(crate) struct PanicInfoParts<'a> {
    pub(crate) message: &'a str,
    pub(crate) location: Option<&'a str>,
    pub(crate) thread: &'a str,
    pub(crate) backtrace: &'a str,
    pub(crate) timestamp_unix_ms: u128,
}

/// Format a structured, redacted crash report.
pub(crate) fn format_report(parts: &PanicInfoParts<'_>) -> String {
    let report = format!(
        "email-rs crash report\nversion: {}\nos: {} {}\ntimestamp_unix_ms: {}\nthread: {}\nlocation: {}\nmessage: {}\nbacktrace:\n{}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        parts.timestamp_unix_ms,
        parts.thread,
        parts.location.unwrap_or("unknown"),
        parts.message,
        parts.backtrace,
    );
    redact_secrets(&report)
}

/// Write `report` into `dir` only when `enabled`. Returns the written path.
pub(crate) fn write_report(
    dir: &Path,
    enabled: bool,
    timestamp_unix_ms: u128,
    report: &str,
) -> std::io::Result<Option<PathBuf>> {
    if !enabled {
        return Ok(None);
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!(
        "crash-{timestamp_unix_ms:020}-{}.txt",
        std::process::id()
    ));
    std::fs::write(&path, report)?;
    prune_reports(dir, MAX_REPORTS);
    Ok(Some(path))
}

/// Crash report files in `dir`, oldest first.
pub(crate) fn list_reports(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|path| {
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("crash-") && n.ends_with(".txt"))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

fn prune_reports(dir: &Path, keep: usize) {
    let files = list_reports(dir);
    if files.len() > keep {
        for path in &files[..files.len() - keep] {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Delete every local crash report; returns how many were removed.
pub(crate) fn clear_reports(dir: &Path) -> usize {
    list_reports(dir)
        .iter()
        .filter(|path| std::fs::remove_file(path).is_ok())
        .count()
}

/// Contents of the most recent report, if any.
pub(crate) fn latest_report(dir: &Path) -> Option<String> {
    let path = list_reports(dir).pop()?;
    std::fs::read_to_string(path).ok()
}

/// Install the panic hook (chaining the previous one). The hook writes only
/// while crash reporting is enabled.
pub(crate) fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Always log the panic with a backtrace: the Windows build has no
        // console, so the log file is the only place it can be read.
        tracing::error!(
            "panic on thread {:?} at {}: {}\n{}",
            std::thread::current().name().unwrap_or("unnamed"),
            info.location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_default(),
            info.payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_default(),
            std::backtrace::Backtrace::force_capture()
        );
        if crash_reporting_enabled() {
            let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let thread = std::thread::current();
            let report = format_report(&PanicInfoParts {
                message: &message,
                location: location.as_deref(),
                thread: thread.name().unwrap_or("unnamed"),
                backtrace: &backtrace,
                timestamp_unix_ms: now,
            });
            let _ = write_report(&crash_dir(), true, now, &report);
        }
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(message: &str) -> PanicInfoParts<'_> {
        PanicInfoParts {
            message,
            location: Some("src/main.rs:1:2"),
            thread: "main",
            backtrace: "0: foo\n1: bar",
            timestamp_unix_ms: 42,
        }
    }

    #[test]
    fn report_has_structured_fields() {
        let report = format_report(&parts("boom"));
        for field in [
            "email-rs crash report",
            "version: ",
            "os: ",
            "timestamp_unix_ms: 42",
            "thread: main",
            "location: src/main.rs:1:2",
            "message: boom",
            "backtrace:\n0: foo",
        ] {
            assert!(report.contains(field), "missing {field:?} in {report}");
        }
    }

    #[test]
    fn redacts_credentials() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.payload.sig";
        let long = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6";
        let text = format!(
            "Authorization: Bearer abc123 token=xyz password: hunter2 jwt {jwt} key {long} path /home/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/foo-1.0.0/src/lib.rs"
        );
        let out = redact_secrets(&text);
        for leaked in ["abc123", "xyz", "hunter2", jwt, long] {
            assert!(!out.contains(leaked), "leaked {leaked}: {out}");
        }
        assert!(out.contains("token=[REDACTED]"));
        assert!(out.contains("/src/lib.rs"));
        let report = format_report(&parts("failed with token=sekrit"));
        assert!(!report.contains("sekrit"));
    }

    #[test]
    fn disabled_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let crashes = dir.path().join("crashes");
        let written = write_report(&crashes, false, 1, "x").unwrap();
        assert!(written.is_none());
        assert!(!crashes.exists());
    }

    #[test]
    fn enabled_writes_lists_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let crashes = dir.path().join("crashes");
        let path = write_report(&crashes, true, 7, "hello").unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
        assert_eq!(list_reports(&crashes).len(), 1);
        assert_eq!(latest_report(&crashes).as_deref(), Some("hello"));
        assert_eq!(clear_reports(&crashes), 1);
        assert!(list_reports(&crashes).is_empty());
    }

    #[test]
    fn old_reports_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..(MAX_REPORTS as u128 + 5) {
            write_report(dir.path(), true, 1000 + i, "r").unwrap();
        }
        assert_eq!(list_reports(dir.path()).len(), MAX_REPORTS);
    }

    #[test]
    fn default_is_off() {
        assert!(!crate::state::NativePreferences::default().crash_reporting_enabled);
        assert!(!crate::state::NativeAppState::default().crash_reporting_enabled);
    }

    #[test]
    fn preference_round_trips() {
        let mut prefs = crate::state::NativePreferences::default();
        let raw = crate::preferences::serialize_native_preferences(&prefs);
        assert!(raw.contains("crash_reporting_enabled=false"));
        prefs.crash_reporting_enabled = true;
        let raw = crate::preferences::serialize_native_preferences(&prefs);
        assert!(crate::preferences::parse_native_preferences(&raw).crash_reporting_enabled);
    }
}
