//! Google People API: `people/me/connections` (the user's "My Contacts").

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;

use super::{check_status, is_unauthorized, ContactSource, ContactSourceKind, RemoteContact};
use crate::auth::token_source::{with_fresh_token, AccessTokenSource};
use crate::error::{AppError, Result};

/// The only host the bearer token is sent to in production.
pub const DEFAULT_BASE_URL: &str = "https://people.googleapis.com";

/// Stop paging after this many pages (1000 contacts each).
const MAX_PAGES: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConnectionsPage {
    #[serde(default)]
    connections: Vec<Person>,
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    resource_name: String,
    #[serde(default)]
    names: Vec<Name>,
    #[serde(default)]
    email_addresses: Vec<EmailAddress>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Name {
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EmailAddress {
    value: Option<String>,
}

/// Map one connections page to contacts; people without an address are
/// skipped.
pub(crate) fn parse_page(page: ConnectionsPage) -> (Vec<RemoteContact>, Option<String>) {
    let contacts = page
        .connections
        .into_iter()
        .filter_map(|person| {
            let emails: Vec<String> = person
                .email_addresses
                .into_iter()
                .filter_map(|e| e.value)
                .collect();
            (!emails.is_empty()).then(|| RemoteContact {
                external_id: person.resource_name,
                display_name: person.names.into_iter().find_map(|n| n.display_name),
                emails,
            })
        })
        .collect();
    (
        contacts,
        page.next_page_token.filter(|token| !token.is_empty()),
    )
}

pub struct GooglePeopleClient {
    base_url: String,
    tokens: Arc<AccessTokenSource>,
    http: reqwest::Client,
}

impl GooglePeopleClient {
    pub fn new(base_url: &str, tokens: Arc<AccessTokenSource>) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            tokens,
            http: reqwest::Client::new(),
        }
    }

    async fn page(&self, token: &str, page_token: Option<&str>) -> Result<ConnectionsPage> {
        let mut request = self
            .http
            .get(format!("{}/v1/people/me/connections", self.base_url))
            .bearer_auth(token)
            .query(&[
                ("personFields", "names,emailAddresses"),
                ("pageSize", "1000"),
            ]);
        if let Some(page_token) = page_token {
            request = request.query(&[("pageToken", page_token)]);
        }
        let response = request
            .send()
            .await
            .map_err(|_| AppError::Transient("Google People request failed".into()))?;
        check_status("Google People", response)
            .await?
            .json()
            .await
            .map_err(|_| AppError::Provider("invalid Google People response".into()))
    }
}

#[async_trait]
impl ContactSource for GooglePeopleClient {
    fn kind(&self) -> ContactSourceKind {
        ContactSourceKind::GooglePeople
    }

    async fn fetch_contacts(&self) -> Result<Vec<RemoteContact>> {
        let mut contacts = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let current = page_token.clone();
            let page = with_fresh_token(&self.tokens, is_unauthorized, |token| {
                let current = current.clone();
                async move { self.page(&token, current.as_deref()).await }
            })
            .await?;
            let (mut batch, next) = parse_page(page);
            contacts.append(&mut batch);
            match next {
                Some(next) => page_token = Some(next),
                None => return Ok(contacts),
            }
        }
        Err(AppError::Provider(format!(
            "Google People returned more than {MAX_PAGES} pages"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{serve, tokens};
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_connections_and_skips_people_without_email() {
        let page: ConnectionsPage = serde_json::from_value(json!({
            "connections": [
                {"resourceName": "people/c1",
                 "names": [{"displayName": "Ada Lovelace"}],
                 "emailAddresses": [{"value": "ada@example.test"}, {"value": "ada@work.test"}]},
                {"resourceName": "people/c2", "names": [{"displayName": "No Mail"}]}
            ],
            "nextPageToken": "p2"
        }))
        .unwrap();
        let (contacts, next) = parse_page(page);
        assert_eq!(next.as_deref(), Some("p2"));
        assert_eq!(
            contacts,
            vec![RemoteContact {
                external_id: "people/c1".into(),
                display_name: Some("Ada Lovelace".into()),
                emails: vec!["ada@example.test".into(), "ada@work.test".into()],
            }]
        );
    }

    #[tokio::test]
    async fn fetch_pages_and_refreshes_once_on_401() {
        let (mock, base) = serve(vec![
            (401, "{}".into()),
            (
                200,
                json!({"connections": [{"resourceName": "people/c1",
                        "emailAddresses": [{"value": "a@example.test"}]}],
                       "nextPageToken": "p2"})
                .to_string(),
            ),
            (
                200,
                json!({"connections": [{"resourceName": "people/c2",
                        "names": [{"displayName": "B"}],
                        "emailAddresses": [{"value": "b@example.test"}]}]})
                .to_string(),
            ),
        ])
        .await;
        let client = GooglePeopleClient::new(&base, tokens());
        let contacts = client.fetch_contacts().await.unwrap();
        assert_eq!(contacts.len(), 2);
        let seen = mock.seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(seen[0].1.starts_with("/v1/people/me/connections?"));
        assert!(seen[0].1.contains("personFields=names%2CemailAddresses"));
        assert_eq!(seen[0].2.as_deref(), Some("Bearer old-token"));
        assert_eq!(seen[1].2.as_deref(), Some("Bearer new-token"));
        assert!(seen[2].1.contains("pageToken=p2"));
    }

    #[tokio::test]
    async fn forbidden_asks_to_reconnect() {
        let (_mock, base) = serve(vec![(403, "{}".into())]).await;
        let error = GooglePeopleClient::new(&base, tokens())
            .fetch_contacts()
            .await
            .unwrap_err();
        assert!(matches!(error, AppError::Auth(ref m) if m.contains("reconnect")));
    }
}
