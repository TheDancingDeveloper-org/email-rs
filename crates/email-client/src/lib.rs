use chrono::{DateTime, Utc};
use email_types::{
    Account, AccountSettings, ActionInput, AddLinkBody, AddLinkResponse, AuthClientKind,
    AuthCredentials, AuthIdentity, AuthSession, AuthorizeResponse, BulkRequest, BulkResponse,
    CalendarEvent, CancelOutboxResponse, ConditionField, ConditionGroup, Contact, CreateAccount,
    CreateFolder, CreateIdentity, CreateLabelBody, CreateWebhook, CryptoKey, DraftRequest,
    DraftResponse, EventLink, Folder, FullMessage, Identity, ImportCryptoKey, Label, MatchMode,
    Message, MessageAttachment, MoveMessageRequest, MoveMessageResponse, OutboxItem, PatchFolder,
    PatchMessageRequest, RenameFolder, RuleDto, SearchResponse, SendRequest, SendResponse,
    SnoozeRequest, StatusResponse, SuggestResponse, SyncEvent, UpdateAccount, UpdateLabelBody,
    UpdateWebhook, VacationSettings, VacationStatus,
};
use reqwest::{Method, StatusCode, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};
use thiserror::Error;

static DEFAULT_BEARER_TOKEN: OnceLock<RwLock<Option<String>>> = OnceLock::new();

pub fn set_default_bearer_token(token: Option<String>) {
    *DEFAULT_BEARER_TOKEN
        .get_or_init(|| RwLock::new(None))
        .write()
        .expect("bearer token lock") = token;
}

/// Whether a session token is set, i.e. authenticated calls can succeed.
pub fn has_default_bearer_token() -> bool {
    default_bearer_token().is_some()
}

fn default_bearer_token() -> Option<String> {
    DEFAULT_BEARER_TOKEN
        .get_or_init(|| RwLock::new(None))
        .read()
        .expect("bearer token lock")
        .clone()
}

