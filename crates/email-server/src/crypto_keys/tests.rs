use super::*;
use crate::crypto::tests::{
    pgp_key, pgp_public_armored, pgp_secret_armored, smime_p256, smime_rsa,
};

async fn pool() -> SqlitePool {
    crate::db::create_pool("sqlite::memory:").await.unwrap().0
}

fn import_req(protocol: SignatureProtocol, data: String) -> ImportCryptoKey {
    ImportCryptoKey {
        protocol,
        data,
        private_key: None,
        email: None,
        account_id: None,
    }
}

#[tokio::test]
async fn openpgp_secret_key_is_sealed_at_rest_and_redacted() {
    let pool = pool().await;
    let key = pgp_key("Alice Example <Alice@Example.com>");
    let armored = pgp_secret_armored(&key);
    let stored = import(
        &pool,
        import_req(SignatureProtocol::Openpgp, armored.clone()),
    )
    .await
    .unwrap();
    assert_eq!(stored.kind, CryptoKeyKind::OpenpgpSecret);
    assert_eq!(stored.email, "alice@example.com");
    assert_eq!(stored.name.as_deref(), Some("Alice Example"));
    assert!(stored.has_private_key);
    assert_eq!(
        stored.fingerprint,
        format!("{:X}", key.primary_key.fingerprint())
    );

    // The row never holds the secret key in the clear.
    let (public, private): (String, String) =
        sqlx::query_as("SELECT public_data, private_data FROM crypto_keys WHERE id = ?")
            .bind(&stored.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(public.contains("PUBLIC KEY BLOCK"));
    assert!(!private.contains("PRIVATE KEY BLOCK"));
    assert!(!private.contains(armored.lines().nth(3).unwrap()));
    assert!(crate::credentials::open(&private)
        .unwrap()
        .contains("PRIVATE KEY BLOCK"));

    // API output carries no key material at all.
    let listed = serde_json::to_string(&list(&pool).await.unwrap()).unwrap();
    assert!(!listed.contains("KEY BLOCK"));
    assert!(!listed.contains(&private));
    assert!(listed.contains(&stored.fingerprint));

    // Loaders round-trip it.
    let secret = openpgp_secret_key(&pool, "ALICE@example.com")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        secret.primary_key.fingerprint(),
        key.primary_key.fingerprint()
    );
    assert!(openpgp_public_key(&pool, "alice@example.com")
        .await
        .unwrap()
        .is_some());
    assert_eq!(trust_store(&pool).await.unwrap().openpgp_keys.len(), 1);
}

#[tokio::test]
async fn smime_certificate_with_key_is_sealed_and_loads() {
    let pool = pool().await;
    let (cert_pem, key_pem, _) = smime_rsa("Bob", "bob@example.com");
    let stored = import(
        &pool,
        ImportCryptoKey {
            protocol: SignatureProtocol::Smime,
            data: cert_pem.clone(),
            private_key: Some(key_pem.clone()),
            email: None,
            account_id: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(stored.kind, CryptoKeyKind::SmimeCertificateWithKey);
    assert_eq!(stored.email, "bob@example.com");
    assert!(stored.has_private_key);
    let private: String = sqlx::query_scalar("SELECT private_data FROM crypto_keys WHERE id = ?")
        .bind(&stored.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!private.contains("PRIVATE KEY"));
    assert!(smime_identity(&pool, "bob@example.com")
        .await
        .unwrap()
        .is_some());
    assert_eq!(smime_identities(&pool).await.unwrap().len(), 1);
    assert_eq!(trust_store(&pool).await.unwrap().certificates.len(), 1);

    // Certificate-only import, key bundled in one PEM text for P-256.
    let (ec_cert, ec_key, _) = smime_p256("Carol", "carol@example.com");
    let combined = import(
        &pool,
        import_req(SignatureProtocol::Smime, format!("{ec_cert}\n{ec_key}")),
    )
    .await
    .unwrap();
    assert_eq!(combined.kind, CryptoKeyKind::SmimeCertificateWithKey);
    let (dave_cert, _, _) = smime_p256("Dave", "dave@example.com");
    let public_only = import(&pool, import_req(SignatureProtocol::Smime, dave_cert))
        .await
        .unwrap();
    assert_eq!(public_only.kind, CryptoKeyKind::SmimeCertificate);
    assert!(!public_only.has_private_key);
    assert!(smime_identity(&pool, "dave@example.com")
        .await
        .unwrap()
        .is_none());
    assert!(smime_certificate(&pool, "dave@example.com")
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn import_rejects_bad_input_and_duplicates() {
    let pool = pool().await;
    let bad = import(
        &pool,
        import_req(SignatureProtocol::Openpgp, "nonsense".into()),
    )
    .await;
    assert!(matches!(bad, Err(AppError::Validation(_))));
    let bad = import(
        &pool,
        import_req(SignatureProtocol::Smime, "nonsense".into()),
    )
    .await;
    assert!(matches!(bad, Err(AppError::Validation(_))));

    // Key that does not belong to the certificate.
    let (cert, _, _) = smime_p256("A", "a@example.com");
    let (_, other_key, _) = smime_p256("B", "b@example.com");
    let mismatch = import(
        &pool,
        ImportCryptoKey {
            protocol: SignatureProtocol::Smime,
            data: cert,
            private_key: Some(other_key),
            email: None,
            account_id: None,
        },
    )
    .await;
    assert!(matches!(mismatch, Err(AppError::Validation(m)) if m.contains("does not belong")));

    let key = pgp_key("Alice <alice@example.com>");
    import(
        &pool,
        import_req(SignatureProtocol::Openpgp, pgp_public_armored(&key)),
    )
    .await
    .unwrap();
    let duplicate = import(
        &pool,
        import_req(SignatureProtocol::Openpgp, pgp_public_armored(&key)),
    )
    .await;
    assert!(matches!(duplicate, Err(AppError::Conflict(_))));

    let unknown_account = import(
        &pool,
        ImportCryptoKey {
            account_id: Some("nope".into()),
            ..import_req(SignatureProtocol::Openpgp, pgp_public_armored(&key))
        },
    )
    .await;
    assert!(matches!(unknown_account, Err(AppError::NotFound(_))));
}

#[tokio::test]
async fn delete_removes_key() {
    let pool = pool().await;
    let key = pgp_key("Alice <alice@example.com>");
    let stored = import(
        &pool,
        import_req(SignatureProtocol::Openpgp, pgp_public_armored(&key)),
    )
    .await
    .unwrap();
    assert_eq!(get(&pool, &stored.id).await.unwrap(), stored);
    delete(&pool, &stored.id).await.unwrap();
    assert!(list(&pool).await.unwrap().is_empty());
    assert!(matches!(
        delete(&pool, &stored.id).await,
        Err(AppError::NotFound(_))
    ));
    assert!(openpgp_public_key(&pool, "alice@example.com")
        .await
        .unwrap()
        .is_none());
}

#[test]
fn bare_address_strips_display_name() {
    assert_eq!(
        bare_address("Alice <Alice@Example.com>"),
        "alice@example.com"
    );
    assert_eq!(bare_address(" bob@example.com "), "bob@example.com");
}
