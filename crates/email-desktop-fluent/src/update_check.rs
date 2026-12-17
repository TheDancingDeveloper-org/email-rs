//! Opt-in update check (email-rs #88).
//!
//! Nothing here runs at startup. The check only happens when the user picks
//! "Check for updates" in the command palette, and it can be switched off
//! completely with `EMAIL_RS_UPDATE_CHECK=off`. The endpoint defaults to the
//! GitHub release asset and can be overridden with `EMAIL_RS_UPDATE_URL`.
//!
//! Trust model (see `docs/packaging-and-updates.md`):
//! - `update-manifest.json` is produced by `release.yml`, published next to
//!   `update-manifest.json.sha256` and a keyless cosign bundle
//!   (`update-manifest.json.sigstore.json`).
//! - The app fetches the manifest and its `.sha256` sidecar over HTTPS
//!   (loopback HTTP is allowed for testing), checks the SHA-256 digest, and
//!   rejects a manifest that does not name its signature bundle, that is
//!   malformed, or that offers a version older than the running one.
//! - When `cosign` is on `PATH`, the bundle is verified cryptographically
//!   against the release workflow identity; otherwise the result says that
//!   only the digest was checked.
//!
//! The crate has no JSON or hashing dependency, so this module carries a small
//! JSON reader and a SHA-256 implementation of its own.

use std::cmp::Ordering;
use std::fmt;
use std::process::Command;

pub(crate) const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/TheDancingDeveloper-org/email-rs/releases/latest/download/update-manifest.json";
pub(crate) const MANIFEST_SCHEMA: u64 = 1;
pub(crate) const RELEASE_IDENTITY_REGEXP: &str =
    "(?i)^https://github\\.com/TheDancingDeveloper-org/email-rs/\\.github/workflows/release\\.yml@refs/tags/v";
pub(crate) const OIDC_ISSUER: &str = "https://token.actions.githubusercontent.com";

// ── Versions ────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) major: u64,
    pub(crate) minor: u64,
    pub(crate) patch: u64,
    pub(crate) pre: Vec<String>,
}