pub type Result<T> = std::result::Result<T, EmailClientError>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailEndpoint {
    pub host: String,
    pub port: u16,
    pub security: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountCandidate {
    pub provider_type: String,
    pub imap: MailEndpoint,
    pub smtp: MailEndpoint,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryResponse {
    pub email: String,
    pub domain: String,
    pub candidates: Vec<AccountCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub message_id: String,
    pub method: String,
    pub uid: String,
    pub sequence: Option<i64>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: String,
    pub end_at: String,
    pub organizer: Option<String>,
    pub attendees: Vec<InvitationAttendee>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvitationAttendee {
    pub email: String,
    pub name: Option<String>,
    pub response_status: Option<String>,
}

#[derive(Debug, Error)]
pub enum EmailClientError {
    #[error("invalid base URL: {0}")]
    Url(#[from] url::ParseError),
    #[error("request failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("API error {status}: {message}")]
    Api { status: StatusCode, message: String },
    #[error("invalid sync event: {0}")]
    SyncEvent(#[from] serde_json::Error),
    #[error("transfer cancelled")]
    Cancelled,
}

/// Credential owned by one client. A wasm host must pass this instead of
/// [`set_default_bearer_token`], which is process-wide and not available
/// when several instances share a JS worker.
///
/// [`EmailClient::with_credential`] replaces the token the client copied
/// from the process default at construction. Passing
/// [`ClientCredential::anonymous`] (or [`ClientCredential::none`], the same
/// value) clears that default, so the client sends no `Authorization` header.
#[derive(Clone, Default)]
pub struct ClientCredential {
    bearer_token: Option<String>,
}

impl std::fmt::Debug for ClientCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientCredential")
            .field(
                "bearer_token",
                &self.bearer_token.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl ClientCredential {
    pub fn bearer(token: impl Into<String>) -> Self {
        Self {
            bearer_token: Some(token.into()),
        }
    }

    /// No bearer token. [`EmailClient::with_credential`] with this value
    /// clears a process default the client picked up at construction.
    pub fn anonymous() -> Self {
        Self { bearer_token: None }
    }

    /// Alias of [`Self::anonymous`].
    pub fn none() -> Self {
        Self::anonymous()
    }
}

/// True for an `https` URL, or an `http` URL whose host is loopback
/// (`localhost`, `127.0.0.0/8`, `::1`).
pub fn is_https_or_loopback(url: &Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(domain)) => domain == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// reqwest keeps the `Authorization` header across a same-host redirect,
/// so an https -> http redirect would send the bearer token in the clear.
/// Follow a redirect only to https, or to http on loopback.
#[cfg(not(target_arch = "wasm32"))]
fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if !is_https_or_loopback(attempt.url()) {
            let refused = format!("refused redirect to non-https URL {}", attempt.url());
            attempt.error(refused)
        } else if attempt.previous().len() >= 10 {
            attempt.error("too many redirects")
        } else {
            attempt.follow()
        }
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn default_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(redirect_policy())
        .build()
        .expect("reqwest client builds")
}

// The browser follows redirects itself; reqwest has no policy on wasm.
#[cfg(target_arch = "wasm32")]
fn default_http_client() -> reqwest::Client {
    reqwest::Client::new()
}

#[derive(Clone)]
pub struct EmailClient {
    base_url: Url,
    http: reqwest::Client,
    bearer_token: Option<String>,
}

impl EmailClient {
    pub fn new(base_url: impl AsRef<str>) -> Result<Self> {
        Ok(Self {
            base_url: Url::parse(base_url.as_ref())?,
            http: default_http_client(),
            bearer_token: default_bearer_token(),
        })
    }

    pub fn with_http(base_url: impl AsRef<str>, http: reqwest::Client) -> Result<Self> {
        Ok(Self {
            base_url: Url::parse(base_url.as_ref())?,
            http,
            bearer_token: default_bearer_token(),
        })
    }

    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(token.into());
        self
    }

    /// Per-instance credential. Unlike [`set_default_bearer_token`], this
    /// never writes process state, so two clients (and a wasm instance)
    /// cannot clobber each other.
    ///
    /// This replaces the token copied from the process default.
    /// `with_credential(ClientCredential::none())` (and
    /// [`ClientCredential::anonymous`]) clears that default: the client
    /// then sends no `Authorization` header.
    pub fn with_credential(mut self, credential: ClientCredential) -> Self {
        self.bearer_token = credential.bearer_token;
        self
    }

    pub fn bearer_token(&self) -> Option<&str> {
        self.bearer_token.as_deref()
    }

    pub async fn login(&self, username: &str, password: &str) -> Result<AuthSession> {
        self.auth_session(
            Method::POST,
            "app-auth/login",
            &AuthCredentials {
                username: username.to_string(),
                password: password.to_string(),
                client: AuthClientKind::Bearer,
            },
        )
        .await
    }

    pub async fn bootstrap(&self, username: &str, password: &str) -> Result<AuthSession> {
        self.auth_session(
            Method::POST,
            "app-auth/bootstrap",
            &AuthCredentials {
                username: username.to_string(),
                password: password.to_string(),
                client: AuthClientKind::Bearer,
            },
        )
        .await
    }

    pub async fn identity(&self) -> Result<AuthIdentity> {
        self.get("app-auth/me", &[]).await
    }

    pub async fn refresh_session(&self) -> Result<AuthSession> {
        self.auth_session(Method::POST, "app-auth/refresh", &serde_json::json!({}))
            .await
    }

    pub async fn logout(&self) -> Result<StatusResponse> {
        self.request(Method::POST, "app-auth/logout").await
    }

    pub fn endpoint_url(&self, path: &str) -> Url {
        self.endpoint_url_with_query(path, &[])
    }

    pub fn endpoint_url_with_query(&self, path: &str, query: &[(&str, String)]) -> Url {
        let mut url = self.base_url.clone();
        let base = url.path().trim_end_matches('/');
        let path = path.trim_start_matches('/');
        url.set_path(&format!("{base}/api/v1/{path}"));
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        url
    }

    pub fn advanced_search_url(&self, group: &ConditionGroup) -> Option<Url> {
        let params = advanced_search_params(group);
        if params.is_empty() {
            return None;
        }
        let query = params
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect::<Vec<_>>();
        Some(self.endpoint_url_with_query("search", &query))
    }

    pub fn sync_events_url(&self) -> Url {
        self.endpoint_url("events")
    }

    pub async fn list_accounts(&self) -> Result<Vec<Account>> {
        self.get("accounts", &[]).await
    }

    pub async fn create_account(&self, body: &CreateAccount) -> Result<Account> {
        self.json(Method::POST, "accounts", body).await
    }

    pub async fn discover_account(&self, email: &str) -> Result<DiscoveryResponse> {
        self.json(
            Method::POST,
            "accounts/discover",
            &serde_json::json!({ "email": email }),
        )
        .await
    }

    pub async fn get_invitation(&self, message_id: &str) -> Result<Invitation> {
        self.get(&format!("messages/{message_id}/invitation"), &[])
            .await
    }

    pub async fn rsvp_invitation(
        &self,
        message_id: &str,
        response_status: &str,
    ) -> Result<serde_json::Value> {
        self.json(
            Method::POST,
            &format!("messages/{message_id}/invitation/rsvp"),
            &serde_json::json!({ "responseStatus": response_status }),
        )
        .await
    }

    pub async fn unsubscribe_message(&self, message_id: &str) -> Result<serde_json::Value> {
        self.json(
            Method::POST,
            &format!("messages/{message_id}/unsubscribe"),
            &serde_json::json!({}),
        )
        .await
    }

    pub async fn update_account(&self, id: &str, body: &UpdateAccount) -> Result<Account> {
        self.json(Method::PATCH, &format!("accounts/{id}"), body)
            .await
    }

    pub async fn delete_account(&self, id: &str) -> Result<serde_json::Value> {
        self.request(Method::DELETE, &format!("accounts/{id}"))
            .await
    }

    pub async fn account_settings(&self, id: &str) -> Result<AccountSettings> {
        self.get(&format!("accounts/{id}/settings"), &[]).await
    }

    pub async fn list_folders(&self, account_id: &str) -> Result<Vec<Folder>> {
        self.get(&format!("accounts/{account_id}/folders"), &[])
            .await
    }

    pub async fn patch_folder(
        &self,
        folder_id: &str,
        body: &PatchFolder,
    ) -> Result<serde_json::Value> {
        self.json(Method::PATCH, &format!("folders/{folder_id}"), body)
            .await
    }

    pub async fn create_folder(&self, account_id: &str, body: &CreateFolder) -> Result<Folder> {
        self.json(
            Method::POST,
            &format!("accounts/{account_id}/folders"),
            body,
        )
        .await
    }

    pub async fn rename_folder(&self, folder_id: &str, body: &RenameFolder) -> Result<Folder> {
        self.json(Method::POST, &format!("folders/{folder_id}/rename"), body)
            .await
    }

    pub async fn delete_folder(&self, folder_id: &str) -> Result<serde_json::Value> {
        self.request(Method::DELETE, &format!("folders/{folder_id}"))
            .await
    }

    pub async fn subscribe_folder(&self, folder_id: &str) -> Result<Folder> {
        self.request(Method::POST, &format!("folders/{folder_id}/subscribe"))
            .await
    }

    pub async fn unsubscribe_folder(&self, folder_id: &str) -> Result<Folder> {
        self.request(Method::POST, &format!("folders/{folder_id}/unsubscribe"))
            .await
    }

    pub async fn mark_folder_read(&self, folder_id: &str) -> Result<serde_json::Value> {
        self.request(Method::POST, &format!("folders/{folder_id}/mark-read"))
            .await
    }

    pub async fn list_folder_messages(&self, folder_id: &str) -> Result<Vec<Message>> {
        self.get(&format!("folders/{folder_id}/messages"), &[])
            .await
    }

    pub async fn list_label_messages(&self, label_id: &str) -> Result<Vec<Message>> {
        self.get(&format!("labels/{label_id}/messages"), &[]).await
    }

    pub async fn list_smart_messages(&self, kind: &str) -> Result<Vec<Message>> {
        self.get(&format!("smart-folders/{kind}/messages"), &[])
            .await
    }

    pub async fn search(&self, query: &str, account_id: Option<&str>) -> Result<SearchResponse> {
        let mut params = vec![("q", query.to_string())];
        if let Some(account_id) = account_id {
            params.push(("account_id", account_id.to_string()));
        }
        self.get("search", &params).await
    }

    pub async fn advanced_search(&self, group: &ConditionGroup) -> Result<SearchResponse> {
        let params = advanced_search_params(group);
        let query = params
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect::<Vec<_>>();
        self.get("search", &query).await
    }

    pub async fn suggest(&self, query: &str, account_id: Option<&str>) -> Result<SuggestResponse> {
        let mut params = vec![("q", query.to_string())];
        if let Some(account_id) = account_id {
            params.push(("account_id", account_id.to_string()));
        }
        self.get("search/suggest", &params).await
    }

    pub async fn suggest_contacts(&self, query: &str) -> Result<Vec<Contact>> {
        self.get("contacts/suggest", &[("q", query.to_string())])
            .await
    }

    pub async fn get_message(&self, message_id: &str) -> Result<FullMessage> {
        self.get(&format!("messages/{message_id}"), &[]).await
    }

    /// Fetch a message without marking it read, so the caller can apply its own
    /// mark-as-read delay.
    pub async fn get_message_unmarked(&self, message_id: &str) -> Result<FullMessage> {
        self.get(
            &format!("messages/{message_id}"),
            &[("mark_read", "false".to_string())],
        )
        .await
    }

    pub async fn get_thread(&self, thread_id: &str) -> Result<Vec<Message>> {
        self.get(&format!("threads/{thread_id}"), &[]).await
    }

    pub async fn list_attachments(&self, message_id: &str) -> Result<Vec<MessageAttachment>> {
        self.get(&format!("messages/{message_id}/attachments"), &[])
            .await
    }

    pub async fn download_attachment(
        &self,
        message_id: &str,
        attachment_id: &str,
    ) -> Result<Vec<u8>> {
        self.bytes(&format!(
            "messages/{message_id}/attachments/{attachment_id}"
        ))
        .await
    }

    /// Download an attachment chunk by chunk. `on_progress(received, total)`
    /// runs after every chunk (`total` comes from `Content-Length`, when
    /// sent); `cancel` is checked between chunks and ends the transfer with
    /// [`EmailClientError::Cancelled`].
    pub async fn download_attachment_tracked(
        &self,
        message_id: &str,
        attachment_id: &str,
        cancel: &std::sync::atomic::AtomicBool,
        mut on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>> {
        use std::sync::atomic::Ordering;
        let mut response = self
            .authorized(self.http.get(self.endpoint_url(&format!(
                "messages/{message_id}/attachments/{attachment_id}"
            ))))
            .send()
            .await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await?;
            return Err(api_error(status, body));
        }
        let total = response.content_length();
        let mut out = Vec::with_capacity(total.unwrap_or(0).min(64 * 1024 * 1024) as usize);
        on_progress(0, total);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(EmailClientError::Cancelled);
            }
            let Some(chunk) = response.chunk().await? else {
                break;
            };
            out.extend_from_slice(&chunk);
            on_progress(out.len() as u64, total);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(EmailClientError::Cancelled);
        }
        Ok(out)
    }

    pub async fn patch_message(
        &self,
        message_id: &str,
        body: &PatchMessageRequest,
    ) -> Result<serde_json::Value> {
        self.json(Method::PATCH, &format!("messages/{message_id}"), body)
            .await
    }

    pub async fn delete_message(&self, message_id: &str) -> Result<serde_json::Value> {
        self.request(Method::DELETE, &format!("messages/{message_id}"))
            .await
    }

    pub async fn archive_message(&self, message_id: &str) -> Result<serde_json::Value> {
        self.request(Method::POST, &format!("messages/{message_id}/archive"))
            .await
    }

    pub async fn move_message(
        &self,
        message_id: &str,
        folder_id: &str,
    ) -> Result<MoveMessageResponse> {
        self.json(
            Method::POST,
            &format!("messages/{message_id}/move"),
            &MoveMessageRequest {
                folder_id: folder_id.to_string(),
            },
        )
        .await
    }

    /// Report a message as spam: moves it to the account's Junk/Spam folder.
    pub async fn report_spam(&self, message_id: &str) -> Result<MoveMessageResponse> {
        self.request(Method::POST, &format!("messages/{message_id}/spam"))
            .await
    }

    /// Move a message out of Junk/Spam back to the inbox.
    pub async fn report_not_spam(&self, message_id: &str) -> Result<MoveMessageResponse> {
        self.request(Method::POST, &format!("messages/{message_id}/not-spam"))
            .await
    }

    pub async fn get_vacation(&self, account_id: &str) -> Result<VacationStatus> {
        self.get(&format!("accounts/{account_id}/vacation"), &[])
            .await
    }

    /// Apply the vacation reply server-side; the server answers 501 for
    /// providers that cannot.
    pub async fn set_vacation(
        &self,
        account_id: &str,
        settings: &VacationSettings,
    ) -> Result<VacationStatus> {
        self.json(
            Method::PUT,
            &format!("accounts/{account_id}/vacation"),
            settings,
        )
        .await
    }

    pub async fn copy_message(
        &self,
        message_id: &str,
        folder_id: &str,
    ) -> Result<MoveMessageResponse> {
        self.json(
            Method::POST,
            &format!("messages/{message_id}/copy"),
            &MoveMessageRequest {
                folder_id: folder_id.to_string(),
            },
        )
        .await
    }

    pub async fn bulk_messages(&self, body: &BulkRequest) -> Result<BulkResponse> {
        self.json(Method::POST, "messages/bulk", body).await
    }

    /// Lists the identities an account can send From; the first is the
    /// default (its `id` is `"default"`). Pass a listed id as
    /// `SendRequest::identity_id`.
    pub async fn list_identities(&self, account_id: &str) -> Result<Vec<Identity>> {
        self.request(Method::GET, &format!("accounts/{account_id}/identities"))
            .await
    }

    pub async fn create_identity(
        &self,
        account_id: &str,
        body: &CreateIdentity,
    ) -> Result<Identity> {
        self.json(
            Method::POST,
            &format!("accounts/{account_id}/identities"),
            body,
        )
        .await
    }

    pub async fn delete_identity(&self, account_id: &str, identity_id: &str) -> Result<()> {
        let _: serde_json::Value = self
            .request(
                Method::DELETE,
                &format!("accounts/{account_id}/identities/{identity_id}"),
            )
            .await?;
        Ok(())
    }

    /// Lists stored OpenPGP keys and S/MIME certificates. Private key
    /// material is never returned.
    pub async fn list_crypto_keys(&self) -> Result<Vec<CryptoKey>> {
        self.request(Method::GET, "crypto/keys").await
    }

    /// Imports an OpenPGP key or S/MIME certificate (with optional private
    /// key, which the server encrypts at rest).
    pub async fn import_crypto_key(&self, body: &ImportCryptoKey) -> Result<CryptoKey> {
        self.json(Method::POST, "crypto/keys", body).await
    }

    pub async fn delete_crypto_key(&self, id: &str) -> Result<()> {
        let _: serde_json::Value = self
            .request(Method::DELETE, &format!("crypto/keys/{id}"))
            .await?;
        Ok(())
    }

    pub async fn send_message(&self, body: &SendRequest) -> Result<SendResponse> {
        self.json(Method::POST, "messages", body).await
    }

    /// Lists queued sends, newest scheduled first.
    pub async fn list_outbox(&self) -> Result<Vec<OutboxItem>> {
        self.request(Method::GET, "outbox").await
    }

    /// Cancels a queued send before its undo window closes; the server
    /// answers 409 once it has been sent or the window has passed.
    pub async fn cancel_outbox(&self, id: &str) -> Result<CancelOutboxResponse> {
        self.request(Method::DELETE, &format!("outbox/{id}")).await
    }

    pub async fn create_draft(&self, body: &DraftRequest) -> Result<DraftResponse> {
        self.json(Method::POST, "drafts", body).await
    }

    pub async fn update_draft(&self, id: &str, body: &DraftRequest) -> Result<DraftResponse> {
        self.json(Method::PUT, &format!("drafts/{id}"), body).await
    }

    pub async fn delete_draft(&self, id: &str) -> Result<serde_json::Value> {
        self.request(Method::DELETE, &format!("drafts/{id}")).await
    }

    pub async fn trigger_sync(&self, account_id: &str) -> Result<serde_json::Value> {
        self.request(Method::POST, &format!("sync/{account_id}"))
            .await
    }

    pub async fn snooze_message(&self, message_id: &str, body: &SnoozeRequest) -> Result<()> {
        self.json_empty(Method::POST, &format!("messages/{message_id}/snooze"), body)
            .await
    }

    pub async fn unsnooze_message(&self, message_id: &str) -> Result<()> {
        self.empty(Method::DELETE, &format!("messages/{message_id}/snooze"))
            .await
    }

    pub async fn get_message_labels(&self, message_id: &str) -> Result<Vec<Label>> {
        self.get(&format!("messages/{message_id}/labels"), &[])
            .await
    }

    pub async fn add_message_label(&self, message_id: &str, label_id: &str) -> Result<()> {
        self.empty(
            Method::POST,
            &format!("messages/{message_id}/labels/{label_id}"),
        )
        .await
    }

    pub async fn remove_message_label(&self, message_id: &str, label_id: &str) -> Result<()> {
        self.empty(
            Method::DELETE,
            &format!("messages/{message_id}/labels/{label_id}"),
        )
        .await
    }

    pub async fn list_labels(&self, account_id: &str) -> Result<Vec<Label>> {
        self.get("labels", &[("account_id", account_id.to_string())])
            .await
    }

    pub async fn create_label(&self, body: &CreateLabelBody) -> Result<Label> {
        self.json(Method::POST, "labels", body).await
    }

    pub async fn update_label(&self, label_id: &str, body: &UpdateLabelBody) -> Result<Label> {
        self.json(Method::PUT, &format!("labels/{label_id}"), body)
            .await
    }

    pub async fn delete_label(&self, label_id: &str) -> Result<()> {
        self.empty(Method::DELETE, &format!("labels/{label_id}"))
            .await
    }

    pub async fn list_events(
        &self,
        account_id: Option<&str>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Result<Vec<CalendarEvent>> {
        let mut params = Vec::new();
        if let Some(account_id) = account_id {
            params.push(("account_id", account_id.to_string()));
        }
        if let Some(from) = from {
            params.push(("from", from.to_rfc3339()));
        }
        if let Some(to) = to {
            params.push(("to", to.to_rfc3339()));
        }
        self.get("calendar/events", &params).await
    }

    pub async fn get_event(&self, event_id: &str) -> Result<CalendarEvent> {
        self.get(&format!("calendar/events/{event_id}"), &[]).await
    }

    pub async fn list_event_links(&self, event_id: &str) -> Result<Vec<EventLink>> {
        self.get(&format!("calendar/events/{event_id}/links"), &[])
            .await
    }

    pub async fn add_event_link(
        &self,
        event_id: &str,
        body: &AddLinkBody,
    ) -> Result<AddLinkResponse> {
        self.json(
            Method::POST,
            &format!("calendar/events/{event_id}/links"),
            body,
        )
        .await
    }

    pub async fn remove_event_link(&self, event_id: &str, message_id: &str) -> Result<()> {
        self.empty(
            Method::DELETE,
            &format!("calendar/events/{event_id}/links/{message_id}"),
        )
        .await
    }

    pub async fn list_rules(&self, account_id: &str) -> Result<Vec<RuleDto>> {
        self.get("rules", &[("account_id", account_id.to_string())])
            .await
    }

    pub async fn create_rule(
        &self,
        account_id: &str,
        name: &str,
        match_mode: Option<&str>,
        conditions: Option<Vec<email_types::ConditionInput>>,
        actions: Option<Vec<ActionInput>>,
    ) -> Result<RuleDto> {
        let body = email_types::CreateRuleBody {
            account_id: account_id.to_string(),
            name: name.to_string(),
            match_mode: match_mode.map(ToString::to_string),
            conditions,
            actions,
        };
        self.json(Method::POST, "rules", &body).await
    }

    pub async fn update_rule(
        &self,
        rule_id: &str,
        body: &email_types::UpdateRuleBody,
    ) -> Result<RuleDto> {
        self.json(Method::PUT, &format!("rules/{rule_id}"), body)
            .await
    }

    pub async fn delete_rule(&self, rule_id: &str) -> Result<serde_json::Value> {
        self.request(Method::DELETE, &format!("rules/{rule_id}"))
            .await
    }

    pub async fn toggle_rule(&self, rule_id: &str) -> Result<RuleDto> {
        self.request(Method::POST, &format!("rules/{rule_id}/toggle"))
            .await
    }

    pub async fn list_webhooks(&self) -> Result<Vec<email_types::Webhook>> {
        self.get("webhooks", &[]).await
    }

    pub async fn create_webhook(&self, body: &CreateWebhook) -> Result<email_types::Webhook> {
        self.json(Method::POST, "webhooks", body).await
    }

    pub async fn update_webhook(
        &self,
        webhook_id: &str,
        body: &UpdateWebhook,
    ) -> Result<email_types::Webhook> {
        self.json(Method::PATCH, &format!("webhooks/{webhook_id}"), body)
            .await
    }

    pub async fn delete_webhook(&self, webhook_id: &str) -> Result<serde_json::Value> {
        self.request(Method::DELETE, &format!("webhooks/{webhook_id}"))
            .await
    }

    pub async fn gmail_authorize(&self) -> Result<AuthorizeResponse> {
        self.get("auth/gmail/authorize", &[]).await
    }

    pub async fn microsoft_authorize(&self) -> Result<AuthorizeResponse> {
        self.get("auth/microsoft/authorize", &[]).await
    }

    /// Start re-consent for an account in the needs-reauth state. The server
    /// refreshes that account's grant and refuses a different mailbox. `None`
    /// for accounts that are not OAuth-backed.
    pub async fn reauthorize(&self, account: &Account) -> Result<Option<AuthorizeResponse>> {
        let Some(path) = reauthorize_path(&account.provider_type) else {
            return Ok(None);
        };
        self.get(path, &[("accountId", account.id.clone())])
            .await
            .map(Some)
    }

    pub async fn open_sync_events(&self) -> Result<reqwest::Response> {
        let response = self
            .authorized(self.http.get(self.sync_events_url()))
            .send()
            .await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(api_error(response.status(), response.bytes().await?))
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        let url = self.endpoint_url_with_query(path, query);
        let response = self.authorized(self.http.get(url)).send().await?;
        decode(response).await
    }

    async fn request<T: DeserializeOwned>(&self, method: Method, path: &str) -> Result<T> {
        let response = self
            .authorized(self.http.request(method, self.endpoint_url(path)))
            .send()
            .await?;
        decode(response).await
    }

    async fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T> {
        let response = self
            .authorized(self.http.request(method, self.endpoint_url(path)))
            .json(body)
            .send()
            .await?;
        decode(response).await
    }

    async fn json_empty(&self, method: Method, path: &str, body: &impl Serialize) -> Result<()> {
        let response = self
            .authorized(self.http.request(method, self.endpoint_url(path)))
            .json(body)
            .send()
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(api_error(response.status(), response.bytes().await?))
        }
    }

    async fn empty(&self, method: Method, path: &str) -> Result<()> {
        let response = self
            .authorized(self.http.request(method, self.endpoint_url(path)))
            .send()
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(api_error(response.status(), response.bytes().await?))
        }
    }

    async fn bytes(&self, path: &str) -> Result<Vec<u8>> {
        let response = self
            .authorized(self.http.get(self.endpoint_url(path)))
            .send()
            .await?;
        let status = response.status();
        let bytes = response.bytes().await?;
        if status.is_success() {
            Ok(bytes.to_vec())
        } else {
            Err(api_error(status, bytes))
        }
    }

    fn authorized(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.bearer_token.as_deref() {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    async fn auth_session(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> Result<AuthSession> {
        self.json(method, path, body).await
    }
}

async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    let status = response.status();
    if status.is_success() {
        Ok(response.json::<T>().await?)
    } else {
        Err(api_error(status, response.bytes().await?))
    }
}

fn api_error(status: StatusCode, body: impl AsRef<[u8]>) -> EmailClientError {
    let message = serde_json::from_slice::<serde_json::Value>(body.as_ref())
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.as_str())
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| String::from_utf8_lossy(body.as_ref()).into_owned());
    EmailClientError::Api { status, message }
}

/// The authorize endpoint that re-consents an account of this provider type.
pub fn reauthorize_path(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "gmail" => Some("auth/gmail/authorize"),
        "microsoft365" => Some("auth/microsoft/authorize"),
        _ => None,
    }
}

