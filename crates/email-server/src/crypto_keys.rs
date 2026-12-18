//! Store of OpenPGP keys and S/MIME certificates used to sign, encrypt,
//! decrypt and verify messages (`/api/v1/crypto/keys`).
//!
//! Public material (OpenPGP public keys, X.509 certificates) is stored as
//! text. Private material (OpenPGP secret keys, PKCS#8 private keys) is sealed
//! with the credential key ([`crate::credentials::seal`]) and is never
//! returned by the API or written to logs.

use der::{Decode, Encode};
use email_types::{CryptoKey, CryptoKeyKind, ImportCryptoKey, SignatureProtocol};
use pgp::composed::{Deserializable, SignedPublicKey, SignedSecretKey};
use pgp::types::KeyDetails;
use sqlx::SqlitePool;
use uuid::Uuid;
use x509_cert::Certificate;

use crate::error::{AppError, Result};
use crate::signature::TrustStore;

/// Largest key/certificate text accepted on import.
const MAX_IMPORT_BYTES: usize = 256 * 1024;

/// An S/MIME private key.
#[derive(Clone)]
pub enum SmimePrivateKey {
    Rsa(Box<rsa::RsaPrivateKey>),
    P256(p256::SecretKey),
}

impl std::fmt::Debug for SmimePrivateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print key material.
        match self {
            Self::Rsa(_) => f.write_str("SmimePrivateKey::Rsa(..)"),
            Self::P256(_) => f.write_str("SmimePrivateKey::P256(..)"),
        }
    }
}

/// An S/MIME certificate together with its private key.
#[derive(Clone, Debug)]
pub struct SmimeIdentity {
    pub certificate: Certificate,
    pub key: SmimePrivateKey,
}

/// Parsed import, ready to store.
struct ParsedKey {
    kind: CryptoKeyKind,
    email: String,
    name: Option<String>,
    fingerprint: String,
    public_data: String,
    private_data: Option<String>,
}

fn protocol_str(protocol: SignatureProtocol) -> &'static str {
    match protocol {
        SignatureProtocol::Openpgp => "openpgp",
        SignatureProtocol::Smime => "smime",
    }
}

fn parse_protocol(value: &str) -> Result<SignatureProtocol> {
    match value {
        "openpgp" => Ok(SignatureProtocol::Openpgp),
        "smime" => Ok(SignatureProtocol::Smime),
        other => Err(AppError::Internal(anyhow::anyhow!(
            "unknown stored crypto protocol {other}"
        ))),
    }
}

fn kind_str(kind: CryptoKeyKind) -> &'static str {
    match kind {
        CryptoKeyKind::OpenpgpPublic => "openpgp_public",
        CryptoKeyKind::OpenpgpSecret => "openpgp_secret",
        CryptoKeyKind::SmimeCertificate => "smime_certificate",
        CryptoKeyKind::SmimeCertificateWithKey => "smime_certificate_with_key",
    }
}

fn parse_kind(value: &str) -> Result<CryptoKeyKind> {
    match value {
        "openpgp_public" => Ok(CryptoKeyKind::OpenpgpPublic),
        "openpgp_secret" => Ok(CryptoKeyKind::OpenpgpSecret),
        "smime_certificate" => Ok(CryptoKeyKind::SmimeCertificate),
        "smime_certificate_with_key" => Ok(CryptoKeyKind::SmimeCertificateWithKey),
        other => Err(AppError::Internal(anyhow::anyhow!(
            "unknown stored crypto key kind {other}"
        ))),
    }
}

fn normalize_email(email: &str) -> Result<String> {
    let email = email.trim().to_ascii_lowercase();
    if email.is_empty() || !email.contains('@') || email.len() > 320 {
        return Err(AppError::Validation(
            "the key or certificate has no usable email address; pass `email`".into(),
        ));
    }
    Ok(email)
}

/// Lower-case bare address from `Name <addr>` or `addr`.
pub fn bare_address(value: &str) -> String {
    let value = value.trim();
    let addr = match (value.rfind('<'), value.rfind('>')) {
        (Some(start), Some(end)) if start < end => &value[start + 1..end],
        _ => value,
    };
    addr.trim().to_ascii_lowercase()
}

// ---------------------------------------------------------------------------
// Parsing

