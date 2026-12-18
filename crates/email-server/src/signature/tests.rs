use super::*;
use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::content_info::CmsVersion;
use cms::signed_data::{
    CertificateSet, EncapsulatedContentInfo, SignedAttributes, SignerInfo, SignerInfos,
};
use der::asn1::SetOfVec;
use der::Any;
use pgp::composed::{KeyType, SecretKeyParamsBuilder, SignedSecretKey};
use pgp::crypto::hash::HashAlgorithm;
use pgp::types::Password;
use spki::AlgorithmIdentifierOwned;
use x509_cert::attr::Attribute;

const SIGNED_PART: &str = "Content-Type: text/plain; charset=utf-8\r\n\r\nHello, signed world.\r\n";

fn multipart(protocol: &str, signed_part: &str, signature_part: &str) -> Vec<u8> {
    format!(
        "From: Alice <alice@example.com>\r\n\
         Subject: signed\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/signed; micalg=sha-256;\r\n \
         protocol=\"{protocol}\"; boundary=\"sig-boundary\"\r\n\
         \r\n\
         This is a cryptographically signed message.\r\n\
         --sig-boundary\r\n\
         {signed_part}\r\n\
         --sig-boundary\r\n\
         {signature_part}\r\n\
         --sig-boundary--\r\n"
    )
    .into_bytes()
}

// ---------------------------------------------------------------------------
// OpenPGP fixtures

fn pgp_key(uid: &str) -> SignedSecretKey {
    let mut params = SecretKeyParamsBuilder::default();
    params
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(uid.into());
    params
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap()
}

fn pgp_message(key: &SignedSecretKey, signed_content: &str, sent_part: &str) -> Vec<u8> {
    let signature = DetachedSignature::sign_binary_data(
        rand::thread_rng(),
        &key.primary_key,
        &Password::empty(),
        HashAlgorithm::Sha256,
        signed_content.as_bytes(),
    )
    .unwrap();
    let armored = signature.to_armored_string(Default::default()).unwrap();
    multipart(
        "application/pgp-signature",
        sent_part,
        &format!(
            "Content-Type: application/pgp-signature; name=\"signature.asc\"\r\n\r\n{armored}"
        ),
    )
}

fn pgp_trust(key: &SignedSecretKey) -> TrustStore {
    let mut trust = TrustStore::default();
    let armored = key
        .to_public_key()
        .to_armored_string(Default::default())
        .unwrap();
    assert!(trust.add_openpgp_key(armored.as_bytes()));
    trust
}

#[test]
fn unsigned_message_is_unsigned() {
    let raw = b"From: a@example.com\r\nContent-Type: text/plain\r\n\r\nhello\r\n";
    let result = verify_message(raw, &TrustStore::default());
    assert_eq!(result, MessageSignature::default());
    assert!(!headers_declare_signed("Content-Type: text/plain\r\n"));
    assert!(headers_declare_signed(
        "Content-Type: multipart/signed;\r\n protocol=\"application/pgp-signature\"\r\n"
    ));
}

#[test]
fn openpgp_valid_signature_from_trusted_key() {
    let key = pgp_key("Alice Example <alice@example.com>");
    let raw = pgp_message(&key, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &pgp_trust(&key));
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
    assert_eq!(result.protocol, Some(SignatureProtocol::Openpgp));
    assert_eq!(result.signer_name.as_deref(), Some("Alice Example"));
    assert_eq!(result.signer_email.as_deref(), Some("alice@example.com"));
    assert_eq!(
        result.key_id,
        Some(format!("{:X}", key.primary_key.fingerprint()))
    );
}

#[test]
fn openpgp_signature_verifies_after_lf_only_transport() {
    let key = pgp_key("Alice <alice@example.com>");
    let raw = pgp_message(&key, SIGNED_PART, SIGNED_PART);
    let lf_only = String::from_utf8(raw).unwrap().replace("\r\n", "\n");
    let result = verify_message(lf_only.as_bytes(), &pgp_trust(&key));
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
}

#[test]
fn openpgp_tampered_content_is_invalid() {
    let key = pgp_key("Alice <alice@example.com>");
    let tampered = SIGNED_PART.replace("Hello", "Pay Mallory");
    let raw = pgp_message(&key, SIGNED_PART, &tampered);
    let result = verify_message(&raw, &pgp_trust(&key));
    assert_eq!(result.status, SignatureVerificationStatus::Invalid);
    assert_eq!(result.signer_email.as_deref(), Some("alice@example.com"));
}

#[test]
fn openpgp_unknown_key() {
    let key = pgp_key("Alice <alice@example.com>");
    let other = pgp_key("Bob <bob@example.com>");
    let raw = pgp_message(&key, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &pgp_trust(&other));
    assert_eq!(result.status, SignatureVerificationStatus::UnknownKey);
    assert_eq!(result.protocol, Some(SignatureProtocol::Openpgp));
    assert!(result.key_id.is_some());
    assert!(result.signer_email.is_none());
}

