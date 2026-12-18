//! Signing and encryption of outgoing messages, and decryption of incoming
//! ones, for OpenPGP (PGP/MIME, RFC 3156) and S/MIME (RFC 8551).
//!
//! Outgoing: the MIME entity built by lettre (its `Content-*` headers and
//! body) becomes the protected content. Signing wraps it in an RFC 1847
//! `multipart/signed`; encryption wraps the (optionally already signed)
//! entity in `multipart/encrypted` (OpenPGP) or `application/pkcs7-mime`
//! enveloped data (S/MIME). Sign + encrypt therefore always signs first.
//!
//! Keys come from the key store ([`crate::crypto_keys`]). Private key
//! material is never logged; error messages name addresses, not keys.

use aes_gcm::aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use base64::Engine;
use cms::cert::IssuerAndSerialNumber;
use cms::content_info::{CmsVersion, ContentInfo};
use cms::enveloped_data::{
    EncryptedContentInfo, EnvelopedData, KeyTransRecipientInfo, RecipientIdentifier, RecipientInfo,
    RecipientInfos,
};
use cms::signed_data::{
    CertificateSet, EncapsulatedContentInfo, SignedAttributes, SignedData, SignerIdentifier,
    SignerInfo, SignerInfos,
};
use der::asn1::{ObjectIdentifier, OctetString, SetOfVec};
use der::{Any, Decode, Encode};
use email_types::{
    EncryptionStatus, MessageEncryption, MessageSignature, SendRequest, SignatureProtocol,
    SignatureVerificationStatus,
};
use pgp::composed::{
    ArmorOptions, DetachedSignature, Message, MessageBuilder, SignedPublicKey, SignedPublicSubKey,
    SignedSecretKey,
};
use pgp::crypto::hash::HashAlgorithm;
use pgp::crypto::sym::SymmetricKeyAlgorithm;
use pgp::types::{KeyDetails, Password};
use rand::RngCore;
use spki::AlgorithmIdentifierOwned;
use sqlx::SqlitePool;
use x509_cert::attr::Attribute;
use x509_cert::Certificate;

use crate::crypto_keys::{bare_address, SmimeIdentity, SmimePrivateKey};
use crate::error::{AppError, Result};
use crate::signature::{
    canonicalize_crlf, content_type_from_headers, content_type_param, decode_base64, header_value,
    media_type, split_header_body, HashAlg, TrustStore,
};

const OID_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
const OID_SIGNED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
const OID_ENVELOPED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.3");
const OID_CONTENT_TYPE: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.3");
const OID_MESSAGE_DIGEST: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");
const OID_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
const OID_RSA_ENCRYPTION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_SHA256_WITH_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
const OID_ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");
const OID_AES128_CBC: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.1.2");
const OID_AES192_CBC: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.1.22");
const OID_AES256_CBC: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.1.42");

// ---------------------------------------------------------------------------
// Outgoing

/// What the sender asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutgoingOptions {
    pub protocol: SignatureProtocol,
    pub sign: bool,
    pub encrypt: bool,
}

impl OutgoingOptions {
    /// `None` when the request asks for neither signing nor encryption.
    pub fn from_request(req: &SendRequest) -> Result<Option<Self>> {
        if !req.sign && !req.encrypt {
            return Ok(None);
        }
        let protocol = req.crypto_protocol.ok_or_else(|| {
            AppError::Validation(
                "cryptoProtocol (openpgp or smime) is required to sign or encrypt".into(),
            )
        })?;
        Ok(Some(Self {
            protocol,
            sign: req.sign,
            encrypt: req.encrypt,
        }))
    }
}

/// Keys resolved for one outgoing message.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)] // built once per send
pub enum OutgoingKeys {
    Openpgp {
        signer: Option<SignedSecretKey>,
        recipients: Vec<SignedPublicKey>,
    },
    Smime {
        signer: Option<SmimeIdentity>,
        recipients: Vec<Certificate>,
    },
}

impl std::fmt::Debug for OutgoingKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print key material.
        match self {
            Self::Openpgp { signer, recipients } => f
                .debug_struct("OutgoingKeys::Openpgp")
                .field("signer", &signer.is_some())
                .field("recipients", &recipients.len())
                .finish(),
            Self::Smime { signer, recipients } => f
                .debug_struct("OutgoingKeys::Smime")
                .field("signer", &signer.is_some())
                .field("recipients", &recipients.len())
                .finish(),
        }
    }
}

/// Options plus the keys to apply them with.
#[derive(Clone, Debug)]
pub struct Protection {
    pub options: OutgoingOptions,
    pub keys: OutgoingKeys,
}