/// Parse an armored OpenPGP secret key. Only unprotected keys are accepted:
/// the store seals them at rest and has no way to ask for a passphrase.
pub fn parse_openpgp_secret(text: &str) -> Option<SignedSecretKey> {
    SignedSecretKey::from_string(text)
        .ok()
        .map(|(key, _)| key)
        .or_else(|| {
            SignedSecretKey::from_reader_single(text.as_bytes())
                .ok()
                .map(|(key, _)| key)
        })
}

pub fn parse_openpgp_public(text: &str) -> Option<SignedPublicKey> {
    SignedPublicKey::from_string(text)
        .ok()
        .map(|(key, _)| key)
        .or_else(|| {
            SignedPublicKey::from_reader_single(text.as_bytes())
                .ok()
                .map(|(key, _)| key)
        })
}

/// PEM blocks in `text` as (label, DER).
fn pem_blocks(text: &str) -> Vec<(String, Vec<u8>)> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("-----BEGIN ") {
        let after = &rest[start..];
        let Some(label_end) = after["-----BEGIN ".len()..].find("-----") else {
            break;
        };
        let label = &after["-----BEGIN ".len().."-----BEGIN ".len() + label_end];
        let end_marker = format!("-----END {label}-----");
        let Some(end) = after.find(&end_marker) else {
            break;
        };
        let block = &after[..end + end_marker.len()];
        if let Ok((label, der)) = der::pem::decode_vec(block.as_bytes()) {
            blocks.push((label.to_string(), der));
        }
        rest = &after[end + end_marker.len()..];
    }
    blocks
}

/// Parse a PKCS#8 (`PRIVATE KEY`) or PKCS#1 (`RSA PRIVATE KEY`) RSA key, or a
/// PKCS#8 / SEC1 (`EC PRIVATE KEY`) P-256 key.
fn parse_smime_private_key(label: &str, der: &[u8]) -> Option<SmimePrivateKey> {
    use p256::pkcs8::DecodePrivateKey as _;
    use rsa::pkcs1::DecodeRsaPrivateKey as _;
    match label {
        "PRIVATE KEY" => rsa::RsaPrivateKey::from_pkcs8_der(der)
            .ok()
            .map(|key| SmimePrivateKey::Rsa(Box::new(key)))
            .or_else(|| {
                p256::SecretKey::from_pkcs8_der(der)
                    .ok()
                    .map(SmimePrivateKey::P256)
            }),
        "RSA PRIVATE KEY" => rsa::RsaPrivateKey::from_pkcs1_der(der)
            .ok()
            .map(|key| SmimePrivateKey::Rsa(Box::new(key))),
        "EC PRIVATE KEY" => p256::SecretKey::from_sec1_der(der)
            .ok()
            .map(SmimePrivateKey::P256),
        _ => None,
    }
}

/// Whether `key` is the private half of `cert`'s public key.
fn key_matches_certificate(key: &SmimePrivateKey, cert: &Certificate) -> bool {
    use rsa::pkcs8::EncodePublicKey as _;
    let Ok(cert_spki) = cert.tbs_certificate.subject_public_key_info.to_der() else {
        return false;
    };
    let key_spki = match key {
        SmimePrivateKey::Rsa(key) => key.to_public_key().to_public_key_der().ok(),
        SmimePrivateKey::P256(key) => {
            use p256::pkcs8::EncodePublicKey as _;
            key.public_key().to_public_key_der().ok()
        }
    };
    key_spki.is_some_and(|spki| spki.as_bytes() == cert_spki.as_slice())
}

pub fn certificate_serial(cert: &Certificate) -> String {
    crate::signature::hex(cert.tbs_certificate.serial_number.as_bytes())
}

fn parse_import(req: &ImportCryptoKey) -> Result<ParsedKey> {
    if req.data.len() > MAX_IMPORT_BYTES
        || req.private_key.as_ref().map_or(0, String::len) > MAX_IMPORT_BYTES
    {
        return Err(AppError::PayloadTooLarge(
            "key or certificate is too large".into(),
        ));
    }
    match req.protocol {
        SignatureProtocol::Openpgp => parse_openpgp_import(req),
        SignatureProtocol::Smime => parse_smime_import(req),
    }
}

