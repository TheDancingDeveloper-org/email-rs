//! CardDAV (RFC 6352): an `addressbook-query` REPORT on the configured
//! address-book collection, returning every vCard, parsed for FN/N, EMAIL
//! and UID.

use async_trait::async_trait;

use super::{check_status, ContactSource, ContactSourceKind, RemoteContact};
use crate::error::{AppError, Result};

const REPORT_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<C:addressbook-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
  <D:prop>
    <D:getetag/>
    <C:address-data>
      <C:prop name="UID"/>
      <C:prop name="FN"/>
      <C:prop name="N"/>
      <C:prop name="EMAIL"/>
    </C:address-data>
  </D:prop>
</C:addressbook-query>"#;

/// Cap on the multistatus body we are willing to parse.
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

pub struct CardDavClient {
    url: reqwest::Url,
    username: String,
    password: String,
    http: reqwest::Client,
}

/// The address-book URL must be HTTPS; plain HTTP is allowed only to a
/// loopback host, since the password travels in every request.
pub fn validate_url(raw: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw.trim())
        .map_err(|_| AppError::Validation("CardDAV URL is not a valid URL".into()))?;
    let host = url.host_str().unwrap_or("");
    let loopback = host == "localhost"
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    match url.scheme() {
        "https" => Ok(url),
        "http" if loopback => Ok(url),
        _ => Err(AppError::Validation(
            "CardDAV URL must use https".to_string(),
        )),
    }
}

impl CardDavClient {
    pub fn new(url: &str, username: String, password: String) -> Result<Self> {
        Ok(Self {
            url: validate_url(url)?,
            username,
            password,
            // Never follow a redirect with the credentials attached.
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|e| AppError::Internal(e.into()))?,
        })
    }
}

#[async_trait]
impl ContactSource for CardDavClient {
    fn kind(&self) -> ContactSourceKind {
        ContactSourceKind::CardDav
    }

    async fn fetch_contacts(&self) -> Result<Vec<RemoteContact>> {
        let method = reqwest::Method::from_bytes(b"REPORT").expect("valid method");
        let response = self
            .http
            .request(method, self.url.clone())
            .basic_auth(&self.username, Some(&self.password))
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(REPORT_BODY)
            .send()
            .await
            .map_err(|_| AppError::Transient("CardDAV request failed".into()))?;
        let response = check_status("CardDAV", response).await?;
        let bytes = response
            .bytes()
            .await
            .map_err(|_| AppError::Transient("CardDAV response failed".into()))?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(AppError::Provider("CardDAV response too large".into()));
        }
        let body = std::str::from_utf8(&bytes)
            .map_err(|_| AppError::Provider("CardDAV response is not UTF-8".into()))?;
        parse_multistatus(body)
    }
}

/// Parse a WebDAV multistatus of address-data responses into contacts. The
/// vCard UID is the external id, falling back to the resource href.
pub fn parse_multistatus(body: &str) -> Result<Vec<RemoteContact>> {
    let document = roxmltree::Document::parse(body)
        .map_err(|_| AppError::Provider("invalid CardDAV multistatus XML".into()))?;
    let mut contacts = Vec::new();
    for response in document
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "response")
    {
        let href = response
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "href")
            .and_then(|n| n.text())
            .map(str::trim)
            .unwrap_or_default();
        let Some(data) = response
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "address-data")
            .and_then(|n| n.text())
        else {
            continue;
        };
        for card in parse_vcards(data) {
            let external_id = card
                .uid
                .filter(|uid| !uid.is_empty())
                .unwrap_or_else(|| href.to_string());
            if external_id.is_empty() || card.emails.is_empty() {
                continue;
            }
            contacts.push(RemoteContact {
                external_id,
                display_name: card.name,
                emails: card.emails,
            });
        }
    }
    Ok(contacts)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct VCard {
    pub uid: Option<String>,
    pub name: Option<String>,
    pub emails: Vec<String>,
}

/// Undo RFC 6350 text escaping (`\n`, `\,`, `\;`, `\\`).
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Build a display name from the structured `N` property
/// (family;given;additional;prefix;suffix).
fn name_from_n(value: &str) -> Option<String> {
    let parts: Vec<String> = split_unescaped(value, ';')
        .iter()
        .map(|p| unescape(p))
        .collect();
    let given = parts.get(1).map(String::as_str).unwrap_or("");
    let family = parts.first().map(String::as_str).unwrap_or("");
    let joined = format!("{given} {family}").trim().to_string();
    (!joined.is_empty()).then_some(joined)
}

