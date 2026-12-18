//! S/MIME and OpenPGP signature verification for `multipart/signed`
//! messages (RFC 1847, RFC 3156, RFC 8551).
//!
//! Trust comes from a local trust store: OpenPGP public keys and X.509
//! certificates (PEM or DER) placed in the directory named by
//! `EMAIL_RS_SIGNATURE_TRUST_DIR`. A signature by a key that is not in the
//! store — or, for S/MIME, by a certificate that is neither in the store nor
//! issued directly by a certificate in it — is reported as `unknown_key`.

use std::path::Path;
use std::sync::OnceLock;

use cms::content_info::ContentInfo;
use cms::signed_data::{SignedData, SignerIdentifier};
use der::asn1::{Ia5StringRef, ObjectIdentifier, OctetString, PrintableStringRef, Utf8StringRef};
use der::{Decode, Encode};
use email_types::{MessageSignature, SignatureProtocol, SignatureVerificationStatus};
use pgp::composed::{Deserializable, DetachedSignature, SignedPublicKey};
use pgp::types::KeyDetails;
use sha2_010::Digest;
use spki::SubjectPublicKeyInfoOwned;
use x509_cert::ext::pkix::BasicConstraints;
use x509_cert::Certificate;

/// Environment variable naming the trust store directory.
pub const TRUST_DIR_ENV: &str = "EMAIL_RS_SIGNATURE_TRUST_DIR";

const OID_SIGNED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
const OID_MESSAGE_DIGEST: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");
const OID_EMAIL_ADDRESS: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.1");
const OID_COMMON_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.4.3");
const OID_BASIC_CONSTRAINTS: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.19");
const OID_SUBJECT_ALT_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.17");
const OID_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
const OID_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.2");
const OID_SHA512: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.3");
const OID_RSA_ENCRYPTION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_SHA256_WITH_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
const OID_SHA384_WITH_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.12");
const OID_SHA512_WITH_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.13");
const OID_EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const OID_ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");
const OID_ECDSA_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.3");
const OID_ECDSA_SHA512: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.4");
const OID_P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");

/// Trusted OpenPGP keys and X.509 certificates.
#[derive(Default, Clone)]
pub struct TrustStore {
    pub openpgp_keys: Vec<SignedPublicKey>,
    pub certificates: Vec<Certificate>,
}

impl TrustStore {
    /// Load every key and certificate in `dir`. Unreadable files are logged
    /// and skipped so one bad file does not disable verification.
    pub fn load_dir(dir: &Path) -> Self {
        let mut store = Self::default();
        let Ok(entries) = std::fs::read_dir(dir) else {
            tracing::warn!("signature trust store {} is not readable", dir.display());
            return store;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let added = match extension.as_str() {
                "asc" | "gpg" | "pgp" => store.add_openpgp_key(&bytes),
                "pem" | "crt" | "cer" | "der" => store.add_certificates(&bytes),
                _ => continue,
            };
            if !added {
                tracing::warn!("skipped unreadable trust store entry {}", path.display());
            }
        }
        store
    }

    /// Add an armored or binary OpenPGP public key. Returns whether it parsed.
    pub fn add_openpgp_key(&mut self, bytes: &[u8]) -> bool {
        let parsed = std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| SignedPublicKey::from_string(text).ok().map(|(key, _)| key))
            .or_else(|| SignedPublicKey::from_bytes(bytes).ok());
        match parsed {
            Some(key) => {
                self.openpgp_keys.push(key);
                true
            }
            None => false,
        }
    }

    /// Add PEM (one or more) or DER certificates. Returns whether any parsed.
    pub fn add_certificates(&mut self, bytes: &[u8]) -> bool {
        if let Ok(chain) = Certificate::load_pem_chain(bytes) {
            if !chain.is_empty() {
                self.certificates.extend(chain);
                return true;
            }
        }
        match Certificate::from_der(bytes) {
            Ok(cert) => {
                self.certificates.push(cert);
                true
            }
            Err(_) => false,
        }
    }
}

/// The process-wide trust store, loaded once from [`TRUST_DIR_ENV`].
pub fn trust_store() -> &'static TrustStore {
    static STORE: OnceLock<TrustStore> = OnceLock::new();
    STORE.get_or_init(|| match std::env::var_os(TRUST_DIR_ENV) {
        Some(dir) => TrustStore::load_dir(Path::new(&dir)),
        None => TrustStore::default(),
    })
}