fn parse_openpgp_import(req: &ImportCryptoKey) -> Result<ParsedKey> {
    if req.private_key.is_some() {
        return Err(AppError::Validation(
            "privateKey is only used for S/MIME; put the OpenPGP secret key in `data`".into(),
        ));
    }
    let text = req.data.trim();
    if text.contains("PRIVATE KEY BLOCK") {
        let key = parse_openpgp_secret(text)
            .ok_or_else(|| AppError::Validation("unreadable OpenPGP secret key".into()))?;
        if key.primary_key.secret_params().is_encrypted()
            || key
                .secret_subkeys
                .iter()
                .any(|sub| sub.key.secret_params().is_encrypted())
        {
            return Err(AppError::Validation(
                "passphrase-protected OpenPGP secret keys are not supported; remove the passphrase before importing (the key is encrypted at rest by the server)".into(),
            ));
        }
        key.verify_bindings()
            .map_err(|_| AppError::Validation("OpenPGP secret key has invalid bindings".into()))?;
        let public = key.to_public_key();
        let (name, email) = crate::signature::openpgp_user(&public);
        let email = normalize_email(req.email.as_deref().or(email.as_deref()).unwrap_or(""))?;
        let public_data = public
            .to_armored_string(Default::default())
            .map_err(|e| AppError::Internal(anyhow::anyhow!("armor public key: {e}")))?;
        let secret_armored = key
            .to_armored_string(Default::default())
            .map_err(|e| AppError::Internal(anyhow::anyhow!("armor secret key: {e}")))?;
        Ok(ParsedKey {
            kind: CryptoKeyKind::OpenpgpSecret,
            email,
            name,
            fingerprint: format!("{:X}", key.primary_key.fingerprint()),
            public_data,
            private_data: Some(secret_armored),
        })
    } else {
        let key = parse_openpgp_public(text)
            .ok_or_else(|| AppError::Validation("unreadable OpenPGP public key".into()))?;
        key.verify_bindings()
            .map_err(|_| AppError::Validation("OpenPGP public key has invalid bindings".into()))?;
        let (name, email) = crate::signature::openpgp_user(&key);
        let email = normalize_email(req.email.as_deref().or(email.as_deref()).unwrap_or(""))?;
        let public_data = key
            .to_armored_string(Default::default())
            .map_err(|e| AppError::Internal(anyhow::anyhow!("armor public key: {e}")))?;
        Ok(ParsedKey {
            kind: CryptoKeyKind::OpenpgpPublic,
            email,
            name,
            fingerprint: format!("{:X}", key.primary_key.fingerprint()),
            public_data,
            private_data: None,
        })
    }
}

fn parse_smime_import(req: &ImportCryptoKey) -> Result<ParsedKey> {
    let mut blocks = pem_blocks(&req.data);
    if let Some(private_key) = &req.private_key {
        blocks.extend(pem_blocks(private_key));
    }
    let mut cert = None;
    let mut key = None;
    let mut key_pem = None;
    for (label, der) in &blocks {
        if label == "CERTIFICATE" {
            if cert.is_none() {
                cert =
                    Some(Certificate::from_der(der).map_err(|_| {
                        AppError::Validation("unreadable X.509 certificate".into())
                    })?);
            }
        } else if label.contains("PRIVATE KEY") {
            if label.contains("ENCRYPTED") {
                return Err(AppError::Validation(
                    "encrypted PKCS#8 private keys are not supported; export the key without a passphrase (the server encrypts it at rest)".into(),
                ));
            }
            let parsed = parse_smime_private_key(label, der).ok_or_else(|| {
                AppError::Validation(
                    "unsupported private key; use an RSA or ECDSA P-256 key".into(),
                )
            })?;
            key = Some(parsed);
            key_pem = Some(
                der::pem::encode_string(label, der::pem::LineEnding::LF, der)
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("encode key: {e}")))?,
            );
        }
    }
    if cert.is_none() && blocks.is_empty() {
        // Bare DER certificate, base64 encoded.
        use base64::Engine;
        let compact: String = req.data.split_whitespace().collect();
        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(compact) {
            cert = Certificate::from_der(&der).ok();
        }
    }
    let cert = cert.ok_or_else(|| {
        AppError::Validation("no X.509 certificate found; paste a PEM certificate".into())
    })?;
    if let Some(key) = &key {
        if !key_matches_certificate(key, &cert) {
            return Err(AppError::Validation(
                "the private key does not belong to the certificate".into(),
            ));
        }
    }
    let (name, email) = crate::signature::certificate_identity(&cert);
    let email = normalize_email(req.email.as_deref().or(email.as_deref()).unwrap_or(""))?;
    let cert_der = cert
        .to_der()
        .map_err(|e| AppError::Internal(anyhow::anyhow!("encode certificate: {e}")))?;
    let public_data =
        der::pem::encode_string("CERTIFICATE", der::pem::LineEnding::LF, &cert_der)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("encode certificate: {e}")))?;
    Ok(ParsedKey {
        kind: if key.is_some() {
            CryptoKeyKind::SmimeCertificateWithKey
        } else {
            CryptoKeyKind::SmimeCertificate
        },
        email,
        name,
        fingerprint: certificate_serial(&cert),
        public_data,
        private_data: key_pem,
    })
}

