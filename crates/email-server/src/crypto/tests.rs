use super::*;
use email_types::{CryptoKeyKind, ImportCryptoKey};
use pgp::composed::{EncryptionCaps, KeyType, SecretKeyParamsBuilder, SubkeyParamsBuilder};
use pgp::crypto::ecc_curve::ECCCurve;

// ---------------------------------------------------------------------------
// Fixtures (shared with the key store tests)

/// An OpenPGP key with an Ed25519 primary (sign) and X25519 encryption subkey.
pub(crate) fn pgp_key(uid: &str) -> SignedSecretKey {
    let mut encrypt = SubkeyParamsBuilder::default();
    encrypt
        .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
        .can_sign(false)
        .can_encrypt(EncryptionCaps::All)
        .can_authenticate(false);
    let mut params = SecretKeyParamsBuilder::default();
    params
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(uid.into())
        .subkeys(vec![encrypt.build().unwrap()]);
    params
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap()
}

pub(crate) fn pgp_secret_armored(key: &SignedSecretKey) -> String {
    key.to_armored_string(Default::default()).unwrap()
}

pub(crate) fn pgp_public_armored(key: &SignedSecretKey) -> String {
    key.to_public_key()
        .to_armored_string(Default::default())
        .unwrap()
}

/// RSA public key as rcgen subject key data.
struct RsaSubject {
    der: Vec<u8>,
}

impl rcgen::PublicKeyData for RsaSubject {
    fn der_bytes(&self) -> &[u8] {
        &self.der
    }
    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        &rcgen::PKCS_RSA_SHA256
    }
}

/// An S/MIME identity: a small RSA key (fast in debug builds) certified by
/// a throwaway ECDSA issuer, as (certificate PEM, PKCS#8 key PEM, identity).
pub(crate) fn smime_rsa(name: &str, email: &str) -> (String, String, SmimeIdentity) {
    use rsa::pkcs1::EncodeRsaPublicKey;
    use rsa::pkcs8::EncodePrivateKey;
    let key = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
    let subject = RsaSubject {
        der: key
            .to_public_key()
            .to_pkcs1_der()
            .unwrap()
            .as_bytes()
            .to_vec(),
    };
    let issuer_key = rcgen::KeyPair::generate().unwrap();
    let mut issuer_params = rcgen::CertificateParams::default();
    issuer_params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Test CA");
    issuer_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let issuer = rcgen::Issuer::new(issuer_params, issuer_key);
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    params.subject_alt_names = vec![rcgen::SanType::Rfc822Name(email.try_into().unwrap())];
    let cert = params.signed_by(&subject, &issuer).unwrap();
    let key_pem = key
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();
    let identity = SmimeIdentity {
        certificate: Certificate::from_der(cert.der()).unwrap(),
        key: SmimePrivateKey::Rsa(Box::new(key)),
    };
    (cert.pem(), key_pem, identity)
}

/// A self-signed P-256 S/MIME identity (signing only).
pub(crate) fn smime_p256(name: &str, email: &str) -> (String, String, SmimeIdentity) {
    use p256::pkcs8::DecodePrivateKey;
    let key_pair = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    params.subject_alt_names = vec![rcgen::SanType::Rfc822Name(email.try_into().unwrap())];
    let cert = params.self_signed(&key_pair).unwrap();
    let identity = SmimeIdentity {
        certificate: Certificate::from_der(cert.der()).unwrap(),
        key: SmimePrivateKey::P256(
            p256::SecretKey::from_pkcs8_der(&key_pair.serialize_der()).unwrap(),
        ),
    };
    (cert.pem(), key_pair.serialize_pem(), identity)
}

const PLAIN: &[u8] = b"From: Alice <alice@example.com>\r\n\
To: Bob <bob@example.com>\r\n\
Subject: secret plans\r\n\
Message-ID: <m1@example.com>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
Content-Transfer-Encoding: 7bit\r\n\
\r\n\
Meet at noon.\r\n";

