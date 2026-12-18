use lettre::{
    message::{header::ContentType, Attachment, MultiPart, SinglePart},
    transport::smtp::authentication::{Credentials, Mechanism},
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// For XOAUTH2: the OAuth2 access token. For Basic: the password.
    pub password: String,
    pub tls_mode: SmtpTlsMode,
    /// Use XOAUTH2 mechanism (Gmail OAuth2) instead of PLAIN/LOGIN.
    pub xoauth2: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SmtpTlsMode {
    Implicit,
    StartTls,
}

impl SmtpTlsMode {
    /// Parse a stored or requested security value (`implicit`/`ssl`/`tls`
    /// or `starttls`), case-insensitively.
    pub fn parse(value: &str) -> crate::error::Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "implicit" | "ssl" | "tls" | "implicit_tls" | "implicit-tls" => Ok(Self::Implicit),
            "starttls" | "start_tls" | "start-tls" => Ok(Self::StartTls),
            other => Err(crate::error::AppError::Validation(format!(
                "unsupported SMTP security {other:?}; use implicit or starttls"
            ))),
        }
    }

    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Implicit => "implicit",
            Self::StartTls => "starttls",
        }
    }

    /// The mode for a basic account: the stored value when present and
    /// valid, else derived from the port (587 and 25 are STARTTLS; 465 and
    /// any other port keep the historical implicit-TLS default).
    pub fn for_account(stored: Option<&str>, port: u16) -> Self {
        if let Some(mode) = stored.and_then(|value| Self::parse(value).ok()) {
            return mode;
        }
        match port {
            587 | 25 => Self::StartTls,
            _ => Self::Implicit,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundMessage {
    pub from: String,
    pub message_id: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub text_body: Option<String>,
    pub html_body: Option<String>,
    pub in_reply_to: Option<String>,
    pub attachments: Vec<OutboundAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundAttachment {
    pub filename: String,
    pub content_type: String,
    pub content: Vec<u8>,
}

pub(crate) fn build_message(msg: &OutboundMessage) -> Result<Message> {
    let from = msg
        .from
        .parse()
        .map_err(|e: lettre::address::AddressError| AppError::Smtp(e.to_string()))?;

    let mut builder = Message::builder().from(from).subject(&msg.subject);
    if let Some(message_id) = &msg.message_id {
        builder = builder.message_id(Some(format!("<{message_id}>")));
    }

    for to in &msg.to {
        let addr = to
            .parse()
            .map_err(|e: lettre::address::AddressError| AppError::Smtp(e.to_string()))?;
        builder = builder.to(addr);
    }
    for cc in &msg.cc {
        let addr = cc
            .parse()
            .map_err(|e: lettre::address::AddressError| AppError::Smtp(e.to_string()))?;
        builder = builder.cc(addr);
    }
    for bcc in &msg.bcc {
        let addr = bcc
            .parse()
            .map_err(|e: lettre::address::AddressError| AppError::Smtp(e.to_string()))?;
        builder = builder.bcc(addr);
    }

    if let Some(reply_to) = &msg.in_reply_to {
        builder = builder.in_reply_to(reply_to.clone());
    }

    if !msg.attachments.is_empty() {
        let mut mixed = match (&msg.text_body, &msg.html_body) {
            (Some(text), Some(html)) => MultiPart::mixed().multipart(
                MultiPart::alternative()
                    .singlepart(
                        SinglePart::builder()
                            .header(ContentType::TEXT_PLAIN)
                            .body(text.clone()),
                    )
                    .singlepart(
                        SinglePart::builder()
                            .header(ContentType::TEXT_HTML)
                            .body(html.clone()),
                    ),
            ),
            (Some(text), None) => MultiPart::mixed().singlepart(
                SinglePart::builder()
                    .header(ContentType::TEXT_PLAIN)
                    .body(text.clone()),
            ),
            (None, Some(html)) => MultiPart::mixed().singlepart(
                SinglePart::builder()
                    .header(ContentType::TEXT_HTML)
                    .body(html.clone()),
            ),
            (None, None) => return Err(AppError::Smtp("message has no body".to_string())),
        };
        for attachment in &msg.attachments {
            let content_type = ContentType::parse(&attachment.content_type)
                .map_err(|e| AppError::Smtp(format!("invalid attachment content type: {e}")))?;
            mixed = mixed.singlepart(
                Attachment::new(attachment.filename.clone())
                    .body(attachment.content.clone(), content_type),
            );
        }
        return builder
            .multipart(mixed)
            .map_err(|e| AppError::Smtp(e.to_string()));
    }

    match (&msg.text_body, &msg.html_body) {
        (Some(text), Some(html)) => builder
            .multipart(
                MultiPart::alternative()
                    .singlepart(
                        SinglePart::builder()
                            .header(ContentType::TEXT_PLAIN)
                            .body(text.clone()),
                    )
                    .singlepart(
                        SinglePart::builder()
                            .header(ContentType::TEXT_HTML)
                            .body(html.clone()),
                    ),
            )
            .map_err(|e| AppError::Smtp(e.to_string())),
        (Some(text), None) => builder
            .body(text.clone())
            .map_err(|e| AppError::Smtp(e.to_string())),
        (None, Some(html)) => builder
            .header(ContentType::TEXT_HTML)
            .body(html.clone())
            .map_err(|e| AppError::Smtp(e.to_string())),
        (None, None) => Err(AppError::Smtp("message has no body".to_string())),
    }
}

pub async fn send_message(
    config: &SmtpConfig,
    msg: OutboundMessage,
    protection: Option<&crate::crypto::Protection>,
) -> Result<Vec<u8>> {
    let email = build_message(&msg)?;
    let raw_message = match protection {
        Some(protection) => crate::crypto::protect(&email.formatted(), protection)?,
        None => email.formatted(),
    };
    let envelope = email.envelope().clone();

    let creds = Credentials::new(config.username.clone(), config.password.clone());
    let mechanisms = if config.xoauth2 {
        vec![Mechanism::Xoauth2]
    } else {
        vec![Mechanism::Plain, Mechanism::Login]
    };

    let transport = match config.tls_mode {
        SmtpTlsMode::Implicit => AsyncSmtpTransport::<Tokio1Executor>::relay(&config.host)
            .map_err(|e| AppError::Smtp(e.to_string()))?
            .port(config.port)
            .credentials(creds)
            .authentication(mechanisms)
            .build(),
        SmtpTlsMode::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&config.host)
            .map_err(|e| AppError::Smtp(e.to_string()))?
            .port(config.port)
            .credentials(creds)
            .authentication(mechanisms)
            .build(),
    };

    // Send the exact bytes (signed/encrypted MIME must not be re-encoded).
    transport
        .send_raw(&envelope, &raw_message)
        .await
        .map_err(|e| AppError::Smtp(e.to_string()))?;

    Ok(raw_message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_modes_serialize_with_explicit_names() {
        assert_eq!(
            serde_json::to_string(&SmtpTlsMode::Implicit).unwrap(),
            "\"Implicit\""
        );
        assert_eq!(
            serde_json::from_str::<SmtpTlsMode>("\"StartTls\"").unwrap(),
            SmtpTlsMode::StartTls
        );
    }

    #[test]
    fn account_tls_mode_honours_stored_security_then_port() {
        // Discovered STARTTLS on 587 and implicit TLS on 465.
        assert_eq!(
            SmtpTlsMode::for_account(Some("starttls"), 587),
            SmtpTlsMode::StartTls
        );
        assert_eq!(
            SmtpTlsMode::for_account(Some("implicit"), 465),
            SmtpTlsMode::Implicit
        );
        // Stored value wins over the port.
        assert_eq!(
            SmtpTlsMode::for_account(Some("STARTTLS"), 2525),
            SmtpTlsMode::StartTls
        );
        // Legacy accounts with no stored value derive from the port.
        assert_eq!(SmtpTlsMode::for_account(None, 587), SmtpTlsMode::StartTls);
        assert_eq!(SmtpTlsMode::for_account(None, 465), SmtpTlsMode::Implicit);
        assert_eq!(SmtpTlsMode::for_account(None, 2465), SmtpTlsMode::Implicit);
    }

    #[test]
    fn tls_mode_parse_rejects_unknown_values() {
        assert_eq!(SmtpTlsMode::parse("ssl").unwrap(), SmtpTlsMode::Implicit);
        assert!(SmtpTlsMode::parse("plain").is_err());
        assert_eq!(SmtpTlsMode::StartTls.as_db_str(), "starttls");
    }

    #[test]
    fn builds_multipart_message_with_cc_bcc_and_attachment() {
        let message = build_message(&OutboundMessage {
            from: "me@example.test".into(),
            message_id: None,
            to: vec!["to@example.test".into()],
            cc: vec!["cc@example.test".into()],
            bcc: vec!["bcc@example.test".into()],
            subject: "Attachment test".into(),
            text_body: Some("hello".into()),
            html_body: None,
            in_reply_to: Some("<previous@example.test>".into()),
            attachments: vec![OutboundAttachment {
                filename: "report.txt".into(),
                content_type: "text/plain".into(),
                content: b"attachment body".to_vec(),
            }],
        })
        .unwrap();

        let wire = String::from_utf8(message.formatted()).unwrap();
        assert!(wire.contains("Cc: cc@example.test"));
        assert!(message
            .envelope()
            .to()
            .iter()
            .any(|address| address.to_string() == "bcc@example.test"));
        assert!(!wire.contains("Bcc:"));
        assert!(wire.contains("Content-Disposition: attachment"));
        assert!(wire.contains("filename=\"report.txt\""));
    }

    #[test]
    fn formats_stable_message_id_for_provider_draft() {
        let message = build_message(&OutboundMessage {
            from: "me@example.test".into(),
            message_id: Some("draft-stable@example.test".into()),
            to: vec!["you@example.test".into()],
            cc: vec![],
            bcc: vec![],
            subject: "Draft".into(),
            text_body: Some(String::new()),
            html_body: None,
            in_reply_to: None,
            attachments: vec![],
        })
        .unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        assert!(raw.contains("Message-ID: <draft-stable@example.test>"));
    }

    #[test]
    fn sent_message_uses_the_same_message_id_for_imap_lookup() {
        let message = build_message(&OutboundMessage {
            from: "me@example.test".into(),
            message_id: Some("sent-stable@example.test".into()),
            to: vec!["you@example.test".into()],
            cc: vec![],
            bcc: vec![],
            subject: "Sent".into(),
            text_body: Some("hello".into()),
            html_body: None,
            in_reply_to: None,
            attachments: vec![],
        })
        .unwrap();
        assert!(String::from_utf8(message.formatted())
            .unwrap()
            .contains("Message-ID: <sent-stable@example.test>"));
    }
}