/// Look up every key `options` needs. Fails with a validation error naming
/// the addresses whose keys are missing.
pub async fn resolve_keys(
    pool: &SqlitePool,
    options: OutgoingOptions,
    from: &str,
    recipients: &[String],
) -> Result<Protection> {
    let from = bare_address(from);
    let label = match options.protocol {
        SignatureProtocol::Openpgp => "OpenPGP",
        SignatureProtocol::Smime => "S/MIME",
    };
    let mut missing = Vec::new();
    let keys = match options.protocol {
        SignatureProtocol::Openpgp => {
            let signer = if options.sign {
                let key = crate::crypto_keys::openpgp_secret_key(pool, &from).await?;
                if key.is_none() {
                    return Err(AppError::Validation(format!(
                        "cannot sign: no {label} secret key is stored for {from}"
                    )));
                }
                key
            } else {
                None
            };
            let mut keys = Vec::new();
            if options.encrypt {
                for recipient in recipients {
                    match crate::crypto_keys::openpgp_public_key(pool, recipient).await? {
                        Some(key) if encryption_subkey(&key).is_some() => keys.push(key),
                        _ => missing.push(bare_address(recipient)),
                    }
                }
                // Encrypt to the sender too so the Sent copy stays readable.
                if let Some(key) = crate::crypto_keys::openpgp_public_key(pool, &from).await? {
                    if encryption_subkey(&key).is_some() {
                        keys.push(key);
                    }
                }
            }
            OutgoingKeys::Openpgp {
                signer,
                recipients: keys,
            }
        }
        SignatureProtocol::Smime => {
            let signer = if options.sign {
                let identity = crate::crypto_keys::smime_identity(pool, &from).await?;
                if identity.is_none() {
                    return Err(AppError::Validation(format!(
                        "cannot sign: no {label} certificate with private key is stored for {from}"
                    )));
                }
                identity
            } else {
                None
            };
            let mut certs = Vec::new();
            if options.encrypt {
                for recipient in recipients {
                    match crate::crypto_keys::smime_certificate(pool, recipient).await? {
                        Some(cert) if rsa_public_key(&cert).is_some() => certs.push(cert),
                        _ => missing.push(bare_address(recipient)),
                    }
                }
                if let Some(cert) = crate::crypto_keys::smime_certificate(pool, &from).await? {
                    if rsa_public_key(&cert).is_some() {
                        certs.push(cert);
                    }
                }
            }
            OutgoingKeys::Smime {
                signer,
                recipients: certs,
            }
        }
    };
    if !missing.is_empty() {
        missing.sort();
        missing.dedup();
        return Err(AppError::Validation(format!(
            "cannot encrypt: no {label} {} is stored for {}",
            match options.protocol {
                SignatureProtocol::Openpgp => "public key with an encryption subkey",
                SignatureProtocol::Smime => "RSA certificate",
            },
            missing.join(", ")
        )));
    }
    Ok(Protection { options, keys })
}

/// Sign and/or encrypt a complete RFC 822 message as built by lettre.
pub fn protect(raw: &[u8], protection: &Protection) -> Result<Vec<u8>> {
    let (outer, mut entity) = split_entity(raw);
    let options = protection.options;
    match &protection.keys {
        OutgoingKeys::Openpgp { signer, recipients } => {
            if options.sign {
                let key = signer
                    .as_ref()
                    .ok_or_else(|| AppError::Validation("no OpenPGP signing key".into()))?;
                entity = openpgp_sign_entity(&entity, key)?;
            }
            if options.encrypt {
                entity = openpgp_encrypt_entity(&entity, recipients)?;
            }
        }
        OutgoingKeys::Smime { signer, recipients } => {
            if options.sign {
                let identity = signer
                    .as_ref()
                    .ok_or_else(|| AppError::Validation("no S/MIME signing certificate".into()))?;
                entity = smime_sign_entity(&entity, identity)?;
            }
            if options.encrypt {
                entity = smime_encrypt_entity(&entity, recipients)?;
            }
        }
    }
    let mut out = Vec::with_capacity(outer.len() + entity.len() + 32);
    out.extend_from_slice(outer.as_bytes());
    out.extend_from_slice(b"MIME-Version: 1.0\r\n");
    out.extend_from_slice(&entity);
    Ok(out)
}

/// Split a message into its non-content headers (each ending in CRLF) and
/// the MIME entity: the `Content-*` headers, a blank line and the body, with
/// CRLF line endings throughout.
fn split_entity(raw: &[u8]) -> (String, Vec<u8>) {
    let (headers, body) = split_header_body(raw);
    let headers = String::from_utf8_lossy(headers);
    let mut fields: Vec<String> = Vec::new();
    for line in headers.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(last) = fields.last_mut() {
                last.push_str("\r\n");
                last.push_str(line);
            }
        } else {
            fields.push(line.to_string());
        }
    }
    let mut outer = String::new();
    let mut entity_headers = String::new();
    for field in fields {
        let name = field.split(':').next().unwrap_or_default().trim();
        if name.eq_ignore_ascii_case("MIME-Version") {
            continue;
        }
        if name.len() >= 8 && name[..8].eq_ignore_ascii_case("content-") {
            entity_headers.push_str(&field);
            entity_headers.push_str("\r\n");
        } else {
            outer.push_str(&field);
            outer.push_str("\r\n");
        }
    }
    if entity_headers.is_empty() {
        entity_headers.push_str("Content-Type: text/plain; charset=us-ascii\r\n");
    }
    let mut entity = entity_headers.into_bytes();
    entity.extend_from_slice(b"\r\n");
    entity.extend_from_slice(&canonicalize_crlf(body));
    (outer, entity)
}