pub fn parse_sync_event(data: &str) -> Result<SyncEvent> {
    Ok(serde_json::from_str(data)?)
}

pub fn advanced_search_params(group: &ConditionGroup) -> Vec<(String, String)> {
    let active = group
        .conditions
        .iter()
        .filter(|condition| !condition.value.trim().is_empty())
        .collect::<Vec<_>>();
    if active.is_empty() {
        return Vec::new();
    }

    let mut params = vec![("match".to_string(), match_mode_param(&group.match_mode))];
    let text_values = active
        .iter()
        .filter(|condition| is_text_field(&condition.field))
        .map(|condition| condition.value.trim().to_string())
        .collect::<Vec<_>>();
    if !text_values.is_empty() {
        params.push(("q".to_string(), text_values.join(" ")));
    }

    for condition in active {
        let field = field_param(&condition.field);
        params.push((field.clone(), condition.value.trim().to_string()));
        if is_text_field(&condition.field)
            && !matches!(condition.operator, email_types::ConditionOperator::Contains)
        {
            params.push((format!("{field}_op"), operator_param(&condition.operator)));
        }
    }

    params
}

fn is_text_field(field: &ConditionField) -> bool {
    matches!(
        field,
        ConditionField::From
            | ConditionField::To
            | ConditionField::Cc
            | ConditionField::Subject
            | ConditionField::Body
            | ConditionField::Filename
    )
}

