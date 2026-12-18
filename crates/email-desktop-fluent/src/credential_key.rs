//! The key that encrypts stored mail passwords and OAuth tokens.
//!
//! A server deployment supplies `EMAIL_RS_CREDENTIAL_KEY`. An installed desktop
//! app has nobody to do that, and without a key no mail account can be saved,
//! so the app creates one per user on first start. On Windows the file is
//! sealed with DPAPI and only opens for the same Windows user; elsewhere it is
//! a file only its owner can read.

use crate::prelude::*;
use crate::*;

const CREDENTIAL_KEY_ENV: &str = "EMAIL_RS_CREDENTIAL_KEY";
const CREDENTIAL_KEY_FILE: &str = "credential.key";

/// Make sure the embedded server has a credential key. Call before the server
/// thread starts: it sets a process environment variable.
pub(crate) fn ensure_credential_key() -> Result<()> {
    if std::env::var(CREDENTIAL_KEY_ENV).is_ok_and(|key| !key.trim().is_empty()) {
        return Ok(());
    }
    let key = load_or_create_key(&native_config_dir().join(CREDENTIAL_KEY_FILE))?;
    std::env::set_var(CREDENTIAL_KEY_ENV, key);
    Ok(())
}

/// An unreadable key file is an error, never silently replaced: a new key would
/// make every stored password unrecoverable.
pub(crate) fn load_or_create_key(path: &Path) -> Result<String> {
    match std::fs::read(path) {
        Ok(sealed) => {
            let key = unseal(&sealed)
                .with_context(|| format!("read the credential key {}", path.display()))?;
            String::from_utf8(key).context("the credential key file is damaged")
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let key = email_server::credentials::generate_key();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create {}", parent.display()))?;
            }
            write_private_attachment(path, &seal(key.as_bytes())?)?;
            tracing::info!("created the credential key {}", path.display());
            Ok(key)
        }
        Err(err) => Err(err).with_context(|| format!("read {}", path.display())),
    }
}

#[cfg(not(target_os = "windows"))]
fn seal(plain: &[u8]) -> Result<Vec<u8>> {
    Ok(plain.to_vec())
}

#[cfg(not(target_os = "windows"))]
fn unseal(sealed: &[u8]) -> Result<Vec<u8>> {
    Ok(sealed.to_vec())
}

#[cfg(target_os = "windows")]
use dpapi::{seal, unseal};

#[cfg(target_os = "windows")]
mod dpapi {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    fn input_blob(bytes: &[u8]) -> Result<Blob> {
        Ok(Blob {
            len: u32::try_from(bytes.len()).context("credential key data is too large")?,
            data: bytes.as_ptr().cast_mut(),
        })
    }

    /// Copy out and free the buffer a successful DPAPI call allocated.
    fn take(ok: i32, output: Blob) -> Result<Vec<u8>> {
        if ok == 0 {
            return Err(std::io::Error::last_os_error()).context("Windows data protection failed");
        }
        // SAFETY: on success DPAPI returns `len` readable bytes at `data`,
        // allocated with LocalAlloc and owned by the caller.
        unsafe {
            let bytes = std::slice::from_raw_parts(output.data, output.len as usize).to_vec();
            LocalFree(output.data.cast());
            Ok(bytes)
        }
    }

    pub(super) fn seal(plain: &[u8]) -> Result<Vec<u8>> {
        let input = input_blob(plain)?;
        let mut output = Blob {
            len: 0,
            data: null_mut(),
        };
        // SAFETY: both blobs outlive the call; optional pointers are null.
        let ok = unsafe {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        take(ok, output)
    }

    pub(super) fn unseal(sealed: &[u8]) -> Result<Vec<u8>> {
        let input = input_blob(sealed)?;
        let mut output = Blob {
            len: 0,
            data: null_mut(),
        };
        // SAFETY: both blobs outlive the call; optional pointers are null.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        take(ok, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_created_once_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("email-rs").join(CREDENTIAL_KEY_FILE);
        let first = load_or_create_key(&path).unwrap();
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&first)
            .unwrap();
        assert_eq!(raw.len(), 32);
        assert_eq!(load_or_create_key(&path).unwrap(), first);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn key_file_is_sealed_and_damage_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CREDENTIAL_KEY_FILE);
        let key = load_or_create_key(&path).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(key.len()).any(|part| part == key.as_bytes()));
        std::fs::write(&path, b"not a sealed key").unwrap();
        assert!(load_or_create_key(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"not a sealed key");
    }
}