fn options(protocol: SignatureProtocol, sign: bool, encrypt: bool) -> OutgoingOptions {
    OutgoingOptions {
        protocol,
        sign,
        encrypt,
    }
}

fn pgp_trust(keys: &[&SignedSecretKey]) -> TrustStore {
    let mut trust = TrustStore::default();
    for key in keys {
        assert!(trust.add_openpgp_key(pgp_public_armored(key).as_bytes()));
    }
    trust
}

fn smime_trust(identities: &[&SmimeIdentity]) -> TrustStore {
    let mut trust = TrustStore::default();
    for identity in identities {
        trust.certificates.push(identity.certificate.clone());
    }
    trust
}

fn body_text(entity: &[u8]) -> String {
    crate::providers::parse_message_body(0, entity)
        .unwrap()
        .text_body
        .unwrap_or_default()
}

fn outer_headers(raw: &[u8]) -> String {
    String::from_utf8_lossy(split_header_body(raw).0).into_owned()
}

// ---------------------------------------------------------------------------
// Outgoing structure

#[test]
fn split_entity_moves_content_headers_inside() {
    let (outer, entity) = split_entity(PLAIN);
    assert!(outer.contains("Subject: secret plans\r\n"));
    assert!(!outer.to_ascii_lowercase().contains("content-type"));
    assert!(!outer.contains("MIME-Version"));
    let entity = String::from_utf8(entity).unwrap();
    assert!(entity.starts_with("Content-Type: text/plain; charset=utf-8\r\n"));
    assert!(entity.ends_with("\r\n\r\nMeet at noon.\r\n"));
}

#[test]
fn request_without_protocol_is_rejected() {
    let req: SendRequest = serde_json::from_value(serde_json::json!({
        "accountId": "a", "to": ["b@example.com"], "cc": [], "bcc": [],
        "subject": "s", "textBody": "t", "inReplyTo": null, "sign": true
    }))
    .unwrap();
    assert!(matches!(
        OutgoingOptions::from_request(&req),
        Err(AppError::Validation(_))
    ));
    let plain: SendRequest = serde_json::from_value(serde_json::json!({
        "accountId": "a", "to": [], "cc": [], "bcc": [],
        "subject": "s", "textBody": "t", "inReplyTo": null
    }))
    .unwrap();
    assert!(OutgoingOptions::from_request(&plain).unwrap().is_none());
    assert!(!serde_json::to_string(&plain).unwrap().contains("sign"));
}

// ---------------------------------------------------------------------------
// OpenPGP

#[test]
fn openpgp_sign_then_verify() {
    let alice = pgp_key("Alice <alice@example.com>");
    let protection = Protection {
        options: options(SignatureProtocol::Openpgp, true, false),
        keys: OutgoingKeys::Openpgp {
            signer: Some(alice.clone()),
            recipients: vec![],
        },
    };
    let signed = protect(PLAIN, &protection).unwrap();
    let headers = outer_headers(&signed);
    assert!(headers.contains("multipart/signed"));
    assert!(headers.contains("application/pgp-signature"));
    assert!(headers.contains("Subject: secret plans"));
    assert!(crate::signature::headers_declare_signed(&headers));
    let result = crate::signature::verify_message(&signed, &pgp_trust(&[&alice]));
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
    assert_eq!(result.signer_email.as_deref(), Some("alice@example.com"));
    // The signed body survives LF-only transport.
    let lf = String::from_utf8(signed).unwrap().replace("\r\n", "\n");
    let result = crate::signature::verify_message(lf.as_bytes(), &pgp_trust(&[&alice]));
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
}

