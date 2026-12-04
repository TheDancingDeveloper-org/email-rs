//! Microsoft Graph personal contacts: `/me/contacts`.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;

use super::{check_status, is_unauthorized, ContactSource, ContactSourceKind, RemoteContact};
use crate::auth::token_source::{with_fresh_token, AccessTokenSource};
use crate::error::{AppError, Result};

/// The only host the bearer token is sent to in production.
pub const DEFAULT_BASE_URL: &str = "https://graph.microsoft.com/v1.0";

const MAX_PAGES: usize = 200;

#[derive(Debug, Deserialize)]
pub(crate) struct ContactsPage {
    #[serde(default)]
    value: Vec<GraphContact>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphContact {
    id: String,
    display_name: Option<String>,
    #[serde(default)]
    email_addresses: Vec<GraphEmail>,
}

#[derive(Debug, Deserialize)]
struct GraphEmail {
    name: Option<String>,
    address: Option<String>,
}

pub(crate) fn parse_page(page: ContactsPage) -> (Vec<RemoteContact>, Option<String>) {
    let contacts = page
        .value
        .into_iter()
        .filter_map(|contact| {
            let fallback_name = contact
                .email_addresses
                .iter()
                .find_map(|e| e.name.clone().filter(|n| !n.trim().is_empty()));
            let emails: Vec<String> = contact
                .email_addresses
                .into_iter()
                .filter_map(|e| e.address)
                .collect();
            (!emails.is_empty()).then(|| RemoteContact {
                external_id: contact.id,
                display_name: contact
                    .display_name
                    .filter(|n| !n.trim().is_empty())
                    .or(fallback_name),
                emails,
            })
        })
        .collect();
    (contacts, page.next_link)
}

pub struct GraphContactsClient {
    base_url: String,
    tokens: Arc<AccessTokenSource>,
    http: reqwest::Client,
}

impl GraphContactsClient {
    pub fn new(base_url: &str, tokens: Arc<AccessTokenSource>) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            tokens,
            http: reqwest::Client::new(),
        }
    }

    /// A nextLink is followed only on the Graph origin, so the bearer token
    /// is never sent elsewhere.
    fn same_origin(&self, link: &str) -> bool {
        match (
            reqwest::Url::parse(&self.base_url),
            reqwest::Url::parse(link),
        ) {
            (Ok(base), Ok(link)) => {
                base.scheme() == link.scheme()
                    && base.host_str() == link.host_str()
                    && base.port_or_known_default() == link.port_or_known_default()
            }
            _ => false,
        }
    }

    async fn page(&self, token: &str, url: &str) -> Result<ContactsPage> {
        let response = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| AppError::Transient("Graph contacts request failed".into()))?;
        check_status("Microsoft Graph", response)
            .await?
            .json()
            .await
            .map_err(|_| AppError::Provider("invalid Graph contacts response".into()))
    }
}

#[async_trait]
impl ContactSource for GraphContactsClient {
    fn kind(&self) -> ContactSourceKind {
        ContactSourceKind::MicrosoftGraph
    }

    async fn fetch_contacts(&self) -> Result<Vec<RemoteContact>> {
        let mut url = format!(
            "{}/me/contacts?$select=id,displayName,emailAddresses&$top=100",
            self.base_url
        );
        let mut contacts = Vec::new();
        for _ in 0..MAX_PAGES {
            let current = url.clone();
            let page = with_fresh_token(&self.tokens, is_unauthorized, |token| {
                let current = current.clone();
                async move { self.page(&token, &current).await }
            })
            .await?;
            let (mut batch, next) = parse_page(page);
            contacts.append(&mut batch);
            match next {
                Some(next) if self.same_origin(&next) => url = next,
                Some(_) => {
                    return Err(AppError::Provider(
                        "Graph contacts nextLink left the Graph origin".into(),
                    ))
                }
                None => return Ok(contacts),
            }
        }
        Err(AppError::Provider(format!(
            "Graph contacts returned more than {MAX_PAGES} pages"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{serve, tokens};
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_contacts_with_name_fallback() {
        let page: ContactsPage = serde_json::from_value(json!({
            "value": [
                {"id": "c1", "displayName": "",
                 "emailAddresses": [{"name": "Ada L", "address": "ada@example.test"}]},
                {"id": "c2", "displayName": "Nobody", "emailAddresses": []}
            ],
            "@odata.nextLink": "https://graph.microsoft.com/v1.0/me/contacts?$skip=100"
        }))
        .unwrap();
        let (contacts, next) = parse_page(page);
        assert!(next.is_some());
        assert_eq!(
            contacts,
            vec![RemoteContact {
                external_id: "c1".into(),
                display_name: Some("Ada L".into()),
                emails: vec!["ada@example.test".into()],
            }]
        );
    }

    #[tokio::test]
    async fn follows_next_link_on_same_origin() {
        let (mock, base) = serve(vec![]).await;
        mock.script.lock().unwrap().extend([
            (
                200,
                json!({"value": [{"id": "c1", "displayName": "A",
                        "emailAddresses": [{"address": "a@example.test"}]}],
                       "@odata.nextLink": format!("{base}/me/contacts?$skip=1")})
                .to_string(),
            ),
            (
                200,
                json!({"value": [{"id": "c2", "displayName": "B",
                        "emailAddresses": [{"address": "b@example.test"}]}]})
                .to_string(),
            ),
        ]);
        let contacts = GraphContactsClient::new(&base, tokens())
            .fetch_contacts()
            .await
            .unwrap();
        assert_eq!(contacts.len(), 2);
        let seen = mock.seen.lock().unwrap();
        assert!(seen[0].1.starts_with("/me/contacts?$select="));
        assert_eq!(seen[1].1, "/me/contacts?$skip=1");
        assert_eq!(seen[1].2.as_deref(), Some("Bearer old-token"));
    }

    #[tokio::test]
    async fn refuses_cross_origin_next_link() {
        let (_mock, base) = serve(vec![(
            200,
            json!({"value": [], "@odata.nextLink": "https://evil.example/steal"}).to_string(),
        )])
        .await;
        let error = GraphContactsClient::new(&base, tokens())
            .fetch_contacts()
            .await
            .unwrap_err();
        assert!(matches!(error, AppError::Provider(_)));
    }
}