fn new_boundary() -> String {
    format!("=_email-rs-{}", uuid::Uuid::new_v4().simple())
}

fn wrap_base64(bytes: &[u8]) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    encoded
        .as_bytes()
        .chunks(76)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// RFC 1847 `multipart/signed` around `entity`.
fn multipart_signed(
    entity: &[u8],
    protocol: &str,
    micalg: &str,
    preamble: &str,
    signature_part: &str,
) -> Vec<u8> {
    let boundary = new_boundary();
    let mut out = format!(
        "Content-Type: multipart/signed; micalg={micalg};\r\n protocol=\"{protocol}\";\r\n boundary=\"{boundary}\"\r\n\r\n{preamble}\r\n--{boundary}\r\n"
    )
    .into_bytes();
    out.extend_from_slice(entity);
    out.extend_from_slice(
        format!("\r\n--{boundary}\r\n{signature_part}\r\n--{boundary}--\r\n").as_bytes(),
    );
    out
}

// OpenPGP ------------------------------------------------------------------

/// The subkey to encrypt to: one flagged for encryption, else any subkey
/// whose algorithm can encrypt.
fn encryption_subkey(key: &SignedPublicKey) -> Option<&SignedPublicSubKey> {
    let can_encrypt = |sub: &&SignedPublicSubKey| sub.key.algorithm().can_encrypt();
    key.public_subkeys
        .iter()
        .filter(can_encrypt)
        .find(|sub| {
            sub.signatures.iter().any(|sig| {
                let flags = sig.key_flags();
                flags.encrypt_comms() || flags.encrypt_storage()
            })
        })
        .or_else(|| key.public_subkeys.iter().find(can_encrypt))
}

fn openpgp_detached_signature(content: &[u8], key: &SignedSecretKey) -> Result<String> {
    let rng = rand::thread_rng();
    let password = Password::empty();
    // Prefer a signing subkey; fall back to the primary key.
    let signing_subkey = key
        .secret_subkeys
        .iter()
        .find(|sub| sub.signatures.iter().any(|sig| sig.key_flags().sign()));
    let signature = match signing_subkey {
        Some(sub) => DetachedSignature::sign_binary_data(
            rng,
            &sub.key,
            &password,
            HashAlgorithm::Sha256,
            content,
        ),
        None => DetachedSignature::sign_binary_data(
            rng,
            &key.primary_key,
            &password,
            HashAlgorithm::Sha256,
            content,
        ),
    }
    .map_err(|e| AppError::Validation(format!("OpenPGP signing failed: {e}")))?;
    signature
        .to_armored_string(ArmorOptions::default())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("armor signature: {e}")))
}

fn openpgp_sign_entity(entity: &[u8], key: &SignedSecretKey) -> Result<Vec<u8>> {
    let armored = openpgp_detached_signature(entity, key)?;
    let armored =
        String::from_utf8_lossy(&canonicalize_crlf(armored.trim_end().as_bytes())).into_owned();
    Ok(multipart_signed(
        entity,
        "application/pgp-signature",
        "pgp-sha256",
        "This is an OpenPGP/MIME signed message (RFC 4880 and 3156)",
        &format!(
            "Content-Type: application/pgp-signature; name=\"signature.asc\"\r\n\
             Content-Description: OpenPGP digital signature\r\n\
             Content-Disposition: attachment; filename=\"signature.asc\"\r\n\r\n{armored}"
        ),
    ))
}

fn openpgp_encrypt_entity(entity: &[u8], recipients: &[SignedPublicKey]) -> Result<Vec<u8>> {
    if recipients.is_empty() {
        return Err(AppError::Validation(
            "cannot encrypt: the message has no recipients with OpenPGP keys".into(),
        ));
    }
    let mut builder = MessageBuilder::from_bytes("", entity.to_vec())
        .seipd_v1(rand::thread_rng(), SymmetricKeyAlgorithm::AES256);
    for key in recipients {
        let sub = encryption_subkey(key).ok_or_else(|| {
            AppError::Validation("recipient OpenPGP key has no encryption subkey".into())
        })?;
        builder
            .encrypt_to_key(rand::thread_rng(), sub)
            .map_err(|e| AppError::Validation(format!("OpenPGP encryption failed: {e}")))?;
    }
    let armored = builder
        .to_armored_string(rand::thread_rng(), ArmorOptions::default())
        .map_err(|e| AppError::Validation(format!("OpenPGP encryption failed: {e}")))?;
    let armored =
        String::from_utf8_lossy(&canonicalize_crlf(armored.trim_end().as_bytes())).into_owned();
    let boundary = new_boundary();
    Ok(format!(
        "Content-Type: multipart/encrypted;\r\n protocol=\"application/pgp-encrypted\";\r\n boundary=\"{boundary}\"\r\n\r\n\
         This is an OpenPGP/MIME encrypted message (RFC 4880 and 3156)\r\n\
         --{boundary}\r\n\
         Content-Type: application/pgp-encrypted\r\n\
         Content-Description: PGP/MIME version identification\r\n\r\n\
         Version: 1\r\n\r\n\
         --{boundary}\r\n\
         Content-Type: application/octet-stream; name=\"encrypted.asc\"\r\n\
         Content-Description: OpenPGP encrypted message\r\n\
         Content-Disposition: inline; filename=\"encrypted.asc\"\r\n\r\n\
         {armored}\r\n\
         --{boundary}--\r\n"
    )
    .into_bytes())
}