#[test]
fn openpgp_encrypt_then_decrypt() {
    let bob = pgp_key("Bob <bob@example.com>");
    let protection = Protection {
        options: options(SignatureProtocol::Openpgp, false, true),
        keys: OutgoingKeys::Openpgp {
            signer: None,
            recipients: vec![bob.to_public_key()],
        },
    };
    let encrypted = protect(PLAIN, &protection).unwrap();
    let text = String::from_utf8_lossy(&encrypted);
    assert!(!text.contains("Meet at noon"));
    assert!(text.contains("Version: 1"));
    assert!(headers_declare_encrypted(&outer_headers(&encrypted)));

    let keys = DecryptionKeys {
        openpgp: vec![bob],
        smime: vec![],
    };
    let decrypted = decrypt_message(&encrypted, &keys, &TrustStore::default());
    assert_eq!(decrypted.encryption.status, EncryptionStatus::Decrypted);
    assert_eq!(
        decrypted.encryption.protocol,
        Some(SignatureProtocol::Openpgp)
    );
    let entity = decrypted.entity.clone().unwrap();
    assert_eq!(body_text(&entity).trim(), "Meet at noon.");
    assert_eq!(
        inner_signature(&decrypted, &TrustStore::default()).status,
        SignatureVerificationStatus::Unsigned
    );
}

#[test]
fn openpgp_sign_encrypt_decrypt_verify() {
    let alice = pgp_key("Alice <alice@example.com>");
    let bob = pgp_key("Bob <bob@example.com>");
    let protection = Protection {
        options: options(SignatureProtocol::Openpgp, true, true),
        keys: OutgoingKeys::Openpgp {
            signer: Some(alice.clone()),
            recipients: vec![bob.to_public_key(), alice.to_public_key()],
        },
    };
    let encrypted = protect(PLAIN, &protection).unwrap();
    let trust = pgp_trust(&[&alice]);
    for reader in [&bob, &alice] {
        let keys = DecryptionKeys {
            openpgp: vec![reader.clone()],
            smime: vec![],
        };
        let decrypted = decrypt_message(&encrypted, &keys, &trust);
        assert_eq!(decrypted.encryption.status, EncryptionStatus::Decrypted);
        let signature = inner_signature(&decrypted, &trust);
        assert_eq!(
            signature.status,
            SignatureVerificationStatus::Valid,
            "{signature:?}"
        );
        assert_eq!(signature.signer_email.as_deref(), Some("alice@example.com"));
        assert_eq!(
            body_text(decrypted.entity.as_ref().unwrap()).trim(),
            "Meet at noon."
        );
    }
}

#[test]
fn openpgp_missing_decryption_key() {
    let bob = pgp_key("Bob <bob@example.com>");
    let mallory = pgp_key("Mallory <mallory@example.com>");
    let protection = Protection {
        options: options(SignatureProtocol::Openpgp, false, true),
        keys: OutgoingKeys::Openpgp {
            signer: None,
            recipients: vec![bob.to_public_key()],
        },
    };
    let encrypted = protect(PLAIN, &protection).unwrap();
    for keys in [
        DecryptionKeys::default(),
        DecryptionKeys {
            openpgp: vec![mallory],
            smime: vec![],
        },
    ] {
        let decrypted = decrypt_message(&encrypted, &keys, &TrustStore::default());
        assert_eq!(decrypted.encryption.status, EncryptionStatus::MissingKey);
        assert!(decrypted.entity.is_none());
    }
}