/// Whether the top-level `Content-Type` in `raw_headers` is
/// `multipart/signed`. Used to avoid fetching the original message for
/// messages that cannot carry a signature.
pub fn headers_declare_signed(raw_headers: &str) -> bool {
    content_type_from_headers(raw_headers)
        .is_some_and(|value| media_type(&value).eq_ignore_ascii_case("multipart/signed"))
}

/// Result for a signed message whose original could not be fetched.
pub fn unavailable(headers: &str, reason: impl Into<String>) -> MessageSignature {
    MessageSignature {
        status: SignatureVerificationStatus::Error,
        protocol: content_type_from_headers(headers)
            .and_then(|value| protocol_from_content_type(&value)),
        detail: Some(reason.into()),
        ..MessageSignature::default()
    }
}

/// Verify the signature on a complete RFC 822 message.
pub fn verify_message(raw: &[u8], trust: &TrustStore) -> MessageSignature {
    let (header_bytes, body) = split_header_body(raw);
    let headers = String::from_utf8_lossy(header_bytes);
    let Some(content_type) = content_type_from_headers(&headers) else {
        return MessageSignature::default();
    };
    if !media_type(&content_type).eq_ignore_ascii_case("multipart/signed") {
        return MessageSignature::default();
    }
    let Some(protocol) = protocol_from_content_type(&content_type) else {
        return error(None, "unsupported multipart/signed protocol");
    };
    let Some(boundary) = content_type_param(&content_type, "boundary") else {
        return error(Some(protocol), "multipart/signed without a boundary");
    };
    let Some((signed, signature_part)) = split_signed_parts(body, &boundary) else {
        return error(Some(protocol), "malformed multipart/signed body");
    };
    let canonical = canonicalize_crlf(signed);
    let (part_headers, part_body) = split_header_body(signature_part);
    let part_headers = String::from_utf8_lossy(part_headers);
    let encoding = header_value(&part_headers, "Content-Transfer-Encoding").unwrap_or_default();
    let signature_bytes = if encoding.trim().eq_ignore_ascii_case("base64") {
        match decode_base64(part_body) {
            Some(bytes) => bytes,
            None => return error(Some(protocol), "signature part is not valid base64"),
        }
    } else {
        part_body.to_vec()
    };

    match protocol {
        SignatureProtocol::Openpgp => verify_openpgp(&canonical, &signature_bytes, trust),
        SignatureProtocol::Smime => verify_smime(&canonical, &signature_bytes, trust),
    }
}

fn error(protocol: Option<SignatureProtocol>, detail: &str) -> MessageSignature {
    MessageSignature {
        status: SignatureVerificationStatus::Error,
        protocol,
        detail: Some(detail.to_string()),
        ..MessageSignature::default()
    }
}

// ---------------------------------------------------------------------------
// OpenPGP

fn verify_openpgp(content: &[u8], signature: &[u8], trust: &TrustStore) -> MessageSignature {
    let parsed = std::str::from_utf8(signature)
        .ok()
        .and_then(|text| {
            DetachedSignature::from_string(text)
                .ok()
                .map(|(sig, _)| sig)
        })
        .or_else(|| DetachedSignature::from_bytes(signature).ok());
    let Some(sig) = parsed else {
        return error(
            Some(SignatureProtocol::Openpgp),
            "unreadable OpenPGP signature",
        );
    };
    let fingerprints = sig.signature.issuer_fingerprint();
    let key_ids = sig.signature.issuer_key_id();
    let issuer_label = fingerprints
        .first()
        .map(|fp| format!("{fp:X}"))
        .or_else(|| key_ids.first().map(|id| hex(id.as_ref())));

    for key in &trust.openpgp_keys {
        let (name, email) = openpgp_user(key);
        let primary_matches = fingerprints
            .iter()
            .any(|fp| **fp == key.primary_key.fingerprint())
            || key_ids
                .iter()
                .any(|id| **id == key.primary_key.legacy_key_id());
        let subkey = key.public_subkeys.iter().find(|subkey| {
            fingerprints
                .iter()
                .any(|fp| **fp == subkey.key.fingerprint())
                || key_ids.iter().any(|id| **id == subkey.key.legacy_key_id())
        });
        let outcome = if primary_matches {
            Some((
                sig.verify(&key.primary_key, content),
                key.primary_key.fingerprint(),
            ))
        } else {
            subkey.map(|subkey| (sig.verify(&subkey.key, content), subkey.key.fingerprint()))
        };
        if let Some((result, fingerprint)) = outcome {
            let (status, detail) = match result {
                Ok(()) => (SignatureVerificationStatus::Valid, None),
                Err(e) => (
                    SignatureVerificationStatus::Invalid,
                    Some(format!("signature does not match the message: {e}")),
                ),
            };
            return MessageSignature {
                status,
                protocol: Some(SignatureProtocol::Openpgp),
                signer_name: name,
                signer_email: email,
                key_id: Some(format!("{fingerprint:X}")),
                detail,
            };
        }
    }

    MessageSignature {
        status: SignatureVerificationStatus::UnknownKey,
        protocol: Some(SignatureProtocol::Openpgp),
        key_id: issuer_label,
        detail: Some("signing key is not in the trust store".to_string()),
        ..MessageSignature::default()
    }
}