#[test]
fn openpgp_garbage_signature_is_error() {
    let raw = multipart(
        "application/pgp-signature",
        SIGNED_PART,
        "Content-Type: application/pgp-signature\r\n\r\nnot a signature",
    );
    let result = verify_message(&raw, &TrustStore::default());
    assert_eq!(result.status, SignatureVerificationStatus::Error);
    assert_eq!(result.protocol, Some(SignatureProtocol::Openpgp));
}

// ---------------------------------------------------------------------------
// S/MIME fixtures

struct SmimeSigner {
    cert: Certificate,
    key: p256::ecdsa::SigningKey,
}

fn smime_signer(name: &str, email: &str) -> SmimeSigner {
    use p256::pkcs8::DecodePrivateKey;
    let key_pair = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    params.subject_alt_names = vec![rcgen::SanType::Rfc822Name(email.try_into().unwrap())];
    let cert = params.self_signed(&key_pair).unwrap();
    SmimeSigner {
        cert: Certificate::from_der(cert.der()).unwrap(),
        key: p256::ecdsa::SigningKey::from_pkcs8_der(&key_pair.serialize_der()).unwrap(),
    }
}

fn smime_ca(name: &str) -> (rcgen::Certificate, rcgen::Issuer<'static, rcgen::KeyPair>) {
    let key_pair = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let cert = params.self_signed(&key_pair).unwrap();
    (cert, rcgen::Issuer::new(params, key_pair))
}

/// A signer certificate issued by `issuer` (not self-signed).
fn smime_signer_issued_by(
    name: &str,
    email: &str,
    issuer: &rcgen::Issuer<'_, rcgen::KeyPair>,
) -> SmimeSigner {
    use p256::pkcs8::DecodePrivateKey;
    let key_pair = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, name);
    params.subject_alt_names = vec![rcgen::SanType::Rfc822Name(email.try_into().unwrap())];
    let cert = params.signed_by(&key_pair, issuer).unwrap();
    SmimeSigner {
        cert: Certificate::from_der(cert.der()).unwrap(),
        key: p256::ecdsa::SigningKey::from_pkcs8_der(&key_pair.serialize_der()).unwrap(),
    }
}

fn pkcs7_signature(signer: &SmimeSigner, content: &[u8]) -> Vec<u8> {
    use p256::ecdsa::signature::Signer;
    let digest = HashAlg::Sha256.digest(content);
    let attribute = |oid: &str, value: Any| Attribute {
        oid: ObjectIdentifier::new_unwrap(oid),
        values: SetOfVec::try_from(vec![value]).unwrap(),
    };
    let signed_attrs: SignedAttributes = SetOfVec::try_from(vec![
        attribute(
            "1.2.840.113549.1.9.3",
            Any::encode_from(&ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1")).unwrap(),
        ),
        attribute(
            "1.2.840.113549.1.9.4",
            Any::encode_from(&OctetString::new(digest).unwrap()).unwrap(),
        ),
    ])
    .unwrap();
    let signature: p256::ecdsa::DerSignature = signer.key.sign(&signed_attrs.to_der().unwrap());
    let sha256 = AlgorithmIdentifierOwned {
        oid: OID_SHA256,
        parameters: None,
    };
    let signer_info = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: signer.cert.tbs_certificate.issuer.clone(),
            serial_number: signer.cert.tbs_certificate.serial_number.clone(),
        }),
        digest_alg: sha256.clone(),
        signed_attrs: Some(signed_attrs),
        signature_algorithm: AlgorithmIdentifierOwned {
            oid: OID_ECDSA_SHA256,
            parameters: None,
        },
        signature: OctetString::new(signature.as_bytes()).unwrap(),
        unsigned_attrs: None,
    };
    let signed_data = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: SetOfVec::try_from(vec![sha256]).unwrap(),
        encap_content_info: EncapsulatedContentInfo {
            econtent_type: ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1"),
            econtent: None,
        },
        certificates: Some(CertificateSet(
            SetOfVec::try_from(vec![CertificateChoices::Certificate(signer.cert.clone())]).unwrap(),
        )),
        crls: None,
        signer_infos: SignerInfos(SetOfVec::try_from(vec![signer_info]).unwrap()),
    };
    ContentInfo {
        content_type: OID_SIGNED_DATA,
        content: Any::encode_from(&signed_data).unwrap(),
    }
    .to_der()
    .unwrap()
}

fn smime_message(signer: &SmimeSigner, signed_content: &str, sent_part: &str) -> Vec<u8> {
    use base64::Engine;
    let der = pkcs7_signature(signer, signed_content.as_bytes());
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let wrapped: Vec<&str> = encoded
        .as_bytes()
        .chunks(76)
        .map(|chunk| std::str::from_utf8(chunk).unwrap())
        .collect();
    multipart(
        "application/pkcs7-signature",
        sent_part,
        &format!(
            "Content-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\n\
             Content-Transfer-Encoding: base64\r\n\
             Content-Disposition: attachment; filename=\"smime.p7s\"\r\n\r\n{}",
            wrapped.join("\r\n")
        ),
    )
}

fn smime_trust(signer: &SmimeSigner) -> TrustStore {
    let mut trust = TrustStore::default();
    assert!(trust.add_certificates(&signer.cert.to_der().unwrap()));
    trust
}