// S/MIME -------------------------------------------------------------------

fn der_error(e: der::Error) -> AppError {
    AppError::Internal(anyhow::anyhow!("CMS encoding failed: {e}"))
}

fn attribute(oid: ObjectIdentifier, value: Any) -> Result<Attribute> {
    Ok(Attribute {
        oid,
        values: SetOfVec::try_from(vec![value]).map_err(der_error)?,
    })
}

/// DER `ContentInfo` holding a detached `SignedData` over `content`.
pub fn smime_signature(content: &[u8], identity: &SmimeIdentity) -> Result<Vec<u8>> {
    let digest = HashAlg::Sha256.digest(content);
    let signed_attrs: SignedAttributes = SetOfVec::try_from(vec![
        attribute(
            OID_CONTENT_TYPE,
            Any::encode_from(&OID_DATA).map_err(der_error)?,
        )?,
        attribute(
            OID_MESSAGE_DIGEST,
            Any::encode_from(&OctetString::new(digest).map_err(der_error)?).map_err(der_error)?,
        )?,
    ])
    .map_err(der_error)?;
    let to_sign = signed_attrs.to_der().map_err(der_error)?;
    let (signature, signature_algorithm) = match &identity.key {
        SmimePrivateKey::Rsa(key) => {
            use rsa::signature::{SignatureEncoding, Signer};
            let signer = rsa::pkcs1v15::SigningKey::<sha2_010::Sha256>::new((**key).clone());
            let signature = signer
                .try_sign(&to_sign)
                .map_err(|e| AppError::Validation(format!("S/MIME signing failed: {e}")))?;
            (
                signature.to_vec(),
                AlgorithmIdentifierOwned {
                    oid: OID_SHA256_WITH_RSA,
                    parameters: Some(Any::null()),
                },
            )
        }
        SmimePrivateKey::P256(key) => {
            use p256::ecdsa::signature::Signer;
            let signer = p256::ecdsa::SigningKey::from(key.clone());
            let signature: p256::ecdsa::DerSignature = signer
                .try_sign(&to_sign)
                .map_err(|e| AppError::Validation(format!("S/MIME signing failed: {e}")))?;
            (
                signature.as_bytes().to_vec(),
                AlgorithmIdentifierOwned {
                    oid: OID_ECDSA_SHA256,
                    parameters: None,
                },
            )
        }
    };
    let sha256 = AlgorithmIdentifierOwned {
        oid: OID_SHA256,
        parameters: None,
    };
    let cert = &identity.certificate;
    let signer_info = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: cert.tbs_certificate.issuer.clone(),
            serial_number: cert.tbs_certificate.serial_number.clone(),
        }),
        digest_alg: sha256.clone(),
        signed_attrs: Some(signed_attrs),
        signature_algorithm,
        signature: OctetString::new(signature).map_err(der_error)?,
        unsigned_attrs: None,
    };
    let signed_data = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: SetOfVec::try_from(vec![sha256]).map_err(der_error)?,
        encap_content_info: EncapsulatedContentInfo {
            econtent_type: OID_DATA,
            econtent: None,
        },
        certificates: Some(CertificateSet(
            SetOfVec::try_from(vec![cms::cert::CertificateChoices::Certificate(
                cert.clone(),
            )])
            .map_err(der_error)?,
        )),
        crls: None,
        signer_infos: SignerInfos(SetOfVec::try_from(vec![signer_info]).map_err(der_error)?),
    };
    ContentInfo {
        content_type: OID_SIGNED_DATA,
        content: Any::encode_from(&signed_data).map_err(der_error)?,
    }
    .to_der()
    .map_err(der_error)
}

fn smime_sign_entity(entity: &[u8], identity: &SmimeIdentity) -> Result<Vec<u8>> {
    let der = smime_signature(entity, identity)?;
    Ok(multipart_signed(
        entity,
        "application/pkcs7-signature",
        "sha-256",
        "This is a cryptographically signed message in MIME format.",
        &format!(
            "Content-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\n\
             Content-Transfer-Encoding: base64\r\n\
             Content-Disposition: attachment; filename=\"smime.p7s\"\r\n\
             Content-Description: S/MIME Cryptographic Signature\r\n\r\n{}",
            wrap_base64(&der)
        ),
    ))
}

fn rsa_public_key(cert: &Certificate) -> Option<rsa::RsaPublicKey> {
    use rsa::pkcs1::DecodeRsaPublicKey;
    let spki = &cert.tbs_certificate.subject_public_key_info;
    if spki.algorithm.oid != OID_RSA_ENCRYPTION {
        return None;
    }
    rsa::RsaPublicKey::from_pkcs1_der(spki.subject_public_key.as_bytes()?).ok()
}

/// AES-CBC with PKCS#7 padding, for the three AES key sizes.
enum AesCbc {
    Aes128(aes_gcm::aes::Aes128),
    Aes192(aes_gcm::aes::Aes192),
    Aes256(aes_gcm::aes::Aes256),
}