#[test]
fn openpgp_corrupted_ciphertext_is_error() {
    let bob = pgp_key("Bob <bob@example.com>");
    let protection = Protection {
        options: options(SignatureProtocol::Openpgp, false, true),
        keys: OutgoingKeys::Openpgp {
            signer: None,
            recipients: vec![bob.to_public_key()],
        },
    };
    let encrypted = String::from_utf8(protect(PLAIN, &protection).unwrap()).unwrap();
    let keys = DecryptionKeys {
        openpgp: vec![bob],
        smime: vec![],
    };
    // Garbage instead of an armored message.
    let start = encrypted.find("-----BEGIN PGP MESSAGE-----").unwrap();
    let end = encrypted.find("-----END PGP MESSAGE-----").unwrap() + 25;
    let garbage = format!(
        "{}not a pgp message\r\n{}",
        &encrypted[..start],
        &encrypted[end..]
    );
    let decrypted = decrypt_message(garbage.as_bytes(), &keys, &TrustStore::default());
    assert_eq!(decrypted.encryption.status, EncryptionStatus::Error);
    // Flipped bytes inside the armor.
    let lines: Vec<&str> = encrypted.split("\r\n").collect();
    let begin = lines
        .iter()
        .position(|line| line.starts_with("-----BEGIN PGP MESSAGE"))
        .unwrap();
    let mut tampered: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    for line in tampered.iter_mut().skip(begin + 3).take(3) {
        if line.len() > 10 && !line.starts_with('=') && !line.starts_with("-----") {
            let mut bytes = line.clone().into_bytes();
            bytes[5] = if bytes[5] == b'A' { b'B' } else { b'A' };
            *line = String::from_utf8(bytes).unwrap();
        }
    }
    let tampered = tampered.join("\r\n");
    let decrypted = decrypt_message(tampered.as_bytes(), &keys, &TrustStore::default());
    assert_ne!(decrypted.encryption.status, EncryptionStatus::Decrypted);
    assert!(decrypted.entity.is_none());
    // Missing ciphertext part.
    let truncated = &encrypted[..encrypted
        .find("Content-Type: application/octet-stream")
        .unwrap()];
    let decrypted = decrypt_message(truncated.as_bytes(), &keys, &TrustStore::default());
    assert_eq!(decrypted.encryption.status, EncryptionStatus::Error);
}

// ---------------------------------------------------------------------------
// S/MIME

#[test]
fn smime_sign_then_verify_rsa_and_p256() {
    let (_, _, rsa_identity) = smime_rsa("Alice", "alice@example.com");
    let (_, _, ec_identity) = smime_p256("Alice", "alice@example.com");
    for identity in [rsa_identity, ec_identity] {
        let protection = Protection {
            options: options(SignatureProtocol::Smime, true, false),
            keys: OutgoingKeys::Smime {
                signer: Some(identity.clone()),
                recipients: vec![],
            },
        };
        let signed = protect(PLAIN, &protection).unwrap();
        assert!(outer_headers(&signed).contains("application/pkcs7-signature"));
        let result = crate::signature::verify_message(&signed, &smime_trust(&[&identity]));
        assert_eq!(
            result.status,
            SignatureVerificationStatus::Valid,
            "{result:?}"
        );
        assert_eq!(result.signer_email.as_deref(), Some("alice@example.com"));
    }
}

#[test]
fn smime_encrypt_then_decrypt() {
    let (_, _, bob) = smime_rsa("Bob", "bob@example.com");
    let protection = Protection {
        options: options(SignatureProtocol::Smime, false, true),
        keys: OutgoingKeys::Smime {
            signer: None,
            recipients: vec![bob.certificate.clone()],
        },
    };
    let encrypted = protect(PLAIN, &protection).unwrap();
    let headers = outer_headers(&encrypted);
    assert!(headers.contains("application/pkcs7-mime; smime-type=enveloped-data"));
    assert!(!String::from_utf8_lossy(&encrypted).contains("Meet at noon"));
    let keys = DecryptionKeys {
        openpgp: vec![],
        smime: vec![bob],
    };
    let decrypted = decrypt_message(&encrypted, &keys, &TrustStore::default());
    assert_eq!(
        decrypted.encryption.status,
        EncryptionStatus::Decrypted,
        "{decrypted:?}"
    );
    assert_eq!(
        decrypted.encryption.protocol,
        Some(SignatureProtocol::Smime)
    );
    assert_eq!(
        body_text(decrypted.entity.as_ref().unwrap()).trim(),
        "Meet at noon."
    );
}