#[test]
fn smime_valid_signature_from_trusted_certificate() {
    let signer = smime_signer("Alice Example", "alice@example.com");
    let raw = smime_message(&signer, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &smime_trust(&signer));
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
    assert_eq!(result.protocol, Some(SignatureProtocol::Smime));
    assert_eq!(result.signer_name.as_deref(), Some("Alice Example"));
    assert_eq!(result.signer_email.as_deref(), Some("alice@example.com"));
    assert!(result.key_id.is_some());
}

#[test]
fn smime_tampered_content_is_invalid() {
    let signer = smime_signer("Alice Example", "alice@example.com");
    let tampered = SIGNED_PART.replace("Hello", "Pay Mallory");
    let raw = smime_message(&signer, SIGNED_PART, &tampered);
    let result = verify_message(&raw, &smime_trust(&signer));
    assert_eq!(result.status, SignatureVerificationStatus::Invalid);
}

#[test]
fn smime_untrusted_certificate_is_unknown_key() {
    let signer = smime_signer("Alice Example", "alice@example.com");
    let raw = smime_message(&signer, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &TrustStore::default());
    assert_eq!(result.status, SignatureVerificationStatus::UnknownKey);
    // The signature itself checked out, so the signer is still named.
    assert_eq!(result.signer_email.as_deref(), Some("alice@example.com"));
}

#[test]
fn smime_signature_from_wrong_key_is_invalid() {
    let signer = smime_signer("Alice Example", "alice@example.com");
    let impostor = smime_signer("Mallory", "mallory@example.com");
    // Alice's certificate with Mallory's private key.
    let forged = SmimeSigner {
        cert: signer.cert.clone(),
        key: impostor.key,
    };
    let raw = smime_message(&forged, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &smime_trust(&signer));
    assert_eq!(result.status, SignatureVerificationStatus::Invalid);
}

#[test]
fn trust_store_loads_pem_and_armored_keys_from_dir() {
    let dir = tempfile::tempdir().unwrap();
    let signer = smime_signer("Alice Example", "alice@example.com");
    let key = pgp_key("Alice <alice@example.com>");
    std::fs::write(
        dir.path().join("alice.pem"),
        x509_cert::der::EncodePem::to_pem(&signer.cert, der::pem::LineEnding::LF).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("alice.asc"),
        key.to_public_key()
            .to_armored_string(Default::default())
            .unwrap(),
    )
    .unwrap();
    std::fs::write(dir.path().join("notes.txt"), "ignored").unwrap();
    let trust = TrustStore::load_dir(dir.path());
    assert_eq!(trust.certificates.len(), 1);
    assert_eq!(trust.openpgp_keys.len(), 1);
}

#[test]
fn unavailable_original_reports_error_with_protocol() {
    let headers =
        "Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=x\r\n";
    let result = unavailable(headers, "gone");
    assert_eq!(result.status, SignatureVerificationStatus::Error);
    assert_eq!(result.protocol, Some(SignatureProtocol::Smime));
}

#[test]
fn smime_leaf_issued_by_trusted_ca_is_valid() {
    let (ca_cert, issuer) = smime_ca("Example CA");
    let leaf = smime_signer_issued_by("Alice Example", "alice@example.com", &issuer);
    let mut trust = TrustStore::default();
    assert!(trust.add_certificates(ca_cert.der()));
    let raw = smime_message(&leaf, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &trust);
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
}

#[test]
fn smime_leaf_issued_by_trusted_non_ca_leaf_is_unknown_key() {
    // A trusted end-entity certificate must not vouch for other certificates.
    let issuer_key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::default();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Trusted Leaf");
    let issuer_cert = params.self_signed(&issuer_key).unwrap();
    let issuer = rcgen::Issuer::new(params, issuer_key);
    let forged = smime_signer_issued_by("Mallory", "mallory@example.com", &issuer);
    let mut trust = TrustStore::default();
    assert!(trust.add_certificates(issuer_cert.der()));
    let raw = smime_message(&forged, SIGNED_PART, SIGNED_PART);
    let result = verify_message(&raw, &trust);
    assert_eq!(
        result.status,
        SignatureVerificationStatus::UnknownKey,
        "{result:?}"
    );
}

#[test]
fn boundary_prefix_line_does_not_split_signed_content() {
    let key = pgp_key("Alice <alice@example.com>");
    let content = "Content-Type: text/plain\r\n\r\n--sig-boundary-extra\r\nbody\r\n";
    let raw = pgp_message(&key, content, content);
    let result = verify_message(&raw, &pgp_trust(&key));
    assert_eq!(
        result.status,
        SignatureVerificationStatus::Valid,
        "{result:?}"
    );
}

#[test]
fn missing_closing_boundary_is_error() {
    let key = pgp_key("Alice <alice@example.com>");
    let raw = pgp_message(&key, SIGNED_PART, SIGNED_PART);
    let text = String::from_utf8(raw).unwrap();
    let truncated = text.replace("--sig-boundary--\r\n", "");
    let result = verify_message(truncated.as_bytes(), &pgp_trust(&key));
    assert_eq!(result.status, SignatureVerificationStatus::Error);
}