impl AesCbc {
    fn new(oid: &ObjectIdentifier, key: &[u8]) -> Option<Self> {
        match (*oid, key.len()) {
            (OID_AES128_CBC, 16) => aes_gcm::aes::Aes128::new_from_slice(key)
                .ok()
                .map(Self::Aes128),
            (OID_AES192_CBC, 24) => aes_gcm::aes::Aes192::new_from_slice(key)
                .ok()
                .map(Self::Aes192),
            (OID_AES256_CBC, 32) => aes_gcm::aes::Aes256::new_from_slice(key)
                .ok()
                .map(Self::Aes256),
            _ => None,
        }
    }

    fn key_len(oid: &ObjectIdentifier) -> Option<usize> {
        match *oid {
            OID_AES128_CBC => Some(16),
            OID_AES192_CBC => Some(24),
            OID_AES256_CBC => Some(32),
            _ => None,
        }
    }

    fn encrypt_block(&self, block: &mut [u8; 16]) {
        let block = GenericArray::from_mut_slice(block);
        match self {
            Self::Aes128(c) => c.encrypt_block(block),
            Self::Aes192(c) => c.encrypt_block(block),
            Self::Aes256(c) => c.encrypt_block(block),
        }
    }

    fn decrypt_block(&self, block: &mut [u8; 16]) {
        let block = GenericArray::from_mut_slice(block);
        match self {
            Self::Aes128(c) => c.decrypt_block(block),
            Self::Aes192(c) => c.decrypt_block(block),
            Self::Aes256(c) => c.decrypt_block(block),
        }
    }

    fn encrypt(&self, iv: &[u8; 16], plaintext: &[u8]) -> Vec<u8> {
        let pad = 16 - plaintext.len() % 16;
        let mut data = plaintext.to_vec();
        data.extend(std::iter::repeat_n(pad as u8, pad));
        let mut previous = *iv;
        for chunk in data.chunks_mut(16) {
            let mut block = [0u8; 16];
            for (i, byte) in block.iter_mut().enumerate() {
                *byte = chunk[i] ^ previous[i];
            }
            self.encrypt_block(&mut block);
            chunk.copy_from_slice(&block);
            previous = block;
        }
        data
    }

    fn decrypt(&self, iv: &[u8], ciphertext: &[u8]) -> Option<Vec<u8>> {
        if iv.len() != 16 || ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
            return None;
        }
        let mut previous = [0u8; 16];
        previous.copy_from_slice(iv);
        let mut out = Vec::with_capacity(ciphertext.len());
        for chunk in ciphertext.chunks(16) {
            let mut block = [0u8; 16];
            block.copy_from_slice(chunk);
            let saved = block;
            self.decrypt_block(&mut block);
            for (i, byte) in block.iter().enumerate() {
                out.push(byte ^ previous[i]);
            }
            previous = saved;
        }
        let pad = *out.last()? as usize;
        if pad == 0 || pad > 16 || pad > out.len() {
            return None;
        }
        if !out[out.len() - pad..].iter().all(|&b| b as usize == pad) {
            return None;
        }
        out.truncate(out.len() - pad);
        Some(out)
    }
}

/// DER `ContentInfo` holding `EnvelopedData` (AES-256-CBC content, RSA
/// PKCS#1 v1.5 key transport) of `content` for `recipients`.
pub fn smime_envelope(content: &[u8], recipients: &[Certificate]) -> Result<Vec<u8>> {
    if recipients.is_empty() {
        return Err(AppError::Validation(
            "cannot encrypt: the message has no recipients with S/MIME certificates".into(),
        ));
    }
    let mut rng = rand::thread_rng();
    let mut cek = [0u8; 32];
    rng.fill_bytes(&mut cek);
    let mut iv = [0u8; 16];
    rng.fill_bytes(&mut iv);
    let cipher = AesCbc::new(&OID_AES256_CBC, &cek)
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("AES key setup failed")))?;
    let ciphertext = cipher.encrypt(&iv, content);

    let mut infos = Vec::with_capacity(recipients.len());
    for cert in recipients {
        let key = rsa_public_key(cert).ok_or_else(|| {
            AppError::Validation("recipient S/MIME certificate does not hold an RSA key".into())
        })?;
        let encrypted_key = key
            .encrypt(&mut rng, rsa::Pkcs1v15Encrypt, &cek)
            .map_err(|e| AppError::Validation(format!("S/MIME key encryption failed: {e}")))?;
        infos.push(RecipientInfo::Ktri(KeyTransRecipientInfo {
            version: CmsVersion::V0,
            rid: RecipientIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
                issuer: cert.tbs_certificate.issuer.clone(),
                serial_number: cert.tbs_certificate.serial_number.clone(),
            }),
            key_enc_alg: AlgorithmIdentifierOwned {
                oid: OID_RSA_ENCRYPTION,
                parameters: Some(Any::null()),
            },
            enc_key: OctetString::new(encrypted_key).map_err(der_error)?,
        }));
    }
    let enveloped = EnvelopedData {
        version: CmsVersion::V0,
        originator_info: None,
        recip_infos: RecipientInfos(SetOfVec::try_from(infos).map_err(der_error)?),
        encrypted_content: EncryptedContentInfo {
            content_type: OID_DATA,
            content_enc_alg: AlgorithmIdentifierOwned {
                oid: OID_AES256_CBC,
                parameters: Some(
                    Any::encode_from(&OctetString::new(iv.to_vec()).map_err(der_error)?)
                        .map_err(der_error)?,
                ),
            },
            encrypted_content: Some(OctetString::new(ciphertext).map_err(der_error)?),
        },
        unprotected_attrs: None,
    };
    ContentInfo {
        content_type: OID_ENVELOPED_DATA,
        content: Any::encode_from(&enveloped).map_err(der_error)?,
    }
    .to_der()
    .map_err(der_error)
}

