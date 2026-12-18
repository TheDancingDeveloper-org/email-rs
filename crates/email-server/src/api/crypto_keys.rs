use std::sync::Arc;

use axum::{
    extract::{Path, State},
    Json,
};
use email_types::{CryptoKey, ImportCryptoKey};

use crate::error::Result;
use crate::state::AppState;

/// Stored keys and certificates, without private key material.
pub async fn list_keys(State(state): State<Arc<AppState>>) -> Result<Json<Vec<CryptoKey>>> {
    Ok(Json(crate::crypto_keys::list(&state.pool).await?))
}

/// Import an OpenPGP key or S/MIME certificate (with optional private key).
pub async fn import_key(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ImportCryptoKey>,
) -> Result<Json<CryptoKey>> {
    Ok(Json(crate::crypto_keys::import(&state.pool, body).await?))
}

pub async fn delete_key(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>> {
    crate::crypto_keys::delete(&state.pool, &id).await?;
    Ok(Json(serde_json::json!({ "status": "deleted" })))
}
