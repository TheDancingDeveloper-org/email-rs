//! Address-book sync: `POST /accounts/{id}/contacts/sync` pulls the account's
//! contacts from its provider into the `contacts` table.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    Json,
};
use email_types::{ContactSyncRequest, ContactSyncResult};

use crate::{
    contacts::{self, carddav},
    error::{AppError, Result},
    state::AppState,
};

pub async fn sync_contacts(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Option<Json<ContactSyncRequest>>,
) -> Result<Json<ContactSyncResult>> {
    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM accounts WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.pool)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("account {id} not found")));
    }
    if let Some(url) = body.and_then(|Json(body)| body.carddav_url) {
        let url = url.trim();
        let stored = if url.is_empty() {
            None
        } else {
            Some(carddav::validate_url(url)?.to_string())
        };
        sqlx::query("UPDATE accounts SET carddav_url = ? WHERE id = ?")
            .bind(stored)
            .bind(&id)
            .execute(&state.pool)
            .await?;
    }
    let source = contacts::source_for_account(&state.pool, &id).await?;
    let synced = contacts::sync_source(&state.pool, &id, source.as_ref()).await?;
    Ok(Json(ContactSyncResult {
        source: source.kind().as_str().to_string(),
        synced: synced as u64,
    }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;

    async fn setup() -> Arc<AppState> {
        let dir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        let path = dir.path().join("email.db").display().to_string();
        let (pool, has_fts) = crate::db::create_pool(&format!("sqlite:{path}"))
            .await
            .unwrap();
        Arc::new(AppState::new(pool, has_fts))
    }

    fn app(state: Arc<AppState>) -> axum::Router {
        axum::Router::new()
            .route(
                "/accounts/{id}/contacts/sync",
                axum::routing::post(sync_contacts),
            )
            .with_state(state)
    }

    async fn post(state: Arc<AppState>, uri: &str, body: &str) -> StatusCode {
        app(state)
            .oneshot(
                Request::post(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn unknown_account_is_404() {
        let state = setup().await;
        assert_eq!(
            post(state, "/accounts/missing/contacts/sync", "{}").await,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn rejects_plain_http_carddav_url_and_keeps_setting() {
        let state = setup().await;
        let sealed = crate::credentials::seal("pw").unwrap();
        sqlx::query("INSERT INTO accounts (id, name, email, provider_type, auth_type, password) VALUES ('a','A','a@example.test','imap','basic',?)")
            .bind(sealed)
            .execute(&state.pool)
            .await
            .unwrap();
        let status = post(
            state.clone(),
            "/accounts/a/contacts/sync",
            r#"{"carddavUrl":"http://dav.example.test/ab/"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let url: Option<String> =
            sqlx::query_scalar("SELECT carddav_url FROM accounts WHERE id = 'a'")
                .fetch_one(&state.pool)
                .await
                .unwrap();
        assert_eq!(url, None);
    }

    #[tokio::test]
    async fn password_account_without_carddav_url_is_unsupported() {
        let state = setup().await;
        let sealed = crate::credentials::seal("pw").unwrap();
        sqlx::query("INSERT INTO accounts (id, name, email, provider_type, auth_type, password) VALUES ('a','A','a@example.test','imap','basic',?)")
            .bind(sealed)
            .execute(&state.pool)
            .await
            .unwrap();
        assert_eq!(
            post(state, "/accounts/a/contacts/sync", "{}").await,
            StatusCode::NOT_IMPLEMENTED
        );
    }

    #[tokio::test]
    async fn syncs_carddav_into_contacts_table() {
        let (_mock, base) = crate::contacts::test_support::serve(vec![(
            207,
            r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:carddav"><d:response><d:href>/ab/1.vcf</d:href><d:propstat><d:prop><c:address-data>BEGIN:VCARD
UID:u1
FN:Ada
EMAIL:ada@example.test
END:VCARD
</c:address-data></d:prop></d:propstat></d:response></d:multistatus>"#
                .to_string(),
        )])
        .await;
        let state = setup().await;
        let sealed = crate::credentials::seal("pw").unwrap();
        sqlx::query("INSERT INTO accounts (id, name, email, provider_type, auth_type, password) VALUES ('a','A','a@example.test','imap','basic',?)")
            .bind(sealed)
            .execute(&state.pool)
            .await
            .unwrap();
        let status = post(
            state.clone(),
            "/accounts/a/contacts/sync",
            &format!(r#"{{"carddavUrl":"{base}/ab/"}}"#),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let row: (String, String, Option<String>) =
            sqlx::query_as("SELECT source, email, display_name FROM contacts")
                .fetch_one(&state.pool)
                .await
                .unwrap();
        assert_eq!(
            row,
            (
                "carddav".into(),
                "ada@example.test".into(),
                Some("Ada".into())
            )
        );
    }
}