fn field_param(field: &ConditionField) -> String {
    serde_json::from_value::<String>(serde_json::to_value(field).expect("field serializes"))
        .expect("field serializes as string")
}

fn operator_param(operator: &email_types::ConditionOperator) -> String {
    serde_json::from_value::<String>(serde_json::to_value(operator).expect("operator serializes"))
        .expect("operator serializes as string")
}

fn match_mode_param(mode: &MatchMode) -> String {
    serde_json::from_value::<String>(serde_json::to_value(mode).expect("match mode serializes"))
        .expect("match mode serializes as string")
}

#[cfg(test)]
mod tests {
    use super::*;
    use email_types::{Condition, ConditionOperator, CreateAccount};

    /// Serves one redirect per connection: `/<n>` answers 302 to the n-th
    /// target, anything else answers 200.
    fn redirect_server(targets: Vec<String>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                reader.read_line(&mut line).unwrap();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() <= 2 {
                        break;
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("/");
                let response = match path
                    .trim_start_matches('/')
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| targets.get(i))
                {
                    Some(target) => format!(
                        "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    ),
                    None => "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string(),
                };
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn outbox_list_and_cancel_use_the_outbox_routes() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for body in [
                "[{\"id\":\"o1\",\"status\":\"pending\",\"scheduledAt\":\"s\",\"cancelUntil\":\"c\",\"attempts\":0,\"lastError\":null}]",
                "{\"id\":\"o1\",\"status\":\"cancelled\"}",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                requests.push(String::from_utf8_lossy(&buf[..n]).to_string());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
            requests
        });
        let client = EmailClient::new(&base).unwrap();
        let items = client.list_outbox().await.unwrap();
        assert_eq!(items[0].id, "o1");
        assert_eq!(items[0].last_error, None);
        let cancelled = client.cancel_outbox("o1").await.unwrap();
        assert_eq!(cancelled.status, "cancelled");
        let requests = server.join().unwrap();
        assert!(
            requests[0].starts_with("GET /api/v1/outbox "),
            "{}",
            requests[0]
        );
        assert!(
            requests[1].starts_with("DELETE /api/v1/outbox/o1 "),
            "{}",
            requests[1]
        );
    }