impl Version {
    /// Parses `1.2.3`, `v1.2.3`, `1.2.3-rc.1` and `1.2.3+build` (build
    /// metadata is ignored, as semver says).
    pub(crate) fn parse(input: &str) -> Result<Self, UpdateError> {
        let bad = || UpdateError::InvalidVersion(input.to_string());
        let s = input.trim();
        let s = s
            .strip_prefix('v')
            .or_else(|| s.strip_prefix('V'))
            .unwrap_or(s);
        let s = s.split('+').next().unwrap_or_default();
        let (core, pre) = match s.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (s, None),
        };
        let mut parts = core.split('.');
        let mut num = || -> Result<u64, UpdateError> {
            let part = parts.next().ok_or_else(bad)?;
            if part.is_empty()
                || !part.bytes().all(|b| b.is_ascii_digit())
                || (part.len() > 1 && part.starts_with('0'))
            {
                return Err(bad());
            }
            part.parse().map_err(|_| bad())
        };
        let (major, minor, patch) = (num()?, num()?, num()?);
        if parts.next().is_some() {
            return Err(bad());
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => {
                let ids: Vec<String> = pre.split('.').map(str::to_string).collect();
                if ids.iter().any(|id| {
                    id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }) {
                    return Err(bad());
                }
                ids
            }
        };
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => compare_pre(&self.pre, &other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_pre(a: &[String], b: &[String]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

// ── Errors and results ──────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateError {
    Disabled,
    InvalidUrl(String),
    InvalidVersion(String),
    MalformedManifest(String),
    Unsigned,
    DigestMismatch,
    SignatureInvalid(String),
    Downgrade { current: String, offered: String },
    Fetch(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disabled => write!(f, "update checks are disabled (EMAIL_RS_UPDATE_CHECK=off)"),
            Self::InvalidUrl(why) => write!(f, "update URL refused: {why}"),
            Self::InvalidVersion(v) => write!(f, "invalid version {v:?}"),
            Self::MalformedManifest(why) => write!(f, "update manifest is malformed: {why}"),
            Self::Unsigned => write!(f, "update manifest names no signature bundle"),
            Self::DigestMismatch => write!(f, "update manifest digest does not match"),
            Self::SignatureInvalid(why) => write!(f, "update manifest signature is invalid: {why}"),
            Self::Downgrade { current, offered } => {
                write!(f, "refusing downgrade from {current} to {offered}")
            }
            Self::Fetch(why) => write!(f, "could not fetch the update manifest: {why}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verification {
    /// `cosign verify-blob` accepted the bundle.
    Signature,
    /// Only the SHA-256 sidecar was checked (cosign not installed).
    DigestOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateStatus {
    UpToDate {
        current: Version,
    },
    Available {
        current: Version,
        latest: Version,
        release_url: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateOutcome {
    pub(crate) status: UpdateStatus,
    pub(crate) verification: Verification,
}

impl UpdateOutcome {
    pub(crate) fn summary(&self) -> String {
        let how = match self.verification {
            Verification::Signature => "signature verified",
            Verification::DigestOnly => "digest verified; install cosign to verify the signature",
        };
        match &self.status {
            UpdateStatus::UpToDate { current } => {
                format!("email-rs {current} is up to date ({how})")
            }
            UpdateStatus::Available {
                latest,
                release_url,
                ..
            } => format!("email-rs {latest} is available: {release_url} ({how})"),
        }
    }
}

// ── Configuration ───────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateConfig {
    pub(crate) enabled: bool,
    pub(crate) manifest_url: String,
}

impl UpdateConfig {
    pub(crate) fn from_env() -> Self {
        Self::from_values(
            std::env::var("EMAIL_RS_UPDATE_CHECK").ok().as_deref(),
            std::env::var("EMAIL_RS_UPDATE_URL").ok().as_deref(),
        )
    }

    pub(crate) fn from_values(check: Option<&str>, url: Option<&str>) -> Self {
        let enabled = !matches!(
            check.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
            Some("off" | "0" | "false" | "no" | "disabled")
        );
        let manifest_url = url
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .unwrap_or(DEFAULT_MANIFEST_URL)
            .to_string();
        Self {
            enabled,
            manifest_url,
        }
    }
}

/// HTTPS everywhere; plain HTTP only for loopback hosts (local testing).
pub(crate) fn validate_url(url: &str) -> Result<(), UpdateError> {
    let refuse = |why: &str| Err(UpdateError::InvalidUrl(format!("{why}: {url}")));
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return refuse("contains whitespace");
    }
    let (scheme, rest) = match url.split_once("://") {
        Some(parts) => parts,
        None => return refuse("no scheme"),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return refuse("missing host or has user info");
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or_default()
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, _)| h)
    };
    if host.is_empty() {
        return refuse("missing host");
    }
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(()),
        "http"
            if matches!(
                host.to_ascii_lowercase().as_str(),
                "localhost" | "127.0.0.1" | "::1"
            ) =>
        {
            Ok(())
        }
        "http" => refuse("plain HTTP is only allowed for loopback hosts"),
        _ => refuse("unsupported scheme"),
    }
}

// ── Manifest ────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManifestAsset {
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateManifest {
    pub(crate) version: Version,
    pub(crate) tag: String,
    pub(crate) release_url: String,
    pub(crate) signature_bundle: String,
    pub(crate) assets: Vec<ManifestAsset>,
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn parse_manifest(text: &str) -> Result<UpdateManifest, UpdateError> {
    let malformed = |why: &str| UpdateError::MalformedManifest(why.to_string());
    let root = json::parse(text).map_err(|e| malformed(&e))?;
    let obj = root
        .as_object()
        .ok_or_else(|| malformed("root is not an object"))?;
    let string = |key: &str| -> Result<String, UpdateError> {
        obj.get(key)
            .and_then(json::Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| malformed(&format!("missing string field {key:?}")))
    };
    match obj.get("schema").and_then(json::Value::as_u64) {
        Some(MANIFEST_SCHEMA) => {}
        Some(_) => return Err(malformed("unsupported schema")),
        None => return Err(malformed("missing schema")),
    }
    let version = Version::parse(&string("version")?)?;
    let tag = string("tag")?;
    if Version::parse(&tag)? != version {
        return Err(malformed("tag and version disagree"));
    }
    let release_url = string("release_url")?;
    validate_url(&release_url)?;
    let signature_bundle = match obj.get("signature_bundle").and_then(json::Value::as_str) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => return Err(UpdateError::Unsigned),
    };
    let assets = obj
        .get("assets")
        .and_then(json::Value::as_array)
        .ok_or_else(|| malformed("missing assets array"))?
        .iter()
        .map(|asset| {
            let a = asset
                .as_object()
                .ok_or_else(|| malformed("asset is not an object"))?;
            let field = |key: &str| {
                a.get(key)
                    .and_then(json::Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| malformed(&format!("asset missing {key:?}")))
            };
            let asset = ManifestAsset {
                name: field("name")?,
                url: field("url")?,
                sha256: field("sha256")?.to_ascii_lowercase(),
            };
            validate_url(&asset.url)?;
            if !is_sha256_hex(&asset.sha256) {
                return Err(malformed("asset sha256 is not 64 hex digits"));
            }
            Ok(asset)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if assets.is_empty() {
        return Err(malformed("assets is empty"));
    }
    Ok(UpdateManifest {
        version,
        tag,
        release_url,
        signature_bundle,
        assets,
    })
}

/// Checks the manifest bytes against the `sha256sum`-style sidecar
/// (`<hex>  update-manifest.json`, or a bare hex digest).
pub(crate) fn verify_digest(manifest: &[u8], sidecar: &str) -> Result<(), UpdateError> {
    let expected = sidecar
        .split_whitespace()
        .next()
        .map(str::to_ascii_lowercase)
        .filter(|h| is_sha256_hex(h))
        .ok_or(UpdateError::Unsigned)?;
    if sha256_hex(manifest) == expected {
        Ok(())
    } else {
        Err(UpdateError::DigestMismatch)
    }
}

/// Compares the running version with the manifest's. An older offer is an
/// error (a rollback attack or a stale mirror), not "up to date".
pub(crate) fn evaluate(
    current: &str,
    manifest: &UpdateManifest,
) -> Result<UpdateStatus, UpdateError> {
    let current = Version::parse(current)?;
    match manifest.version.cmp(&current) {
        Ordering::Greater => Ok(UpdateStatus::Available {
            current,
            latest: manifest.version.clone(),
            release_url: manifest.release_url.clone(),
        }),
        Ordering::Equal => Ok(UpdateStatus::UpToDate { current }),
        Ordering::Less => Err(UpdateError::Downgrade {
            current: current.to_string(),
            offered: manifest.version.to_string(),
        }),
    }
}

// ── Fetch (explicit user action only) ───────────────────────────────────────

fn fetch(url: &str) -> Result<Vec<u8>, UpdateError> {
    validate_url(url)?;
    // curl ships with Linux, macOS and Windows 10+; the crate has no HTTP
    // client of its own. `--proto` keeps redirects on HTTPS.
    let proto = if url.starts_with("https://") {
        "=https"
    } else {
        "=http,https"
    };
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "20",
            "--max-filesize",
            "1048576",
            "--proto",
            proto,
        ])
        .args(["--proto-redir", "=https", "--", url])
        .output()
        .map_err(|e| UpdateError::Fetch(format!("curl: {e}")))?;
    if !output.status.success() {
        return Err(UpdateError::Fetch(format!("{url} ({})", output.status)));
    }
    Ok(output.stdout)
}

fn verify_signature(manifest: &[u8], bundle: &[u8]) -> Result<Verification, UpdateError> {
    let dir = tempfile::tempdir().map_err(|e| UpdateError::SignatureInvalid(e.to_string()))?;
    let blob = dir.path().join("update-manifest.json");
    let bundle_path = dir.path().join("update-manifest.json.sigstore.json");
    std::fs::write(&blob, manifest).map_err(|e| UpdateError::SignatureInvalid(e.to_string()))?;
    std::fs::write(&bundle_path, bundle)
        .map_err(|e| UpdateError::SignatureInvalid(e.to_string()))?;
    let status = Command::new("cosign")
        .arg("verify-blob")
        .arg("--bundle")
        .arg(&bundle_path)
        .args(["--certificate-identity-regexp", RELEASE_IDENTITY_REGEXP])
        .args(["--certificate-oidc-issuer", OIDC_ISSUER])
        .arg(&blob)
        .output();
    match status {
        // Only a missing cosign binary downgrades to digest-only.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Verification::DigestOnly),
        Err(err) => Err(UpdateError::SignatureInvalid(format!(
            "could not run cosign: {err}"
        ))),
        Ok(out) if out.status.success() => Ok(Verification::Signature),
        Ok(out) => Err(UpdateError::SignatureInvalid(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        )),
    }
}

fn sibling_url(manifest_url: &str, name: &str) -> String {
    if name.contains("://") {
        return name.to_string();
    }
    match manifest_url.rsplit_once('/') {
        Some((base, _)) => format!("{base}/{name}"),
        None => name.to_string(),
    }
}

/// Runs one check. Blocking; call it from a background executor.
pub(crate) fn check_for_updates(
    config: &UpdateConfig,
    current: &str,
) -> Result<UpdateOutcome, UpdateError> {
    if !config.enabled {
        return Err(UpdateError::Disabled);
    }
    let manifest_bytes = fetch(&config.manifest_url)?;
    let sidecar = fetch(&format!("{}.sha256", config.manifest_url))?;
    verify_digest(&manifest_bytes, &String::from_utf8_lossy(&sidecar))?;
    let text = std::str::from_utf8(&manifest_bytes)
        .map_err(|_| UpdateError::MalformedManifest("not UTF-8".into()))?;
    let manifest = parse_manifest(text)?;
    let bundle = fetch(&sibling_url(
        &config.manifest_url,
        &manifest.signature_bundle,
    ))?;
    let verification = verify_signature(&manifest_bytes, &bundle)?;
    let status = evaluate(current, &manifest)?;
    Ok(UpdateOutcome {
        status,
        verification,
    })
}

// ── SHA-256 (FIPS 180-4) ────────────────────────────────────────────────────

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(v);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|b| format!("{b:02x}")).collect()
}

