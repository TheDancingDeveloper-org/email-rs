//! Address-book contacts synced from the account's provider (CardDAV, Google
//! People, Microsoft Graph). Each source is a [`ContactSource`]; a sync run
//! replaces that source's rows for the account with what the provider
//! returned. `/contacts/suggest` merges these rows with seen senders.

pub mod carddav;
pub mod google_people;
pub mod graph;

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use sqlx::SqlitePool;

use crate::error::{AppError, Result};
use crate::providers::factory;

/// Where a contact row came from. Stored as the `contacts.source` text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactSourceKind {
    CardDav,
    GooglePeople,
    MicrosoftGraph,
    Manual,
}

impl ContactSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CardDav => "carddav",
            Self::GooglePeople => "google_people",
            Self::MicrosoftGraph => "microsoft_graph",
            Self::Manual => "manual",
        }
    }
}

/// One contact as the provider returned it. A contact with several email
/// addresses is stored as one row per address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteContact {
    pub external_id: String,
    pub display_name: Option<String>,
    pub emails: Vec<String>,
}

/// A provider address book.
#[async_trait]
pub trait ContactSource: Send + Sync {
    fn kind(&self) -> ContactSourceKind;
    async fn fetch_contacts(&self) -> Result<Vec<RemoteContact>>;
}

/// Normalise an address: trimmed, `mailto:` dropped, and only kept when it
/// looks like `local@domain`.
pub(crate) fn clean_email(raw: &str) -> Option<String> {
    let value = raw.trim();
    let value = value
        .strip_prefix("mailto:")
        .or_else(|| value.strip_prefix("MAILTO:"))
        .unwrap_or(value)
        .trim();
    let (local, domain) = value.split_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Some(value.to_string())
}

pub(crate) fn clean_name(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| name.chars().filter(|c| !c.is_control()).collect())
}

/// Replace the account's rows for `kind` with `contacts`, in one transaction.
/// Returns the number of stored rows (one per address).
pub async fn replace_contacts(
    pool: &SqlitePool,
    account_id: &str,
    kind: ContactSourceKind,
    contacts: &[RemoteContact],
) -> Result<usize> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM contacts WHERE account_id = ? AND source = ?")
        .bind(account_id)
        .bind(kind.as_str())
        .execute(&mut *tx)
        .await?;
    let mut seen = HashSet::new();
    for contact in contacts {
        for email in &contact.emails {
            let Some(email) = clean_email(email) else {
                continue;
            };
            if !seen.insert((contact.external_id.clone(), email.to_lowercase())) {
                continue;
            }
            sqlx::query(
                "INSERT INTO contacts (account_id, source, external_id, email, display_name, updated_at)
                 VALUES (?, ?, ?, ?, ?, datetime('now'))",
            )
            .bind(account_id)
            .bind(kind.as_str())
            .bind(&contact.external_id)
            .bind(&email)
            .bind(clean_name(contact.display_name.as_deref()))
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(seen.len())
}

/// Fetch from `source` and store the result for the account.
pub async fn sync_source(
    pool: &SqlitePool,
    account_id: &str,
    source: &dyn ContactSource,
) -> Result<usize> {
    let contacts = source.fetch_contacts().await?;
    replace_contacts(pool, account_id, source.kind(), &contacts).await
}

/// The contact source for an account: Google People for Gmail OAuth,
/// Microsoft Graph for Microsoft 365 OAuth, CardDAV when an address-book URL
/// is configured for a password account.
pub async fn source_for_account(
    pool: &SqlitePool,
    account_id: &str,
) -> Result<Arc<dyn ContactSource>> {
    let carddav_url: Option<String> =
        sqlx::query_scalar("SELECT carddav_url FROM accounts WHERE id = ?")
            .bind(account_id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("account {account_id} not found")))?;
    let account = factory::load_account_config(pool, account_id).await?;
    if let Some(url) = carddav_url.filter(|url| !url.trim().is_empty()) {
        let password = account.password.ok_or_else(|| {
            AppError::Unsupported("CardDAV sync needs an account password".to_string())
        })?;
        return Ok(Arc::new(carddav::CardDavClient::new(
            &url,
            account.email,
            password,
        )?));
    }
    if account.auth_type == "oauth2" {
        let tokens = factory::oauth_token_source(pool, &account)?;
        match account.provider_type.as_str() {
            "gmail" => {
                return Ok(Arc::new(google_people::GooglePeopleClient::new(
                    google_people::DEFAULT_BASE_URL,
                    tokens,
                )))
            }
            "microsoft365" => {
                return Ok(Arc::new(graph::GraphContactsClient::new(
                    graph::DEFAULT_BASE_URL,
                    tokens,
                )))
            }
            _ => {}
        }
    }
    Err(AppError::Unsupported(
        "contact sync needs a Gmail or Microsoft 365 OAuth account, or a CardDAV address-book URL"
            .to_string(),
    ))
}