    #[tokio::test]
    async fn crypto_key_routes_and_send_carries_crypto_flags() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let key = "{\"id\":\"k1\",\"protocol\":\"openpgp\",\"kind\":\"openpgp_secret\",\"email\":\"me@example.com\",\"fingerprint\":\"ABCD\",\"hasPrivateKey\":true,\"createdAt\":\"2026-01-01\"}";
        let listed = format!("[{key}]");
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for body in [
                listed.as_str(),
                key,
                "{\"status\":\"deleted\"}",
                "{\"status\":\"queued\"}",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap();
                requests.push(String::from_utf8_lossy(&buf[..n]).to_string());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
            requests
        });
        let client = EmailClient::new(&base).unwrap();
        let keys = client.list_crypto_keys().await.unwrap();
        assert!(keys[0].has_private_key);
        let imported = client
            .import_crypto_key(&ImportCryptoKey {
                protocol: email_types::SignatureProtocol::Openpgp,
                data: "-----BEGIN PGP PUBLIC KEY BLOCK-----".into(),
                private_key: None,
                email: None,
                account_id: None,
            })
            .await
            .unwrap();
        assert_eq!(imported.id, "k1");
        client.delete_crypto_key("k1").await.unwrap();
        client
            .send_message(&SendRequest {
                account_id: "a1".into(),
                to: vec!["to@example.com".into()],
                cc: vec![],
                bcc: vec![],
                subject: "hi".into(),
                text_body: Some("body".into()),
                html_body: None,
                in_reply_to: None,
                attachments: vec![],
                send_at: None,
                send_delay_seconds: None,
                identity_id: None,
                sign: true,
                encrypt: true,
                crypto_protocol: Some(email_types::SignatureProtocol::Smime),
            })
            .await
            .unwrap();
        let requests = server.join().unwrap();
        assert!(
            requests[0].starts_with("GET /api/v1/crypto/keys "),
            "{}",
            requests[0]
        );
        assert!(
            requests[1].starts_with("POST /api/v1/crypto/keys "),
            "{}",
            requests[1]
        );
        assert!(
            requests[2].starts_with("DELETE /api/v1/crypto/keys/k1 "),
            "{}",
            requests[2]
        );
        assert!(requests[3].contains("\"sign\":true"), "{}", requests[3]);
        assert!(requests[3].contains("\"encrypt\":true"), "{}", requests[3]);
        assert!(
            requests[3].contains("\"cryptoProtocol\":\"smime\""),
            "{}",
            requests[3]
        );
    }

    #[tokio::test]
    async fn identities_use_the_account_routes_and_send_carries_identity_id() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for body in [
                "[{\"id\":\"default\",\"accountId\":\"a1\",\"name\":\"Me\",\"email\":\"me@example.com\",\"isDefault\":true,\"signaturePlacement\":\"below\"}]",
                "{\"id\":\"i1\",\"accountId\":\"a1\",\"name\":\"Sales\",\"email\":\"sales@example.com\",\"isDefault\":false,\"signaturePlacement\":\"below\"}",
                "{\"status\":\"deleted\"}",
                "{\"status\":\"queued\"}",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                requests.push(String::from_utf8_lossy(&buf[..n]).to_string());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
            requests
        });
        let client = EmailClient::new(&base).unwrap();
        let listed = client.list_identities("a1").await.unwrap();
        assert!(listed[0].is_default);
        let created = client
            .create_identity(
                "a1",
                &CreateIdentity {
                    name: "Sales".into(),
                    email: "sales@example.com".into(),
                    signature: None,
                    signature_html: None,
                    signature_placement: "below".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(created.id, "i1");
        client.delete_identity("a1", "i1").await.unwrap();
        client
            .send_message(&SendRequest {
                account_id: "a1".into(),
                to: vec!["to@example.com".into()],
                cc: vec![],
                bcc: vec![],
                subject: "hi".into(),
                text_body: Some("body".into()),
                html_body: None,
                in_reply_to: None,
                attachments: vec![],
                send_at: None,
                send_delay_seconds: None,
                identity_id: Some("i1".into()),
                sign: false,
                encrypt: false,
                crypto_protocol: None,
            })
            .await
            .unwrap();
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET /api/v1/accounts/a1/identities "));
        assert!(requests[1].starts_with("POST /api/v1/accounts/a1/identities "));
        assert!(requests[1].contains("\"name\":\"Sales\""));
        assert!(requests[2].starts_with("DELETE /api/v1/accounts/a1/identities/i1 "));
        assert!(requests[3].starts_with("POST /api/v1/messages "));
        assert!(requests[3].contains("\"identityId\":\"i1\""));
    }

    #[tokio::test]
    async fn copy_message_posts_folder_id_to_the_copy_route() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if text.contains("\"folderId\"") || n == 0 {
                    break;
                }
            }
            let body = "{\"status\":\"copied\",\"messageId\":\"m2\"}";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });

        let client = EmailClient::new(&base).unwrap();
        let status = client.copy_message("m1", "f9").await.unwrap();
        assert_eq!(status.status, "copied");
        assert_eq!(status.message_id.as_deref(), Some("m2"));
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /api/v1/messages/m1/copy "),
            "{request}"
        );
        assert!(request.contains("{\"folderId\":\"f9\"}"), "{request}");
    }

    #[tokio::test]
    async fn move_message_posts_folder_id_to_the_move_route() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if text.contains("\"folderId\"") || n == 0 {
                    break;
                }
            }
            let body = "{\"status\":\"moved\",\"messageId\":\"m2\"}";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });

        let client = EmailClient::new(&base).unwrap();
        let status = client.move_message("m1", "f9").await.unwrap();
        assert_eq!(status.status, "moved");
        assert_eq!(status.message_id.as_deref(), Some("m2"));
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /api/v1/messages/m1/move "),
            "{request}"
        );
        assert!(request.contains("{\"folderId\":\"f9\"}"), "{request}");
    }

    #[tokio::test]
    async fn spam_and_vacation_calls_use_their_routes() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for body in [
                "{\"status\":\"moved\",\"messageId\":\"m2\"}",
                "{\"status\":\"moved\"}",
                "{\"supported\":true,\"settings\":{\"enabled\":true,\"subject\":\"s\",\"body\":\"b\"}}",
                "{\"supported\":true,\"settings\":{\"enabled\":false,\"subject\":\"\",\"body\":\"\"}}",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                requests.push(String::from_utf8_lossy(&buf[..n]).to_string());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
            requests
        });
        let client = EmailClient::new(&base).unwrap();
        assert_eq!(
            client
                .report_spam("m1")
                .await
                .unwrap()
                .message_id
                .as_deref(),
            Some("m2")
        );
        assert_eq!(client.report_not_spam("m2").await.unwrap().status, "moved");
        assert!(client.get_vacation("a1").await.unwrap().settings.enabled);
        let status = client
            .set_vacation("a1", &VacationSettings::default())
            .await
            .unwrap();
        assert!(!status.settings.enabled);
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("POST /api/v1/messages/m1/spam "));
        assert!(requests[1].starts_with("POST /api/v1/messages/m2/not-spam "));
        assert!(requests[2].starts_with("GET /api/v1/accounts/a1/vacation "));
        assert!(requests[3].starts_with("PUT /api/v1/accounts/a1/vacation "));
        assert!(requests[3].contains("\"enabled\":false"), "{}", requests[3]);
    }

    #[tokio::test]
    async fn redirect_to_plain_http_on_a_remote_host_is_refused() {
        let base = redirect_server(vec![
            "http://mail.example.com/".to_string(),
            "/done".to_string(),
        ]);
        let http = default_http_client();

        let err = http
            .get(format!("{base}/0"))
            .bearer_auth("secret")
            .send()
            .await
            .unwrap_err();
        assert!(err.is_redirect(), "{err}");
        assert!(format!("{err:?}").contains("non-https"), "{err:?}");

        let ok = http.get(format!("{base}/1")).send().await.unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
    }

    #[test]
    fn https_or_loopback_accepts_only_safe_targets() {
        for url in [
            "https://mail.example.com/",
            "http://localhost:8585/",
            "http://127.0.0.1/",
            "http://[::1]/",
        ] {
            assert!(is_https_or_loopback(&Url::parse(url).unwrap()), "{url}");
        }
        for url in [
            "http://mail.example.com/",
            "http://localhost.example.com/",
            "http://192.168.1.10/",
            "ftp://localhost/",
        ] {
            assert!(!is_https_or_loopback(&Url::parse(url).unwrap()), "{url}");
        }
    }

    #[test]
    fn endpoint_url_joins_base_and_api_prefix() {
        let client = EmailClient::new("http://127.0.0.1:8585/").unwrap();
        assert_eq!(
            client.endpoint_url("accounts").as_str(),
            "http://127.0.0.1:8585/api/v1/accounts"
        );
    }

    #[test]
    fn endpoint_url_preserves_base_path_and_query_encoding() {
        let client = EmailClient::new("http://localhost:8585/root").unwrap();
        let url = client.endpoint_url_with_query(
            "search",
            &[("q", "hello world".into()), ("account_id", "acc/1".into())],
        );
        assert_eq!(
            url.as_str(),
            "http://localhost:8585/root/api/v1/search?q=hello+world&account_id=acc%2F1"
        );
    }

    #[test]
    fn bearer_token_is_attached_to_every_request_builder() {
        let client = EmailClient::new("https://mail.example.test")
            .unwrap()
            .with_bearer_token("test-token");
        let request = client
            .authorized(client.http.get(client.endpoint_url("accounts")))
            .build()
            .unwrap();
        assert_eq!(
            request.headers()[reqwest::header::AUTHORIZATION],
            "Bearer test-token"
        );
    }

    #[test]
    fn credential_is_per_instance_and_does_not_touch_the_process_default() {
        let secret = "instance-secret-token";
        let cred = ClientCredential::bearer(secret);
        let rendered = format!("{cred:?}");
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains(secret));
        assert_eq!(
            format!("{:?}", ClientCredential::none()),
            format!("{:?}", ClientCredential::anonymous())
        );

        let isolated = EmailClient::new("https://mail.example.test")
            .unwrap()
            .with_credential(cred);
        let request = isolated
            .authorized(isolated.http.get(isolated.endpoint_url("accounts")))
            .build()
            .unwrap();
        assert_eq!(
            request.headers()[reqwest::header::AUTHORIZATION],
            "Bearer instance-secret-token"
        );
        // Construction still copies whatever the process default is, and
        // with_credential replaces it without writing the global.
        let cleared = EmailClient::new("https://mail.example.test")
            .unwrap()
            .with_credential(ClientCredential::none());
        assert_eq!(cleared.bearer_token(), None);
        let request = cleared
            .authorized(cleared.http.get(cleared.endpoint_url("accounts")))
            .build()
            .unwrap();
        assert!(!request
            .headers()
            .contains_key(reqwest::header::AUTHORIZATION));
    }

    #[test]
    fn unauthenticated_client_does_not_invent_an_authorization_header() {
        let client = EmailClient::new("https://mail.example.test").unwrap();
        let request = client
            .authorized(client.http.get(client.endpoint_url("accounts")))
            .build()
            .unwrap();
        assert!(!request
            .headers()
            .contains_key(reqwest::header::AUTHORIZATION));
    }

    #[test]
    fn attachment_download_url_uses_message_attachment_route() {
        let client = EmailClient::new("http://localhost:8585").unwrap();
        assert_eq!(
            client
                .endpoint_url("messages/msg-1/attachments/att-1")
                .as_str(),
            "http://localhost:8585/api/v1/messages/msg-1/attachments/att-1"
        );
    }

    #[test]
    fn create_account_json_uses_camel_case() {
        let body = CreateAccount {
            name: "Fixture".into(),
            email: "fixture@example.test".into(),
            provider_type: "generic_imap".into(),
            auth_type: "basic".into(),
            oauth_token_json: None,
            host: Some("imap.example.test".into()),
            port: Some(993),
            use_ssl: Some(true),
            password: Some("secret".into()),
            smtp_host: Some("smtp.example.test".into()),
            smtp_port: Some(587),
            smtp_password: Some("secret".into()),
            smtp_security: None,
        };
        let json = serde_json::to_value(body).unwrap();
        assert_eq!(json["providerType"], "generic_imap");
        assert_eq!(json["authType"], "basic");
        assert_eq!(json["smtpHost"], "smtp.example.test");
        assert!(json.get("provider_type").is_none());
    }

    #[test]
    fn api_error_prefers_error_key() {
        let err = api_error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"structured failure"}"#,
        );
        assert!(
            matches!(err, EmailClientError::Api { message, .. } if message == "structured failure")
        );
    }

    #[test]
    fn advanced_search_params_match_frontend_url_shape() {
        let group = ConditionGroup {
            match_mode: MatchMode::Any,
            conditions: vec![
                Condition {
                    id: "c1".into(),
                    field: ConditionField::From,
                    operator: ConditionOperator::StartsWith,
                    value: "alex".into(),
                },
                Condition {
                    id: "c2".into(),
                    field: ConditionField::HasAttachment,
                    operator: ConditionOperator::Equals,
                    value: "true".into(),
                },
            ],
        };

        assert_eq!(
            advanced_search_params(&group),
            vec![
                ("match".into(), "any".into()),
                ("q".into(), "alex".into()),
                ("from".into(), "alex".into()),
                ("from_op".into(), "starts_with".into()),
                ("has_attachment".into(), "true".into()),
            ]
        );
    }

    #[test]
    fn empty_advanced_search_has_no_url() {
        let client = EmailClient::new("http://localhost:8585").unwrap();
        let group = ConditionGroup {
            match_mode: MatchMode::All,
            conditions: vec![Condition {
                id: "c1".into(),
                field: ConditionField::Subject,
                operator: ConditionOperator::Contains,
                value: " ".into(),
            }],
        };
        assert!(client.advanced_search_url(&group).is_none());
    }

    #[test]
    fn parses_account_needs_reauth_event_and_account_flag() {
        let event = parse_sync_event(
            r#"{"type":"account_needs_reauth","accountId":"acc1","reason":"invalid_grant"}"#,
        )
        .unwrap();
        assert_eq!(
            event,
            SyncEvent::AccountNeedsReauth {
                account_id: "acc1".into(),
                reason: Some("invalid_grant".into()),
            }
        );
        let account: Account = serde_json::from_str(
            r#"{"id":"a","name":"A","email":"a@x","providerType":"gmail","authType":"oauth2","createdAt":"t","needsReauth":true}"#,
        )
        .unwrap();
        assert!(account.needs_reauth);
        let legacy: Account = serde_json::from_str(
            r#"{"id":"a","name":"A","email":"a@x","providerType":"imap","authType":"basic","createdAt":"t"}"#,
        )
        .unwrap();
        assert!(!legacy.needs_reauth, "older servers omit the flag");
        assert_eq!(reauthorize_path("gmail"), Some("auth/gmail/authorize"));
        assert_eq!(reauthorize_path("imap"), None);
    }

    #[test]
    fn parses_sync_event_payload() {
        let event = parse_sync_event(
            r#"{"type":"sync_folder_done","accountId":"acc1","folder":"INBOX","done":1,"total":3}"#,
        )
        .unwrap();
        assert_eq!(
            event,
            SyncEvent::SyncFolderDone {
                account_id: "acc1".into(),
                folder: Some("INBOX".into()),
                done: Some(1),
                total: Some(3),
            }
        );
    }
}