fn smime_encrypt_entity(entity: &[u8], recipients: &[Certificate]) -> Result<Vec<u8>> {
    let der = smime_envelope(entity, recipients)?;
    Ok(format!(
        "Content-Type: application/pkcs7-mime; smime-type=enveloped-data;\r\n name=\"smime.p7m\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         Content-Disposition: attachment; filename=\"smime.p7m\"\r\n\
         Content-Description: S/MIME Encrypted Message\r\n\r\n{}\r\n",
        wrap_base64(&der)
    )
    .into_bytes())
}

// ---------------------------------------------------------------------------
// Incoming

/// Which encryption a message's top-level `Content-Type` declares.
pub fn encryption_protocol(raw_headers: &str) -> Option<SignatureProtocol> {
    let content_type = content_type_from_headers(raw_headers)?;
    let media = media_type(&content_type).to_ascii_lowercase();
    match media.as_str() {
        "multipart/encrypted" => content_type_param(&content_type, "protocol")
            .filter(|p| p.eq_ignore_ascii_case("application/pgp-encrypted"))
            .map(|_| SignatureProtocol::Openpgp),
        "application/pkcs7-mime" | "application/x-pkcs7-mime" => {
            match content_type_param(&content_type, "smime-type") {
                Some(kind) if kind.eq_ignore_ascii_case("enveloped-data") => {
                    Some(SignatureProtocol::Smime)
                }
                Some(_) => None,
                // Without smime-type, a .p7m name means enveloped data.
                None => {
                    let name = content_type_param(&content_type, "name").unwrap_or_default();
                    name.to_ascii_lowercase()
                        .ends_with(".p7m")
                        .then_some(SignatureProtocol::Smime)
                }
            }
        }
        _ => None,
    }
}

/// Whether the cached headers declare an encrypted message.
pub fn headers_declare_encrypted(raw_headers: &str) -> bool {
    encryption_protocol(raw_headers).is_some()
}

/// Private keys available for decryption.
#[derive(Default, Clone)]
pub struct DecryptionKeys {
    pub openpgp: Vec<SignedSecretKey>,
    pub smime: Vec<SmimeIdentity>,
}

impl DecryptionKeys {
    pub async fn load(pool: &SqlitePool) -> Result<Self> {
        Ok(Self {
            openpgp: crate::crypto_keys::openpgp_secret_keys(pool).await?,
            smime: crate::crypto_keys::smime_identities(pool).await?,
        })
    }
}

/// Result of decrypting a message.
#[derive(Debug, Clone, Default)]
pub struct Decrypted {
    pub encryption: MessageEncryption,
    /// The decrypted MIME entity (headers and body), when decryption worked.
    pub entity: Option<Vec<u8>>,
    /// Signature status when the OpenPGP payload carried its own signature
    /// (RFC 3156 section 6.2); `None` means "check `entity` for an RFC 1847
    /// signature instead".
    pub signature: Option<MessageSignature>,
}

fn decryption_failure(
    protocol: SignatureProtocol,
    status: EncryptionStatus,
    detail: impl Into<String>,
) -> Decrypted {
    Decrypted {
        encryption: MessageEncryption {
            status,
            protocol: Some(protocol),
            key_id: None,
            detail: Some(detail.into()),
        },
        ..Decrypted::default()
    }
}

/// Result for an encrypted message whose original could not be fetched.
pub fn unavailable(headers: &str, reason: impl Into<String>) -> MessageEncryption {
    MessageEncryption {
        status: EncryptionStatus::Error,
        protocol: encryption_protocol(headers),
        key_id: None,
        detail: Some(reason.into()),
    }
}