// ---------------------------------------------------------------------------
// CRUD

#[derive(sqlx::FromRow)]
struct KeyRow {
    id: String,
    account_id: Option<String>,
    protocol: String,
    kind: String,
    email: String,
    name: Option<String>,
    fingerprint: String,
    has_private_key: bool,
    created_at: String,
}

impl KeyRow {
    fn into_api(self) -> Result<CryptoKey> {
        Ok(CryptoKey {
            id: self.id,
            protocol: parse_protocol(&self.protocol)?,
            kind: parse_kind(&self.kind)?,
            email: self.email,
            name: self.name,
            fingerprint: self.fingerprint,
            has_private_key: self.has_private_key,
            account_id: self.account_id,
            created_at: self.created_at,
        })
    }
}

const KEY_COLUMNS: &str =
    "id, account_id, protocol, kind, email, name, fingerprint, has_private_key, created_at";

pub async fn import(pool: &SqlitePool, req: ImportCryptoKey) -> Result<CryptoKey> {
    if let Some(account_id) = &req.account_id {
        let exists: Option<String> = sqlx::query_scalar("SELECT id FROM accounts WHERE id = ?")
            .bind(account_id)
            .fetch_optional(pool)
            .await?;
        if exists.is_none() {
            return Err(AppError::NotFound(format!(
                "account {account_id} not found"
            )));
        }
    }
    let parsed = parse_import(&req)?;
    let sealed = crate::credentials::seal_optional(parsed.private_data.as_deref())?;
    let id = Uuid::new_v4().to_string();
    let inserted = sqlx::query(
        "INSERT INTO crypto_keys (id, account_id, protocol, kind, email, name, fingerprint, public_data, private_data, has_private_key) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&req.account_id)
    .bind(protocol_str(req.protocol))
    .bind(kind_str(parsed.kind))
    .bind(&parsed.email)
    .bind(&parsed.name)
    .bind(&parsed.fingerprint)
    .bind(&parsed.public_data)
    .bind(&sealed)
    .bind(sealed.is_some())
    .execute(pool)
    .await;
    match inserted {
        Ok(_) => {}
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            return Err(AppError::Conflict(format!(
                "a key with fingerprint {} for {} is already stored; delete it first",
                parsed.fingerprint, parsed.email
            )));
        }
        Err(error) => return Err(error.into()),
    }
    get(pool, &id).await
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<CryptoKey> {
    sqlx::query_as::<_, KeyRow>(&format!(
        "SELECT {KEY_COLUMNS} FROM crypto_keys WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("key {id} not found")))?
    .into_api()
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<CryptoKey>> {
    sqlx::query_as::<_, KeyRow>(&format!(
        "SELECT {KEY_COLUMNS} FROM crypto_keys ORDER BY lower(email), protocol, created_at, rowid"
    ))
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(KeyRow::into_api)
    .collect()
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<()> {
    let rows = sqlx::query("DELETE FROM crypto_keys WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if rows.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("key {id} not found")));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Loading for crypto operations

async fn public_rows(
    pool: &SqlitePool,
    protocol: SignatureProtocol,
    email: Option<&str>,
) -> Result<Vec<String>> {
    let rows: Vec<String> = match email {
        Some(email) => sqlx::query_scalar(
            "SELECT public_data FROM crypto_keys WHERE protocol = ? AND lower(email) = ? ORDER BY has_private_key DESC, created_at DESC, rowid DESC",
        )
        .bind(protocol_str(protocol))
        .bind(bare_address(email))
        .fetch_all(pool)
        .await?,
        None => sqlx::query_scalar(
            "SELECT public_data FROM crypto_keys WHERE protocol = ? ORDER BY created_at, rowid",
        )
        .bind(protocol_str(protocol))
        .fetch_all(pool)
        .await?,
    };
    Ok(rows)
}

async fn private_rows(
    pool: &SqlitePool,
    protocol: SignatureProtocol,
    email: Option<&str>,
) -> Result<Vec<(String, String)>> {
    let rows: Vec<(String, String)> = match email {
        Some(email) => sqlx::query_as(
            "SELECT public_data, private_data FROM crypto_keys WHERE protocol = ? AND has_private_key = 1 AND private_data IS NOT NULL AND lower(email) = ? ORDER BY created_at DESC, rowid DESC",
        )
        .bind(protocol_str(protocol))
        .bind(bare_address(email))
        .fetch_all(pool)
        .await?,
        None => sqlx::query_as(
            "SELECT public_data, private_data FROM crypto_keys WHERE protocol = ? AND has_private_key = 1 AND private_data IS NOT NULL ORDER BY created_at DESC, rowid DESC",
        )
        .bind(protocol_str(protocol))
        .fetch_all(pool)
        .await?,
    };
    rows.into_iter()
        .map(|(public, sealed)| Ok((public, crate::credentials::open(&sealed)?)))
        .collect()
}

/// Newest OpenPGP public key for `email` (taken from a secret key entry when
/// that is all that is stored).
pub async fn openpgp_public_key(pool: &SqlitePool, email: &str) -> Result<Option<SignedPublicKey>> {
    Ok(public_rows(pool, SignatureProtocol::Openpgp, Some(email))
        .await?
        .iter()
        .find_map(|text| parse_openpgp_public(text)))
}

/// Newest OpenPGP secret key for `email`.
pub async fn openpgp_secret_key(pool: &SqlitePool, email: &str) -> Result<Option<SignedSecretKey>> {
    Ok(private_rows(pool, SignatureProtocol::Openpgp, Some(email))
        .await?
        .iter()
        .find_map(|(_, secret)| parse_openpgp_secret(secret)))
}

/// Every stored OpenPGP secret key (for decryption).
pub async fn openpgp_secret_keys(pool: &SqlitePool) -> Result<Vec<SignedSecretKey>> {
    Ok(private_rows(pool, SignatureProtocol::Openpgp, None)
        .await?
        .iter()
        .filter_map(|(_, secret)| parse_openpgp_secret(secret))
        .collect())
}

fn parse_certificate_pem(text: &str) -> Option<Certificate> {
    pem_blocks(text)
        .into_iter()
        .find(|(label, _)| label == "CERTIFICATE")
        .and_then(|(_, der)| Certificate::from_der(&der).ok())
}

fn parse_identity(public: &str, private: &str) -> Option<SmimeIdentity> {
    let certificate = parse_certificate_pem(public)?;
    let key = pem_blocks(private)
        .into_iter()
        .find_map(|(label, der)| parse_smime_private_key(&label, &der))?;
    Some(SmimeIdentity { certificate, key })
}

/// Newest S/MIME certificate for `email`.
pub async fn smime_certificate(pool: &SqlitePool, email: &str) -> Result<Option<Certificate>> {
    Ok(public_rows(pool, SignatureProtocol::Smime, Some(email))
        .await?
        .iter()
        .find_map(|text| parse_certificate_pem(text)))
}

/// Newest S/MIME certificate with private key for `email`.
pub async fn smime_identity(pool: &SqlitePool, email: &str) -> Result<Option<SmimeIdentity>> {
    Ok(private_rows(pool, SignatureProtocol::Smime, Some(email))
        .await?
        .iter()
        .find_map(|(public, private)| parse_identity(public, private)))
}

/// Every stored S/MIME certificate with private key (for decryption).
pub async fn smime_identities(pool: &SqlitePool) -> Result<Vec<SmimeIdentity>> {
    Ok(private_rows(pool, SignatureProtocol::Smime, None)
        .await?
        .iter()
        .filter_map(|(public, private)| parse_identity(public, private))
        .collect())
}

/// The environment trust store plus every stored public key and
/// certificate, so imported keys verify signatures immediately.
pub async fn trust_store(pool: &SqlitePool) -> Result<TrustStore> {
    let mut store = crate::signature::trust_store().clone();
    for text in public_rows(pool, SignatureProtocol::Openpgp, None).await? {
        store.add_openpgp_key(text.as_bytes());
    }
    for text in public_rows(pool, SignatureProtocol::Smime, None).await? {
        store.add_certificates(text.as_bytes());
    }
    Ok(store)
}

#[cfg(test)]
mod tests;