fn split_unescaped(value: &str, separator: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            parts.last_mut().unwrap().push('\\');
            parts.last_mut().unwrap().push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == separator {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts
}

/// Parse one or more vCards (3.0 or 4.0) from text: lines are unfolded,
/// property groups (`item1.EMAIL`) and parameters (`EMAIL;TYPE=work`) are
/// ignored, and every EMAIL is kept.
pub fn parse_vcards(text: &str) -> Vec<VCard> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        lines.push(line.to_string());
    }

    let mut cards = Vec::new();
    let mut current: Option<VCard> = None;
    let mut structured_name: Option<String> = None;
    for line in lines {
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let property = head.split(';').next().unwrap_or("");
        let property = property
            .rsplit_once('.')
            .map_or(property, |(_, name)| name)
            .to_ascii_uppercase();
        match property.as_str() {
            "BEGIN" if value.trim().eq_ignore_ascii_case("VCARD") => {
                current = Some(VCard::default());
                structured_name = None;
            }
            "END" if value.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(mut card) = current.take() {
                    if card.name.is_none() {
                        card.name = structured_name.take();
                    }
                    cards.push(card);
                }
            }
            "FN" => {
                if let Some(card) = current.as_mut() {
                    let name = unescape(value);
                    if !name.is_empty() {
                        card.name = Some(name);
                    }
                }
            }
            "N" => structured_name = name_from_n(value),
            "UID" => {
                if let Some(card) = current.as_mut() {
                    card.uid = Some(value.trim().to_string());
                }
            }
            "EMAIL" => {
                if let Some(card) = current.as_mut() {
                    if let Some(email) = super::clean_email(&unescape(value)) {
                        card.emails.push(email);
                    }
                }
            }
            _ => {}
        }
    }
    cards
}

#[cfg(test)]
mod tests {
    use super::super::test_support::serve;
    use super::*;

    const MULTISTATUS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
  <d:response>
    <d:href>/addressbooks/a/default/1.vcf</d:href>
    <d:propstat><d:prop>
      <d:getetag>"1"</d:getetag>
      <card:address-data>BEGIN:VCARD
VERSION:3.0
UID:uid-1
FN:Ada Lovelace
item1.EMAIL;TYPE=INTERNET:ada@example.test
EMAIL;TYPE=work:ada@work.exam
 ple.test
END:VCARD
</card:address-data>
    </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
  <d:response>
    <d:href>/addressbooks/a/default/2.vcf</d:href>
    <d:propstat><d:prop>
      <card:address-data>BEGIN:VCARD&#13;
VERSION:4.0&#13;
N:Babbage;Charles;;;&#13;
EMAIL:mailto:charles@example.test&#13;
END:VCARD&#13;
</card:address-data>
    </d:prop></d:propstat>
  </d:response>
  <d:response>
    <d:href>/addressbooks/a/default/3.vcf</d:href>
    <d:propstat><d:prop>
      <card:address-data>BEGIN:VCARD
FN:No Email
END:VCARD
</card:address-data>
    </d:prop></d:propstat>
  </d:response>
</d:multistatus>"#;

    #[test]
    fn parses_vcard_folding_groups_escapes_and_n_fallback() {
        let cards = parse_vcards(
            "BEGIN:VCARD\r\nFN:Doe\\, Jane\r\nEMAIL;TYPE=home:jane@exa\r\n mple.test\r\nEND:VCARD\r\nBEGIN:VCARD\r\nN:Smith;John;;;\r\nEMAIL:john@example.test\r\nEND:VCARD\r\n",
        );
        assert_eq!(
            cards,
            vec![
                VCard {
                    uid: None,
                    name: Some("Doe, Jane".into()),
                    emails: vec!["jane@example.test".into()],
                },
                VCard {
                    uid: None,
                    name: Some("John Smith".into()),
                    emails: vec!["john@example.test".into()],
                },
            ]
        );
    }

    #[test]
    fn parses_multistatus_with_uid_and_href_fallback() {
        let contacts = parse_multistatus(MULTISTATUS).unwrap();
        assert_eq!(
            contacts,
            vec![
                RemoteContact {
                    external_id: "uid-1".into(),
                    display_name: Some("Ada Lovelace".into()),
                    emails: vec!["ada@example.test".into(), "ada@work.example.test".into()],
                },
                RemoteContact {
                    external_id: "/addressbooks/a/default/2.vcf".into(),
                    display_name: Some("Charles Babbage".into()),
                    emails: vec!["charles@example.test".into()],
                },
            ]
        );
    }

    #[test]
    fn url_must_be_https_unless_loopback() {
        assert!(validate_url("https://dav.example.test/ab/").is_ok());
        assert!(validate_url("http://127.0.0.1:8080/ab/").is_ok());
        assert!(validate_url("http://dav.example.test/ab/").is_err());
        assert!(validate_url("ftp://dav.example.test/").is_err());
    }

    #[tokio::test]
    async fn fetch_sends_report_with_basic_auth() {
        let (mock, base) = serve(vec![(207, MULTISTATUS.to_string())]).await;
        let client = CardDavClient::new(
            &format!("{base}/addressbooks/a/default/"),
            "a@example.test".into(),
            "pw".into(),
        )
        .unwrap();
        let contacts = client.fetch_contacts().await.unwrap();
        assert_eq!(contacts.len(), 2);
        let seen = mock.seen.lock().unwrap();
        assert_eq!(seen[0].0, "REPORT");
        assert_eq!(seen[0].1, "/addressbooks/a/default/");
        assert!(seen[0].2.as_deref().unwrap().starts_with("Basic "));
        assert!(seen[0].3.contains("addressbook-query"));
    }

    #[tokio::test]
    async fn unauthorized_is_an_auth_error() {
        let (_mock, base) = serve(vec![(401, String::new())]).await;
        let client = CardDavClient::new(&base, "u".into(), "p".into()).unwrap();
        assert!(matches!(
            client.fetch_contacts().await.unwrap_err(),
            AppError::Auth(_)
        ));
    }
}