/// Decrypt a complete RFC 822 message. Unencrypted messages come back with
/// status `unencrypted` and no entity. Never panics on hostile input.
pub fn decrypt_message(raw: &[u8], keys: &DecryptionKeys, trust: &TrustStore) -> Decrypted {
    let (header_bytes, body) = split_header_body(raw);
    let headers = String::from_utf8_lossy(header_bytes);
    let Some(protocol) = encryption_protocol(&headers) else {
        return Decrypted::default();
    };
    match protocol {
        SignatureProtocol::Openpgp => {
            let content_type = content_type_from_headers(&headers).unwrap_or_default();
            let Some(boundary) = content_type_param(&content_type, "boundary") else {
                return decryption_failure(
                    protocol,
                    EncryptionStatus::Error,
                    "multipart/encrypted without a boundary",
                );
            };
            let Some(payload) = encrypted_payload(body, &boundary) else {
                return decryption_failure(
                    protocol,
                    EncryptionStatus::Error,
                    "malformed multipart/encrypted body",
                );
            };
            decrypt_openpgp(&payload, keys, trust)
        }
        SignatureProtocol::Smime => {
            let encoding = header_value(&headers, "Content-Transfer-Encoding").unwrap_or_default();
            let der = if encoding.trim().eq_ignore_ascii_case("base64") {
                match decode_base64(body) {
                    Some(der) => der,
                    None => {
                        return decryption_failure(
                            protocol,
                            EncryptionStatus::Error,
                            "encrypted content is not valid base64",
                        )
                    }
                }
            } else {
                body.to_vec()
            };
            decrypt_smime(&der, keys)
        }
    }
}

/// The second body part of a `multipart/encrypted` (the ciphertext),
/// transfer-decoded.
fn encrypted_payload(body: &[u8], boundary: &str) -> Option<Vec<u8>> {
    let delimiter = format!("--{boundary}");
    let text = String::from_utf8_lossy(body);
    let mut parts: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(rest) = line.strip_prefix(&delimiter) {
            let rest = rest.trim_end_matches([' ', '\t']);
            if let Some(done) = current.take() {
                parts.push(done);
            }
            if rest == "--" {
                break;
            }
            if rest.is_empty() {
                current = Some(String::new());
                continue;
            }
        }
        if let Some(part) = current.as_mut() {
            part.push_str(line);
            part.push_str("\r\n");
        }
    }
    let part = parts.get(1)?;
    let (headers, content) = split_header_body(part.as_bytes());
    let headers = String::from_utf8_lossy(headers);
    let encoding = header_value(&headers, "Content-Transfer-Encoding").unwrap_or_default();
    if encoding.trim().eq_ignore_ascii_case("base64") {
        decode_base64(content)
    } else {
        Some(content.to_vec())
    }
}

fn decrypt_openpgp(payload: &[u8], keys: &DecryptionKeys, trust: &TrustStore) -> Decrypted {
    let protocol = SignatureProtocol::Openpgp;
    let text = String::from_utf8_lossy(payload).into_owned();
    let parsed = if text.contains("-----BEGIN PGP MESSAGE-----") {
        Message::from_string(&text).map(|(message, _)| message)
    } else {
        Message::from_bytes(payload)
    };
    let message = match parsed {
        Ok(message) => message,
        Err(_) => {
            return decryption_failure(
                protocol,
                EncryptionStatus::Error,
                "unreadable OpenPGP encrypted message",
            )
        }
    };
    let Message::Encrypted { esk, .. } = &message else {
        return decryption_failure(
            protocol,
            EncryptionStatus::Error,
            "OpenPGP payload is not encrypted",
        );
    };
    let matches_key = |key: &SignedSecretKey| {
        esk.iter().any(|esk| match esk {
            pgp::composed::Esk::PublicKeyEncryptedSessionKey(pkesk) => {
                pkesk.match_identity(&key.primary_key)
                    || key
                        .secret_subkeys
                        .iter()
                        .any(|sub| pkesk.match_identity(&sub.key))
            }
            _ => false,
        })
    };
    let Some(key) = keys.openpgp.iter().find(|key| matches_key(key)) else {
        return decryption_failure(
            protocol,
            EncryptionStatus::MissingKey,
            "no stored OpenPGP secret key can decrypt this message",
        );
    };
    let key_id = Some(format!("{:X}", key.primary_key.fingerprint()));
    let failed = |detail: &str| Decrypted {
        encryption: MessageEncryption {
            status: EncryptionStatus::Error,
            protocol: Some(protocol),
            key_id: key_id.clone(),
            detail: Some(detail.to_string()),
        },
        ..Decrypted::default()
    };
    let mut decrypted = match message.decrypt(&Password::empty(), key) {
        Ok(decrypted) => decrypted,
        Err(_) => return failed("OpenPGP decryption failed (corrupted or unsupported ciphertext)"),
    };
    if decrypted.is_compressed() {
        decrypted = match decrypted.decompress() {
            Ok(decompressed) => decompressed,
            Err(_) => return failed("OpenPGP decompression failed"),
        };
    }
    let signed = decrypted.is_signed() || decrypted.is_one_pass_signed();
    let data = match decrypted.as_data_vec() {
        Ok(data) => data,
        Err(_) => return failed("OpenPGP decryption failed (corrupted or unsupported ciphertext)"),
    };
    let signature = signed.then(|| {
        for trusted in &trust.openpgp_keys {
            let candidates: Vec<&dyn pgp::types::VerifyingKey> =
                std::iter::once(&trusted.primary_key as &dyn pgp::types::VerifyingKey)
                    .chain(
                        trusted
                            .public_subkeys
                            .iter()
                            .map(|sub| &sub.key as &dyn pgp::types::VerifyingKey),
                    )
                    .collect();
            if candidates
                .into_iter()
                .any(|candidate| decrypted.verify(candidate).is_ok())
            {
                let (name, email) = crate::signature::openpgp_user(trusted);
                return MessageSignature {
                    status: SignatureVerificationStatus::Valid,
                    protocol: Some(protocol),
                    signer_name: name,
                    signer_email: email,
                    key_id: Some(format!("{:X}", trusted.primary_key.fingerprint())),
                    detail: None,
                };
            }
        }
        MessageSignature {
            status: SignatureVerificationStatus::UnknownKey,
            protocol: Some(protocol),
            detail: Some("signed by a key that is not trusted".to_string()),
            ..MessageSignature::default()
        }
    });
    Decrypted {
        encryption: MessageEncryption {
            status: EncryptionStatus::Decrypted,
            protocol: Some(protocol),
            key_id,
            detail: None,
        },
        entity: Some(data),
        signature,
    }
}