/// Sync the account's address book. Returns the number of stored addresses.
pub async fn sync_account_contacts(pool: &SqlitePool, account_id: &str) -> Result<usize> {
    let source = source_for_account(pool, account_id).await?;
    sync_source(pool, account_id, source.as_ref()).await
}

/// Shared HTTP status mapping for the contact clients. 401 is marked so
/// [`is_unauthorized`] lets `with_fresh_token` refresh and retry once.
pub(crate) const UNAUTHORIZED: &str = "contacts: unauthorized";

pub fn is_unauthorized(error: &AppError) -> bool {
    matches!(error, AppError::Auth(message) if message.starts_with(UNAUTHORIZED))
}

pub(crate) async fn check_status(
    provider: &str,
    response: reqwest::Response,
) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let detail: String = response
        .text()
        .await
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    Err(match status.as_u16() {
        401 => AppError::Auth(format!("{UNAUTHORIZED} ({provider}) — {detail}")),
        403 => AppError::Auth(format!(
            "{provider}: contacts permission denied; reconnect the account to grant contacts access — {detail}"
        )),
        429 | 500..=599 => AppError::Transient(format!("{provider} returned {status}")),
        _ => AppError::Provider(format!("{provider} returned {status}: {detail}")),
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Arc, Mutex};

    use axum::{extract::State, http::HeaderMap, response::IntoResponse, Router};

    use crate::auth::oauth2::StoredToken;
    use crate::auth::token_source::{AccessTokenSource, TokenStore};
    use crate::error::Result;

    /// A scripted HTTP server: answers requests in order with (status, body)
    /// and records (method, path+query, authorization, body).
    /// (method, path+query, authorization, body)
    pub type SeenRequest = (String, String, Option<String>, String);

    #[derive(Clone, Default)]
    pub struct Mock {
        pub script: Arc<Mutex<Vec<(u16, String)>>>,
        pub seen: Arc<Mutex<Vec<SeenRequest>>>,
    }

    async fn handler(
        State(mock): State<Mock>,
        method: axum::http::Method,
        uri: axum::http::Uri,
        headers: HeaderMap,
        body: String,
    ) -> impl IntoResponse {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        mock.seen.lock().unwrap().push((
            method.to_string(),
            uri.path_and_query()
                .map(|p| p.to_string())
                .unwrap_or_default(),
            auth,
            body,
        ));
        let mut script = mock.script.lock().unwrap();
        let (status, body) = if script.is_empty() {
            (500, "unscripted".to_string())
        } else {
            script.remove(0)
        };
        (
            axum::http::StatusCode::from_u16(status).unwrap(),
            [("content-type", "application/json")],
            body,
        )
    }

    pub async fn serve(script: Vec<(u16, String)>) -> (Mock, String) {
        let mock = Mock::default();
        mock.script.lock().unwrap().extend(script);
        let app = Router::new().fallback(handler).with_state(mock.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (mock, base)
    }

    struct Refreshing;

    #[async_trait::async_trait]
    impl TokenStore for Refreshing {
        async fn load(&self) -> Result<StoredToken> {
            Ok(token("old-token"))
        }
        async fn refresh(&self, _current: &StoredToken) -> Result<StoredToken> {
            Ok(token("new-token"))
        }
    }

    fn token(access: &str) -> StoredToken {
        StoredToken {
            access_token: access.into(),
            refresh_token: Some("refresh".into()),
            expires_at: None,
            id_token: None,
        }
    }

    pub fn tokens() -> Arc<AccessTokenSource> {
        Arc::new(AccessTokenSource::new(
            "a".into(),
            token("old-token"),
            Arc::new(Refreshing),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let (pool, _) = crate::db::create_pool("sqlite::memory:").await.unwrap();
        sqlx::query("INSERT INTO accounts (id, name, email, provider_type, auth_type) VALUES ('a','A','a@example.test','gmail','oauth2')")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    fn contact(id: &str, name: Option<&str>, emails: &[&str]) -> RemoteContact {
        RemoteContact {
            external_id: id.into(),
            display_name: name.map(Into::into),
            emails: emails.iter().map(|e| e.to_string()).collect(),
        }
    }

    #[test]
    fn clean_email_rejects_junk_and_strips_mailto() {
        assert_eq!(clean_email(" mailto:a@b.test "), Some("a@b.test".into()));
        assert_eq!(clean_email("no-at-sign"), None);
        assert_eq!(clean_email("@b.test"), None);
        assert_eq!(clean_email("a b@c.test"), None);
    }

    #[tokio::test]
    async fn migration_creates_contacts_table_with_unique_constraint() {
        let pool = pool().await;
        let insert = "INSERT INTO contacts (account_id, source, external_id, email) VALUES ('a','manual','x','x@example.test')";
        sqlx::query(insert).execute(&pool).await.unwrap();
        assert!(sqlx::query(insert).execute(&pool).await.is_err());
        let bad_source = "INSERT INTO contacts (account_id, source, external_id, email) VALUES ('a','bogus','x','x@example.test')";
        assert!(sqlx::query(bad_source).execute(&pool).await.is_err());
        let version: i64 = sqlx::query_scalar("SELECT MAX(version) FROM schema_migrations")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(
            version >= 38,
            "contacts migration (38) applied, got {version}"
        );
    }

    #[tokio::test]
    async fn replace_contacts_replaces_only_that_source_and_dedupes() {
        let pool = pool().await;
        sqlx::query("INSERT INTO contacts (account_id, source, external_id, email) VALUES ('a','manual','m','m@example.test')")
            .execute(&pool)
            .await
            .unwrap();
        let first = vec![
            contact(
                "1",
                Some("Ada"),
                &["ada@example.test", "ADA@example.test", "junk"],
            ),
            contact("2", None, &["bob@example.test"]),
        ];
        let stored = replace_contacts(&pool, "a", ContactSourceKind::GooglePeople, &first)
            .await
            .unwrap();
        assert_eq!(stored, 2);
        let second = vec![contact("3", Some("Cy"), &["cy@example.test"])];
        replace_contacts(&pool, "a", ContactSourceKind::GooglePeople, &second)
            .await
            .unwrap();
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT source, email FROM contacts ORDER BY email")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            rows,
            vec![
                ("google_people".into(), "cy@example.test".into()),
                ("manual".into(), "m@example.test".into()),
            ]
        );
    }

    #[tokio::test]
    async fn contacts_are_removed_with_their_account() {
        let pool = pool().await;
        replace_contacts(
            &pool,
            "a",
            ContactSourceKind::CardDav,
            &[contact("1", None, &["x@example.test"])],
        )
        .await
        .unwrap();
        sqlx::query("DELETE FROM accounts WHERE id = 'a'")
            .execute(&pool)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM contacts")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}