pub(crate) fn openpgp_user(key: &SignedPublicKey) -> (Option<String>, Option<String>) {
    let Some(user) = key.details.users.first() else {
        return (None, None);
    };
    let id = String::from_utf8_lossy(user.id.id()).trim().to_string();
    split_user_id(&id)
}

/// Split `Name <email>` into its parts.
fn split_user_id(id: &str) -> (Option<String>, Option<String>) {
    match (id.find('<'), id.rfind('>')) {
        (Some(open), Some(close)) if open < close => {
            let name = id[..open].trim().trim_matches('"').trim();
            let email = id[open + 1..close].trim();
            (
                (!name.is_empty()).then(|| name.to_string()),
                (!email.is_empty()).then(|| email.to_string()),
            )
        }
        _ if id.contains('@') => (None, Some(id.to_string())),
        _ => ((!id.is_empty()).then(|| id.to_string()), None),
    }
}

// ---------------------------------------------------------------------------
// S/MIME

#[derive(Clone, Copy)]
pub(crate) enum HashAlg {
    Sha256,
    Sha384,
    Sha512,
}

impl HashAlg {
    fn from_digest_oid(oid: &ObjectIdentifier) -> Option<Self> {
        match *oid {
            OID_SHA256 => Some(Self::Sha256),
            OID_SHA384 => Some(Self::Sha384),
            OID_SHA512 => Some(Self::Sha512),
            _ => None,
        }
    }

    fn from_signature_oid(oid: &ObjectIdentifier) -> Option<Self> {
        match *oid {
            OID_SHA256_WITH_RSA | OID_ECDSA_SHA256 => Some(Self::Sha256),
            OID_SHA384_WITH_RSA | OID_ECDSA_SHA384 => Some(Self::Sha384),
            OID_SHA512_WITH_RSA | OID_ECDSA_SHA512 => Some(Self::Sha512),
            _ => None,
        }
    }

    pub(crate) fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Self::Sha256 => sha2_010::Sha256::digest(data).to_vec(),
            Self::Sha384 => sha2_010::Sha384::digest(data).to_vec(),
            Self::Sha512 => sha2_010::Sha512::digest(data).to_vec(),
        }
    }
}