#[test]
fn smime_sign_encrypt_decrypt_verify() {
    let (_, _, alice) = smime_rsa("Alice", "alice@example.com");
    let (_, _, bob) = smime_rsa("Bob", "bob@example.com");
    let protection = Protection {
        options: options(SignatureProtocol::Smime, true, true),
        keys: OutgoingKeys::Smime {
            signer: Some(alice.clone()),
            recipients: vec![bob.certificate.clone(), alice.certificate.clone()],
        },
    };
    let encrypted = protect(PLAIN, &protection).unwrap();
    let trust = smime_trust(&[&alice]);
    for reader in [&bob, &alice] {
        let keys = DecryptionKeys {
            openpgp: vec![],
            smime: vec![reader.clone()],
        };
        let decrypted = decrypt_message(&encrypted, &keys, &trust);
        assert_eq!(decrypted.encryption.status, EncryptionStatus::Decrypted);
        let signature = inner_signature(&decrypted, &trust);
        assert_eq!(
            signature.status,
            SignatureVerificationStatus::Valid,
            "{signature:?}"
        );
        assert_eq!(signature.protocol, Some(SignatureProtocol::Smime));
        assert_eq!(
            body_text(decrypted.entity.as_ref().unwrap()).trim(),
            "Meet at noon."
        );
    }
}

#[test]
fn smime_missing_decryption_key_and_corruption() {
    let (_, _, bob) = smime_rsa("Bob", "bob@example.com");
    let (_, _, carol) = smime_rsa("Carol", "carol@example.com");
    let der = smime_envelope(
        b"Content-Type: text/plain\r\n\r\nhi\r\n",
        std::slice::from_ref(&bob.certificate),
    )
    .unwrap();
    let message = |der: &[u8]| {
        format!(
            "From: a@example.com\r\nContent-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            wrap_base64(der)
        )
        .into_bytes()
    };
    let only_carol = DecryptionKeys {
        openpgp: vec![],
        smime: vec![carol],
    };
    let result = decrypt_message(&message(&der), &only_carol, &TrustStore::default());
    assert_eq!(result.encryption.status, EncryptionStatus::MissingKey);

    let with_bob = DecryptionKeys {
        openpgp: vec![],
        smime: vec![bob],
    };
    // Flip a byte of the ciphertext (the tail of the DER).
    let mut corrupted = der.clone();
    let last = corrupted.len() - 3;
    corrupted[last] ^= 0xff;
    let result = decrypt_message(&message(&corrupted), &with_bob, &TrustStore::default());
    assert_ne!(result.encryption.status, EncryptionStatus::Decrypted);
    assert!(result.entity.is_none());
    // Truncated DER and non-base64 content.
    let result = decrypt_message(
        &message(&der[..der.len() / 2]),
        &with_bob,
        &TrustStore::default(),
    );
    assert_eq!(result.encryption.status, EncryptionStatus::Error);
    let bad = b"Content-Type: application/pkcs7-mime; smime-type=enveloped-data\r\nContent-Transfer-Encoding: base64\r\n\r\n!!!!\r\n";
    let result = decrypt_message(bad, &with_bob, &TrustStore::default());
    assert_eq!(result.encryption.status, EncryptionStatus::Error);
}

#[test]
fn smime_encrypt_refuses_non_rsa_recipient() {
    let (_, _, ec) = smime_p256("Eve", "eve@example.com");
    assert!(matches!(
        smime_envelope(b"x", &[ec.certificate]),
        Err(AppError::Validation(_))
    ));
    assert!(matches!(
        smime_envelope(b"x", &[]),
        Err(AppError::Validation(_))
    ));
}

#[test]
fn aes_cbc_round_trip_and_bad_padding() {
    for (oid, len) in [
        (OID_AES128_CBC, 16),
        (OID_AES192_CBC, 24),
        (OID_AES256_CBC, 32),
    ] {
        let key = vec![7u8; len];
        let cipher = AesCbc::new(&oid, &key).unwrap();
        let iv = [9u8; 16];
        for size in [0usize, 1, 15, 16, 17, 100] {
            let plain = vec![0x42u8; size];
            let ct = cipher.encrypt(&iv, &plain);
            assert_eq!(cipher.decrypt(&iv, &ct).unwrap(), plain);
        }
        assert!(cipher.decrypt(&iv, &[1u8; 15]).is_none());
    }
}