// ── Minimal JSON reader ─────────────────────────────────────────────────────

mod json {
    use std::collections::BTreeMap;

    #[derive(Clone, Debug, PartialEq)]
    pub(crate) enum Value {
        Null,
        Bool(bool),
        Number(f64),
        String(String),
        Array(Vec<Value>),
        Object(BTreeMap<String, Value>),
    }

    impl Value {
        pub(crate) fn as_str(&self) -> Option<&str> {
            match self {
                Self::String(s) => Some(s),
                _ => None,
            }
        }
        pub(crate) fn as_u64(&self) -> Option<u64> {
            match self {
                Self::Number(n) if n.fract() == 0.0 && *n >= 0.0 && *n < 9.0e15 => Some(*n as u64),
                _ => None,
            }
        }
        pub(crate) fn as_array(&self) -> Option<&Vec<Value>> {
            match self {
                Self::Array(a) => Some(a),
                _ => None,
            }
        }
        pub(crate) fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
            match self {
                Self::Object(o) => Some(o),
                _ => None,
            }
        }
    }

    const MAX_DEPTH: usize = 32;

    pub(crate) fn parse(text: &str) -> Result<Value, String> {
        let mut p = Parser {
            s: text.as_bytes(),
            i: 0,
        };
        let v = p.value(0)?;
        p.ws();
        if p.i != p.s.len() {
            return Err(format!("trailing data at byte {}", p.i));
        }
        Ok(v)
    }

    struct Parser<'a> {
        s: &'a [u8],
        i: usize,
    }

    impl Parser<'_> {
        fn ws(&mut self) {
            while matches!(self.s.get(self.i), Some(b' ' | b'\n' | b'\r' | b'\t')) {
                self.i += 1;
            }
        }
        fn err(&self, what: &str) -> String {
            format!("{what} at byte {}", self.i)
        }
        fn lit(&mut self, word: &str, v: Value) -> Result<Value, String> {
            if self.s[self.i..].starts_with(word.as_bytes()) {
                self.i += word.len();
                Ok(v)
            } else {
                Err(self.err("unexpected token"))
            }
        }
        fn value(&mut self, depth: usize) -> Result<Value, String> {
            if depth > MAX_DEPTH {
                return Err(self.err("nesting too deep"));
            }
            self.ws();
            match self.s.get(self.i) {
                Some(b'{') => self.object(depth),
                Some(b'[') => self.array(depth),
                Some(b'"') => self.string().map(Value::String),
                Some(b't') => self.lit("true", Value::Bool(true)),
                Some(b'f') => self.lit("false", Value::Bool(false)),
                Some(b'n') => self.lit("null", Value::Null),
                Some(b'-' | b'0'..=b'9') => self.number(),
                _ => Err(self.err("expected a value")),
            }
        }
        fn object(&mut self, depth: usize) -> Result<Value, String> {
            self.i += 1;
            let mut map = BTreeMap::new();
            self.ws();
            if self.s.get(self.i) == Some(&b'}') {
                self.i += 1;
                return Ok(Value::Object(map));
            }
            loop {
                self.ws();
                if self.s.get(self.i) != Some(&b'"') {
                    return Err(self.err("expected a key"));
                }
                let key = self.string()?;
                self.ws();
                if self.s.get(self.i) != Some(&b':') {
                    return Err(self.err("expected ':'"));
                }
                self.i += 1;
                let v = self.value(depth + 1)?;
                if map.insert(key, v).is_some() {
                    return Err(self.err("duplicate key"));
                }
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(Value::Object(map));
                    }
                    _ => return Err(self.err("expected ',' or '}'")),
                }
            }
        }
        fn array(&mut self, depth: usize) -> Result<Value, String> {
            self.i += 1;
            let mut items = Vec::new();
            self.ws();
            if self.s.get(self.i) == Some(&b']') {
                self.i += 1;
                return Ok(Value::Array(items));
            }
            loop {
                items.push(self.value(depth + 1)?);
                self.ws();
                match self.s.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(b']') => {
                        self.i += 1;
                        return Ok(Value::Array(items));
                    }
                    _ => return Err(self.err("expected ',' or ']'")),
                }
            }
        }
        fn hex4(&mut self) -> Result<u32, String> {
            let digits = self
                .s
                .get(self.i..self.i + 4)
                .ok_or_else(|| self.err("short \\u escape"))?;
            let text = std::str::from_utf8(digits).map_err(|_| self.err("bad \\u escape"))?;
            let n = u32::from_str_radix(text, 16).map_err(|_| self.err("bad \\u escape"))?;
            self.i += 4;
            Ok(n)
        }
        fn string(&mut self) -> Result<String, String> {
            self.i += 1;
            let mut out = Vec::new();
            loop {
                let b = *self
                    .s
                    .get(self.i)
                    .ok_or_else(|| self.err("unterminated string"))?;
                self.i += 1;
                match b {
                    b'"' => return String::from_utf8(out).map_err(|_| self.err("invalid UTF-8")),
                    b'\\' => {
                        let e = *self.s.get(self.i).ok_or_else(|| self.err("bad escape"))?;
                        self.i += 1;
                        let c = match e {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'b' => '\u{8}',
                            b'f' => '\u{c}',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => {
                                let mut n = self.hex4()?;
                                if (0xD800..0xDC00).contains(&n) {
                                    if self.s.get(self.i..self.i + 2) != Some(b"\\u") {
                                        return Err(self.err("lone surrogate"));
                                    }
                                    self.i += 2;
                                    let lo = self.hex4()?;
                                    if !(0xDC00..0xE000).contains(&lo) {
                                        return Err(self.err("bad surrogate pair"));
                                    }
                                    n = 0x10000 + ((n - 0xD800) << 10) + (lo - 0xDC00);
                                }
                                char::from_u32(n).ok_or_else(|| self.err("bad code point"))?
                            }
                            _ => return Err(self.err("bad escape")),
                        };
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                    0x00..=0x1f => return Err(self.err("control character in string")),
                    _ => out.push(b),
                }
            }
        }
        fn number(&mut self) -> Result<Value, String> {
            let start = self.i;
            while matches!(
                self.s.get(self.i),
                Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
            ) {
                self.i += 1;
            }
            std::str::from_utf8(&self.s[start..self.i])
                .ok()
                .and_then(|t| t.parse::<f64>().ok())
                .filter(|n| n.is_finite())
                .map(Value::Number)
                .ok_or_else(|| self.err("bad number"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest_json(version: &str, bundle: Option<&str>) -> String {
        let bundle = bundle
            .map(|b| format!(r#""signature_bundle": "{b}","#))
            .unwrap_or_default();
        format!(
            r#"{{
  "schema": 1,
  "version": "{version}",
  "tag": "v{version}",
  "release_url": "https://github.com/thedancingdeveloper-org/email-rs/releases/tag/v{version}",
  {bundle}
  "assets": [
    {{"name": "email-desktop-fluent_{version}_amd64.deb",
      "url": "https://github.com/thedancingdeveloper-org/email-rs/releases/download/v{version}/email-desktop-fluent_{version}_amd64.deb",
      "sha256": "{DIGEST}"}}
  ]
}}"#
        )
    }

    fn signed(version: &str) -> String {
        manifest_json(version, Some("update-manifest.json.sigstore.json"))
    }

    #[test]
    fn version_parses_v_prefix_prerelease_and_build() {
        let v = Version::parse("v1.2.3-rc.1+abc").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (1, 2, 3));
        assert_eq!(v.pre, vec!["rc".to_string(), "1".to_string()]);
        assert_eq!(v.to_string(), "1.2.3-rc.1");
        for bad in [
            "",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.x.3",
            "1.2.3-",
            "1.2.3-a..b",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad} should not parse");
        }
    }

    #[test]
    fn version_ordering_follows_semver() {
        let order = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
        ];
        for pair in order.windows(2) {
            let (a, b) = (
                Version::parse(pair[0]).unwrap(),
                Version::parse(pair[1]).unwrap(),
            );
            assert!(a < b, "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(
            Version::parse("v0.8.0").unwrap(),
            Version::parse("0.8.0").unwrap()
        );
    }

    #[test]
    fn evaluate_reports_upgrade_up_to_date_and_rejects_downgrade() {
        let m = parse_manifest(&signed("0.9.0")).unwrap();
        assert!(matches!(
            evaluate("0.8.0", &m),
            Ok(UpdateStatus::Available { .. })
        ));
        assert!(matches!(
            evaluate("v0.9.0", &m),
            Ok(UpdateStatus::UpToDate { .. })
        ));
        assert!(matches!(
            evaluate("0.9.0-rc.1", &m),
            Ok(UpdateStatus::Available { .. })
        ));
        assert_eq!(
            evaluate("1.0.0", &m),
            Err(UpdateError::Downgrade {
                current: "1.0.0".into(),
                offered: "0.9.0".into()
            })
        );
    }

    #[test]
    fn manifest_parses_fields() {
        let m = parse_manifest(&signed("1.2.3")).unwrap();
        assert_eq!(m.tag, "v1.2.3");
        assert_eq!(m.signature_bundle, "update-manifest.json.sigstore.json");
        assert_eq!(m.assets.len(), 1);
        assert_eq!(m.assets[0].sha256, DIGEST);
    }

    #[test]
    fn manifest_rejects_unsigned_and_malformed() {
        assert_eq!(
            parse_manifest(&manifest_json("1.0.0", None)),
            Err(UpdateError::Unsigned)
        );
        assert_eq!(
            parse_manifest(&manifest_json("1.0.0", Some(" "))),
            Err(UpdateError::Unsigned)
        );
        for bad in [
            "",
            "[]",
            "{",
            r#"{"schema": 2}"#,
            r#"{"schema": 1, "version": "1.0.0"}"#,
            &signed("1.0.0").replace("\"tag\": \"v1.0.0\"", "\"tag\": \"v1.0.1\""),
            &signed("1.0.0").replace(DIGEST, "abc"),
            &signed("1.0.0").replace(
                "https://github.com/thedancingdeveloper-org/email-rs/releases/download",
                "http://evil.example",
            ),
            &format!("{} trailing", signed("1.0.0")),
            &signed("1.0.0").replace("\"schema\": 1,", "\"schema\": 1, \"schema\": 1,"),
        ] {
            assert!(parse_manifest(bad).is_err(), "should reject: {bad}");
        }
        let no_assets = signed("1.0.0");
        let start = no_assets.find("\"assets\"").unwrap();
        let trimmed = format!("{}\"assets\": []}}", &no_assets[..start]);
        assert!(matches!(
            parse_manifest(&trimmed),
            Err(UpdateError::MalformedManifest(_))
        ));
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn digest_verification_accepts_match_and_rejects_tamper() {
        let body = signed("1.0.0");
        let sidecar = format!("{}  update-manifest.json\n", sha256_hex(body.as_bytes()));
        assert_eq!(verify_digest(body.as_bytes(), &sidecar), Ok(()));
        assert_eq!(
            verify_digest(body.as_bytes(), &sidecar.to_uppercase()),
            Ok(())
        );
        let tampered = body.replace("1.0.0", "9.0.0");
        assert_eq!(
            verify_digest(tampered.as_bytes(), &sidecar),
            Err(UpdateError::DigestMismatch)
        );
        assert_eq!(
            verify_digest(body.as_bytes(), ""),
            Err(UpdateError::Unsigned)
        );
        assert_eq!(
            verify_digest(body.as_bytes(), "not-a-digest"),
            Err(UpdateError::Unsigned)
        );
    }

    #[test]
    fn url_validation_is_https_only_except_loopback() {
        for ok in [
            "https://github.com/x/releases/latest/download/update-manifest.json",
            "http://localhost:8080/update-manifest.json",
            "http://127.0.0.1/m.json",
            "http://[::1]:9000/m.json",
        ] {
            assert_eq!(validate_url(ok), Ok(()), "{ok}");
        }
        for bad in [
            "http://example.com/m.json",
            "http://localhost.evil.com/m.json",
            "ftp://example.com/m.json",
            "file:///etc/passwd",
            "https://user@example.com/m.json",
            "https:///m.json",
            "example.com/m.json",
            "https://example.com/a b",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn config_is_explicit_and_can_be_disabled() {
        let c = UpdateConfig::from_values(None, None);
        assert!(c.enabled);
        assert_eq!(c.manifest_url, DEFAULT_MANIFEST_URL);
        assert!(!UpdateConfig::from_values(Some("off"), None).enabled);
        assert!(!UpdateConfig::from_values(Some(" FALSE "), None).enabled);
        let custom = UpdateConfig::from_values(Some("on"), Some("http://localhost:1/m.json"));
        assert_eq!(custom.manifest_url, "http://localhost:1/m.json");
        assert_eq!(
            check_for_updates(&UpdateConfig::from_values(Some("off"), None), "0.8.0"),
            Err(UpdateError::Disabled)
        );
        // A refused URL fails before any process is spawned.
        assert!(matches!(
            check_for_updates(
                &UpdateConfig::from_values(None, Some("http://example.com/m")),
                "0.8.0"
            ),
            Err(UpdateError::InvalidUrl(_))
        ));
    }

    #[test]
    fn sibling_url_resolves_relative_bundle_names() {
        assert_eq!(
            sibling_url(
                "https://h/a/update-manifest.json",
                "update-manifest.json.sigstore.json"
            ),
            "https://h/a/update-manifest.json.sigstore.json"
        );
        assert_eq!(
            sibling_url("https://h/a/m.json", "https://o/b"),
            "https://o/b"
        );
    }

    #[test]
    fn json_reader_handles_escapes_and_depth() {
        let v =
            json::parse(r#"{"a":"x\u00e9\n\ud83d\ude00","b":[true,false,null,-1.5e2]}"#).unwrap();
        let o = v.as_object().unwrap();
        assert_eq!(o["a"].as_str(), Some("xé\n😀"));
        assert_eq!(o["b"].as_array().unwrap().len(), 4);
        assert!(json::parse(&"[".repeat(100)).is_err());
        assert!(json::parse("\"\\ud800\"").is_err());
    }
}