fn verify_smime(content: &[u8], signature: &[u8], trust: &TrustStore) -> MessageSignature {
    let smime_error = |detail: &str| error(Some(SignatureProtocol::Smime), detail);
    let Ok(info) = ContentInfo::from_der(signature) else {
        return smime_error("unreadable PKCS#7 signature");
    };
    if info.content_type != OID_SIGNED_DATA {
        return smime_error("PKCS#7 content is not SignedData");
    }
    let Ok(signed_data) = info.content.decode_as::<SignedData>() else {
        return smime_error("unreadable PKCS#7 SignedData");
    };
    let Some(signer) = signed_data.signer_infos.0.iter().next() else {
        return smime_error("PKCS#7 signature has no signer");
    };
    let Some(hash) = HashAlg::from_digest_oid(&signer.digest_alg.oid) else {
        return smime_error("unsupported digest algorithm");
    };

    let embedded: Vec<&Certificate> = signed_data
        .certificates
        .as_ref()
        .map(|set| {
            set.0
                .iter()
                .filter_map(|choice| match choice {
                    cms::cert::CertificateChoices::Certificate(cert) => Some(cert),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let matches_sid = |cert: &&Certificate| match &signer.sid {
        SignerIdentifier::IssuerAndSerialNumber(ias) => {
            cert.tbs_certificate.issuer == ias.issuer
                && cert.tbs_certificate.serial_number == ias.serial_number
        }
        SignerIdentifier::SubjectKeyIdentifier(ski) => cert
            .tbs_certificate
            .extensions
            .iter()
            .flatten()
            .filter(|ext| ext.extn_id == ObjectIdentifier::new_unwrap("2.5.29.14"))
            .any(|ext| {
                OctetString::from_der(ext.extn_value.as_bytes())
                    .is_ok_and(|value| value.as_bytes() == ski.0.as_bytes())
            }),
    };
    let signer_cert = embedded
        .iter()
        .copied()
        .find(|cert| matches_sid(cert))
        .or_else(|| trust.certificates.iter().find(|cert| matches_sid(cert)));
    let Some(cert) = signer_cert else {
        let key_id = match &signer.sid {
            SignerIdentifier::IssuerAndSerialNumber(ias) => Some(hex(ias.serial_number.as_bytes())),
            SignerIdentifier::SubjectKeyIdentifier(ski) => Some(hex(ski.0.as_bytes())),
        };
        return MessageSignature {
            status: SignatureVerificationStatus::UnknownKey,
            protocol: Some(SignatureProtocol::Smime),
            key_id,
            detail: Some("signer certificate is not available".to_string()),
            ..MessageSignature::default()
        };
    };

    let (signer_name, signer_email) = certificate_identity(cert);
    let key_id = Some(hex(cert.tbs_certificate.serial_number.as_bytes()));
    let result = |status, detail: Option<String>| MessageSignature {
        status,
        protocol: Some(SignatureProtocol::Smime),
        signer_name: signer_name.clone(),
        signer_email: signer_email.clone(),
        key_id: key_id.clone(),
        detail,
    };

    let content_digest = hash.digest(content);
    let signed_bytes = match &signer.signed_attrs {
        Some(attrs) => {
            let digest_matches = attrs
                .iter()
                .filter(|attr| attr.oid == OID_MESSAGE_DIGEST)
                .flat_map(|attr| attr.values.iter())
                .any(|value| {
                    value
                        .decode_as::<OctetString>()
                        .is_ok_and(|digest| digest.as_bytes() == content_digest.as_slice())
                });
            if !digest_matches {
                return result(
                    SignatureVerificationStatus::Invalid,
                    Some("message content does not match the signed digest".to_string()),
                );
            }
            match attrs.to_der() {
                Ok(der) => der,
                Err(_) => {
                    return result(
                        SignatureVerificationStatus::Error,
                        Some("unreadable signed attributes".to_string()),
                    )
                }
            }
        }
        None => content.to_vec(),
    };

    match verify_with_spki(
        &cert.tbs_certificate.subject_public_key_info,
        hash,
        &signed_bytes,
        signer.signature.as_bytes(),
    ) {
        Err(SpkiError::Unsupported) => {
            return result(
                SignatureVerificationStatus::Error,
                Some("unsupported signature key type".to_string()),
            )
        }
        Err(SpkiError::Mismatch) => {
            return result(
                SignatureVerificationStatus::Invalid,
                Some("signature does not match the message".to_string()),
            )
        }
        Ok(()) => {}
    }

    if certificate_trusted(cert, trust) {
        result(SignatureVerificationStatus::Valid, None)
    } else {
        result(
            SignatureVerificationStatus::UnknownKey,
            Some("signer certificate is not trusted".to_string()),
        )
    }
}

/// The certificate is trusted when it is in the store, or was issued and
/// signed directly by a certificate in the store.
fn certificate_trusted(cert: &Certificate, trust: &TrustStore) -> bool {
    trust.certificates.iter().any(|anchor| {
        if anchor == cert {
            return true;
        }
        if anchor.tbs_certificate.subject != cert.tbs_certificate.issuer {
            return false;
        }
        if !is_ca_certificate(anchor) {
            return false;
        }
        let Some(hash) = HashAlg::from_signature_oid(&cert.signature_algorithm.oid) else {
            return false;
        };
        let Ok(tbs) = cert.tbs_certificate.to_der() else {
            return false;
        };
        let Some(signature) = cert.signature.as_bytes() else {
            return false;
        };
        verify_with_spki(
            &anchor.tbs_certificate.subject_public_key_info,
            hash,
            &tbs,
            signature,
        )
        .is_ok()
    })
}

/// True when the certificate carries `BasicConstraints` with `cA = TRUE`.
fn is_ca_certificate(cert: &Certificate) -> bool {
    cert.tbs_certificate
        .extensions
        .iter()
        .flatten()
        .filter(|ext| ext.extn_id == OID_BASIC_CONSTRAINTS)
        .any(|ext| BasicConstraints::from_der(ext.extn_value.as_bytes()).is_ok_and(|bc| bc.ca))
}

#[derive(Debug)]
enum SpkiError {
    Unsupported,
    Mismatch,
}

fn verify_with_spki(
    spki: &SubjectPublicKeyInfoOwned,
    hash: HashAlg,
    data: &[u8],
    signature: &[u8],
) -> Result<(), SpkiError> {
    let Some(key_bytes) = spki.subject_public_key.as_bytes() else {
        return Err(SpkiError::Unsupported);
    };
    let digest = hash.digest(data);
    if spki.algorithm.oid == OID_RSA_ENCRYPTION {
        use rsa::pkcs1::DecodeRsaPublicKey;
        let key =
            rsa::RsaPublicKey::from_pkcs1_der(key_bytes).map_err(|_| SpkiError::Unsupported)?;
        let scheme = match hash {
            HashAlg::Sha256 => rsa::Pkcs1v15Sign::new::<sha2_010::Sha256>(),
            HashAlg::Sha384 => rsa::Pkcs1v15Sign::new::<sha2_010::Sha384>(),
            HashAlg::Sha512 => rsa::Pkcs1v15Sign::new::<sha2_010::Sha512>(),
        };
        return key
            .verify(scheme, &digest, signature)
            .map_err(|_| SpkiError::Mismatch);
    }
    if spki.algorithm.oid == OID_EC_PUBLIC_KEY {
        let curve = spki
            .algorithm
            .parameters
            .as_ref()
            .and_then(|params| params.decode_as::<ObjectIdentifier>().ok());
        if curve != Some(OID_P256) {
            return Err(SpkiError::Unsupported);
        }
        use p256::ecdsa::signature::hazmat::PrehashVerifier;
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(key_bytes)
            .map_err(|_| SpkiError::Unsupported)?;
        let signature =
            p256::ecdsa::Signature::from_der(signature).map_err(|_| SpkiError::Mismatch)?;
        return key
            .verify_prehash(&digest, &signature)
            .map_err(|_| SpkiError::Mismatch);
    }
    Err(SpkiError::Unsupported)
}

pub(crate) fn certificate_identity(cert: &Certificate) -> (Option<String>, Option<String>) {
    let mut name = None;
    let mut email = None;
    for rdn in cert.tbs_certificate.subject.0.iter() {
        for atv in rdn.0.iter() {
            let value = Utf8StringRef::try_from(&atv.value)
                .map(|s| s.as_str().to_string())
                .or_else(|_| {
                    PrintableStringRef::try_from(&atv.value).map(|s| s.as_str().to_string())
                })
                .or_else(|_| Ia5StringRef::try_from(&atv.value).map(|s| s.as_str().to_string()))
                .ok();
            if atv.oid == OID_COMMON_NAME && name.is_none() {
                name = value;
            } else if atv.oid == OID_EMAIL_ADDRESS && email.is_none() {
                email = value;
            }
        }
    }
    if email.is_none() {
        email = cert
            .tbs_certificate
            .extensions
            .iter()
            .flatten()
            .filter(|ext| ext.extn_id == OID_SUBJECT_ALT_NAME)
            .filter_map(|ext| {
                x509_cert::ext::pkix::SubjectAltName::from_der(ext.extn_value.as_bytes()).ok()
            })
            .flat_map(|san| san.0.into_iter())
            .find_map(|general_name| match general_name {
                x509_cert::ext::pkix::name::GeneralName::Rfc822Name(value) => {
                    Some(value.to_string())
                }
                _ => None,
            });
    }
    (name, email)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

// ---------------------------------------------------------------------------
// MIME helpers

pub(crate) fn split_header_body(raw: &[u8]) -> (&[u8], &[u8]) {
    let crlf = find(raw, b"\r\n\r\n").map(|i| (i, i + 4));
    let lf = find(raw, b"\n\n").map(|i| (i, i + 2));
    let split = match (crlf, lf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    match split {
        Some((end, start)) => (&raw[..end], &raw[start..]),
        None => (raw, &[]),
    }
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub(crate) fn header_value(headers: &str, name: &str) -> Option<String> {
    crate::api::messages::unfolded_headers(headers)
        .into_iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

pub(crate) fn content_type_from_headers(headers: &str) -> Option<String> {
    header_value(headers, "Content-Type")
}

pub(crate) fn media_type(content_type: &str) -> &str {
    content_type.split(';').next().unwrap_or_default().trim()
}

pub(crate) fn content_type_param(content_type: &str, name: &str) -> Option<String> {
    content_type.split(';').skip(1).find_map(|param| {
        let (key, value) = param.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().trim_matches('"').to_string())
    })
}

fn protocol_from_content_type(content_type: &str) -> Option<SignatureProtocol> {
    let protocol = content_type_param(content_type, "protocol")?.to_ascii_lowercase();
    match protocol.as_str() {
        "application/pgp-signature" => Some(SignatureProtocol::Openpgp),
        "application/pkcs7-signature" | "application/x-pkcs7-signature" => {
            Some(SignatureProtocol::Smime)
        }
        _ => None,
    }
}

/// Split a `multipart/signed` body into the signed first part (exactly as
/// sent, without the CRLF that belongs to the next delimiter) and the raw
/// signature part.
fn split_signed_parts<'a>(body: &'a [u8], boundary: &str) -> Option<(&'a [u8], &'a [u8])> {
    let delimiter = format!("--{boundary}");
    let delimiter = delimiter.as_bytes();
    // RFC 2046 section 5.1.1: a delimiter line is `--boundary` followed only
    // by optional transport padding (spaces/tabs); the closing delimiter adds
    // a trailing `--` before the padding.
    let is_padding = |rest: &[u8]| rest.iter().all(|&b| b == b' ' || b == b'\t');
    let mut found: Vec<(usize, usize, bool)> = Vec::new();
    let mut line_start = 0;
    while line_start < body.len() {
        let line_end = body[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(body.len(), |i| line_start + i);
        let line = &body[line_start..line_end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Some(rest) = line.strip_prefix(delimiter) {
            let next = (line_end + 1).min(body.len());
            if rest.strip_prefix(b"--").is_some_and(is_padding) {
                found.push((line_start, next, true));
            } else if is_padding(rest) {
                found.push((line_start, next, false));
            }
        }
        line_start = line_end + 1;
    }
    let &(_, first_content, first_closing) = found.first()?;
    let &(second_line, second_content, second_closing) = found.get(1)?;
    let &(closing_line, _, third_closing) = found.get(2)?;
    if first_closing || second_closing || !third_closing {
        return None;
    }
    let signed = strip_line_ending(&body[first_content..second_line]);
    let signature = strip_line_ending(&body[second_content..closing_line]);
    Some((signed, signature))
}

fn strip_line_ending(bytes: &[u8]) -> &[u8] {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    bytes.strip_suffix(b"\r").unwrap_or(bytes)
}

/// RFC 1847/3156/8551 signatures are computed over CRLF line endings.
pub(crate) fn canonicalize_crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 32);
    let mut previous = 0u8;
    for &byte in bytes {
        if byte == b'\n' && previous != b'\r' {
            out.push(b'\r');
        }
        out.push(byte);
        previous = byte;
    }
    out
}

pub(crate) fn decode_base64(bytes: &[u8]) -> Option<Vec<u8>> {
    use base64::Engine;
    let compact: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(compact)
        .ok()
}

#[cfg(test)]
mod tests;