#[test]
fn unencrypted_message_is_reported_unencrypted() {
    let result = decrypt_message(PLAIN, &DecryptionKeys::default(), &TrustStore::default());
    assert_eq!(result.encryption, MessageEncryption::default());
    assert!(!headers_declare_encrypted("Content-Type: text/plain\r\n"));
    assert!(!headers_declare_encrypted(
        "Content-Type: application/pkcs7-mime; smime-type=signed-data\r\n"
    ));
    assert!(headers_declare_encrypted(
        "Content-Type: multipart/encrypted;\r\n protocol=\"application/pgp-encrypted\"; boundary=x\r\n"
    ));
}

// ---------------------------------------------------------------------------
// Key resolution against the store

async fn pool() -> SqlitePool {
    crate::db::create_pool("sqlite::memory:").await.unwrap().0
}

#[tokio::test]
async fn resolve_keys_reports_missing_signing_and_recipient_keys() {
    let pool = pool().await;
    let alice = pgp_key("Alice <alice@example.com>");
    let bob = pgp_key("Bob <bob@example.com>");
    let recipients = vec![
        "Bob <bob@example.com>".to_string(),
        "carol@example.com".to_string(),
    ];

    let error = resolve_keys(
        &pool,
        options(SignatureProtocol::Openpgp, true, false),
        "Alice <alice@example.com>",
        &recipients,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&error, AppError::Validation(m) if m.contains("cannot sign")),
        "{error}"
    );

    for (data, email) in [
        (pgp_secret_armored(&alice), None),
        (pgp_public_armored(&bob), None),
    ] {
        crate::crypto_keys::import(
            &pool,
            ImportCryptoKey {
                protocol: SignatureProtocol::Openpgp,
                data,
                private_key: None,
                email,
                account_id: None,
            },
        )
        .await
        .unwrap();
    }
    let error = resolve_keys(
        &pool,
        options(SignatureProtocol::Openpgp, true, true),
        "Alice <alice@example.com>",
        &recipients,
    )
    .await
    .unwrap_err();
    match &error {
        AppError::Validation(message) => {
            assert!(message.contains("carol@example.com"), "{message}");
            assert!(!message.contains("bob@example.com"), "{message}");
        }
        other => panic!("unexpected {other}"),
    }
    let protection = resolve_keys(
        &pool,
        options(SignatureProtocol::Openpgp, true, true),
        "alice@example.com",
        &recipients[..1],
    )
    .await
    .unwrap();
    match &protection.keys {
        OutgoingKeys::Openpgp { signer, recipients } => {
            assert!(signer.is_some());
            // Bob plus Alice's self-copy.
            assert_eq!(recipients.len(), 2);
        }
        other => panic!("unexpected {other:?}"),
    }
    // S/MIME with nothing stored.
    let error = resolve_keys(
        &pool,
        options(SignatureProtocol::Smime, false, true),
        "alice@example.com",
        &recipients[..1],
    )
    .await
    .unwrap_err();
    assert!(matches!(&error, AppError::Validation(m) if m.contains("bob@example.com")));

    // Full round trip using stored keys only.
    let encrypted = protect(PLAIN, &protection).unwrap();
    let keys = DecryptionKeys::load(&pool).await.unwrap();
    let trust = crate::crypto_keys::trust_store(&pool).await.unwrap();
    let decrypted = decrypt_message(&encrypted, &keys, &trust);
    assert_eq!(decrypted.encryption.status, EncryptionStatus::Decrypted);
    assert_eq!(
        inner_signature(&decrypted, &trust).status,
        SignatureVerificationStatus::Valid
    );
    let listed = crate::crypto_keys::list(&pool).await.unwrap();
    assert!(listed
        .iter()
        .any(|key| key.kind == CryptoKeyKind::OpenpgpSecret && key.has_private_key));
}
