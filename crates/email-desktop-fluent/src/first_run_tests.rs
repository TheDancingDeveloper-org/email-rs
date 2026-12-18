//! Regressions from the first Windows installs (WI-5767): typing, signing in
//! and adding an account must work on a fresh machine.

use super::*;
use email_client::EmailClientError;
use gpui::{KeyBindingContextPredicate, KeyContext};

fn shortcut_fires(keystroke: &str, contexts: &[&str]) -> bool {
    let contexts: Vec<KeyContext> = contexts
        .iter()
        .map(|context| KeyContext::parse(context).unwrap())
        .collect();
    KeyBindingContextPredicate::parse(key_binding_context(keystroke))
        .unwrap()
        .depth_of(&contexts)
        .is_some()
}

#[test]
fn character_shortcuts_never_fire_in_a_text_field() {
    for (keystroke, _) in native_key_binding_specs() {
        if !types_a_character(&keystroke) {
            continue;
        }
        assert!(
            shortcut_fires(&keystroke, &["MailApp", "NativeMessageList"]),
            "{keystroke} should work in the message list"
        );
        for field in ["TextInput", "Textarea", "Searchbox", "TokenInput"] {
            assert!(
                !shortcut_fires(&keystroke, &["MailApp", field]),
                "{keystroke} is swallowed by {field}"
            );
        }
        assert!(
            !shortcut_fires(&keystroke, &["MailApp", "AccountSetupModal", "Button"]),
            "{keystroke} acts behind a dialog"
        );
    }
}

#[test]
fn no_shortcut_fires_on_the_sign_in_screen() {
    for (keystroke, _) in native_key_binding_specs() {
        assert!(
            !shortcut_fires(&keystroke, &["SignIn", "Button"]),
            "{keystroke} acts behind the sign-in screen"
        );
    }
}

#[test]
fn command_shortcuts_still_work_in_a_text_field() {
    assert!(!types_a_character("ctrl-k"));
    assert!(!types_a_character("f6"));
    assert!(types_a_character("g i"));
    assert!(types_a_character("shift-?"));
    assert!(shortcut_fires("ctrl-k", &["MailApp", "TextInput"]));
}

/// The account load replaces the whole state, whose default is signed out, so
/// every successful sign-in went straight back to the sign-in form.
#[test]
fn account_load_keeps_the_session_and_preferences() {
    let mut state = NativeAppState {
        auth_required: false,
        undo_window_secs: 17,
        ..NativeAppState::default()
    };
    state.key_overrides.insert("reply".into(), "ctrl-r".into());
    let accounts = state.accounts_resource.begin_load();
    let messages = state.messages_resource.begin_load();

    assert!(apply_initial_account_load(
        &mut state,
        accounts,
        messages,
        NativeAppState::default(),
    ));

    assert!(!state.auth_required);
    assert_eq!(state.undo_window_secs, 17);
    assert_eq!(
        state.key_overrides.get("reply").map(String::as_str),
        Some("ctrl-r")
    );
}

#[test]
fn adding_an_account_keeps_the_session() {
    let mut state = NativeAppState {
        auth_required: false,
        ..NativeAppState::default()
    };
    apply_account_create_reload(&mut state, NativeAppState::default());
    assert!(!state.auth_required);
}

#[test]
fn first_account_opens_its_inbox_even_if_a_refresh_listed_it_first() {
    let account = Account {
        id: "a1".into(),
        name: "Test".into(),
        email: "a1@example.test".into(),
        provider_type: "imap".into(),
        auth_type: "basic".into(),
        created_at: "2026-12-18T00:00:00Z".into(),
        needs_reauth: false,
        reauth_reason: None,
    };
    let mut state = NativeAppState {
        accounts: vec![account.clone()],
        ..NativeAppState::default()
    };
    let loaded = NativeAppState {
        accounts: vec![account],
        selected_folder: Some("inbox-1".into()),
        ..NativeAppState::default()
    };
    apply_account_create_reload(&mut state, loaded);
    assert_eq!(state.selected_folder.as_deref(), Some("inbox-1"));
}

#[test]
fn pasted_google_app_password_loses_its_spaces() {
    let draft = |imap_host: &str| AccountSetupFormDraft {
        name: "Test".into(),
        email: "test@example.test".into(),
        imap_host: imap_host.into(),
        imap_port: "993".into(),
        imap_password: "abcd efgh\u{a0}ijkl mnop".into(),
        smtp_host: "smtp.example.test".into(),
        smtp_port: "587".into(),
        smtp_password: String::new(),
        same_password: true,
        imap_use_ssl: None,
        smtp_security: None,
    };
    let gmail = build_manual_account_request(draft("imap.gmail.com")).unwrap();
    assert_eq!(gmail.password.as_deref(), Some("abcdefghijklmnop"));
    assert_eq!(gmail.smtp_password.as_deref(), Some("abcdefghijklmnop"));
    let other = build_manual_account_request(draft("imap.example.test")).unwrap();
    assert_eq!(other.password.as_deref(), Some("abcd efgh\u{a0}ijkl mnop"));
}

fn api_error(status: u16, message: &str) -> EmailClientError {
    EmailClientError::Api {
        status: status.try_into().unwrap(),
        message: message.into(),
    }
}

#[test]
fn auth_errors_are_readable_through_added_context() {
    let error = anyhow::Error::from(api_error(401, "invalid username or password"))
        .context("reload accounts");
    assert_eq!(api_error_status(&error), Some(401));
    assert_eq!(native_auth_error(&error), "Wrong username or password.");
    let error = api_error(400, "password must contain at least 12 characters").into();
    assert_eq!(
        native_auth_error(&error),
        "Password must contain at least 12 characters."
    );
}

#[test]
fn first_sync_errors_name_the_field_to_fix() {
    let refused = first_sync_error(&api_error(502, "IMAP login failed: no response"));
    assert!(refused.contains("password"), "{refused}");
    let unreachable = first_sync_error(&api_error(502, "TCP connect failed: refused"));
    assert!(unreachable.contains("IMAP host"), "{unreachable}");
}