fn decrypt_smime(der: &[u8], keys: &DecryptionKeys) -> Decrypted {
    let protocol = SignatureProtocol::Smime;
    let error = |detail: &str| decryption_failure(protocol, EncryptionStatus::Error, detail);
    let Ok(info) = ContentInfo::from_der(der) else {
        return error("unreadable PKCS#7 encrypted message");
    };
    if info.content_type != OID_ENVELOPED_DATA {
        return error("PKCS#7 content is not EnvelopedData");
    }
    let Ok(enveloped) = info.content.decode_as::<EnvelopedData>() else {
        return error("unreadable PKCS#7 EnvelopedData");
    };
    let recipient = enveloped.recip_infos.0.iter().find_map(|info| {
        let RecipientInfo::Ktri(ktri) = info else {
            return None;
        };
        let identity = keys.smime.iter().find(|identity| {
            let cert = &identity.certificate.tbs_certificate;
            match &ktri.rid {
                RecipientIdentifier::IssuerAndSerialNumber(ias) => {
                    cert.issuer == ias.issuer && cert.serial_number == ias.serial_number
                }
                RecipientIdentifier::SubjectKeyIdentifier(ski) => cert
                    .extensions
                    .iter()
                    .flatten()
                    .filter(|ext| ext.extn_id == ObjectIdentifier::new_unwrap("2.5.29.14"))
                    .any(|ext| {
                        OctetString::from_der(ext.extn_value.as_bytes())
                            .is_ok_and(|value| value.as_bytes() == ski.0.as_bytes())
                    }),
            }
        })?;
        Some((ktri, identity))
    });
    let Some((ktri, identity)) = recipient else {
        return decryption_failure(
            protocol,
            EncryptionStatus::MissingKey,
            "no stored S/MIME certificate with private key can decrypt this message",
        );
    };
    let key_id = Some(crate::crypto_keys::certificate_serial(
        &identity.certificate,
    ));
    let failed = |detail: &str| Decrypted {
        encryption: MessageEncryption {
            status: EncryptionStatus::Error,
            protocol: Some(protocol),
            key_id: key_id.clone(),
            detail: Some(detail.to_string()),
        },
        ..Decrypted::default()
    };
    let SmimePrivateKey::Rsa(private) = &identity.key else {
        return failed("only RSA key transport is supported for S/MIME decryption");
    };
    if ktri.key_enc_alg.oid != OID_RSA_ENCRYPTION {
        return failed("unsupported S/MIME key transport algorithm");
    }
    let Ok(cek) = private.decrypt(rsa::Pkcs1v15Encrypt, ktri.enc_key.as_bytes()) else {
        return failed("S/MIME decryption failed (corrupted or unsupported ciphertext)");
    };
    let content = &enveloped.encrypted_content;
    let alg = &content.content_enc_alg;
    if AesCbc::key_len(&alg.oid).is_none() {
        return failed("unsupported S/MIME content encryption algorithm");
    }
    let Some(cipher) = AesCbc::new(&alg.oid, &cek) else {
        return failed("S/MIME decryption failed (corrupted or unsupported ciphertext)");
    };
    let Some(iv) = alg
        .parameters
        .as_ref()
        .and_then(|params| params.decode_as::<OctetString>().ok())
    else {
        return failed("S/MIME content encryption has no IV");
    };
    let Some(ciphertext) = content.encrypted_content.as_ref() else {
        return failed("S/MIME message has no encrypted content");
    };
    let Some(plaintext) = cipher.decrypt(iv.as_bytes(), ciphertext.as_bytes()) else {
        return failed("S/MIME decryption failed (corrupted or unsupported ciphertext)");
    };
    Decrypted {
        encryption: MessageEncryption {
            status: EncryptionStatus::Decrypted,
            protocol: Some(protocol),
            key_id,
            detail: None,
        },
        entity: Some(plaintext),
        signature: None,
    }
}

/// Signature status of a decrypted message: the OpenPGP embedded signature,
/// else any RFC 1847 `multipart/signed` inside the decrypted entity.
pub fn inner_signature(decrypted: &Decrypted, trust: &TrustStore) -> MessageSignature {
    if let Some(signature) = &decrypted.signature {
        return signature.clone();
    }
    match &decrypted.entity {
        Some(entity) => crate::signature::verify_message(entity, trust),
        None => MessageSignature::default(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
