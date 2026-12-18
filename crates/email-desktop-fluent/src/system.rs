use crate::prelude::*;

pub(crate) fn open_url_in_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .context("launch default browser")?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .spawn()
            .context("launch default browser")?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("launch default browser")?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Err(anyhow!(
        "opening a browser is not supported on this platform"
    ))
}

pub(crate) fn open_path_with_system(path: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn()
            .with_context(|| format!("open {}", path.display()))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .with_context(|| format!("open {}", path.display()))?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .with_context(|| format!("open {}", path.display()))?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Err(anyhow!("opening files is not supported on this platform"))
}

/// Drives a future that needs a tokio reactor (reqwest/hyper) to completion
/// on the calling thread. gpui's background executor threads have no tokio
/// context, so awaiting an `EmailClient` call there panics with "there is no
/// reactor running". Must not be called from inside another runtime.
pub(crate) fn block_on_tokio<T>(future: impl std::future::Future<Output = T>) -> Result<T> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("create tokio runtime")?;
    Ok(rt.block_on(future))
}

/// Directory for the desktop log file.
pub(crate) fn log_dir() -> PathBuf {
    if let Ok(path) = std::env::var("EMAIL_RS_LOG_DIR") {
        return PathBuf::from(path);
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("APPDATA"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join("email-rs").join("logs")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join("Library/Logs/email-rs")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let base = std::env::var("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                std::env::var("HOME")
                    .map(|home| PathBuf::from(home).join(".local/state"))
                    .unwrap_or_else(|_| PathBuf::from("."))
            });
        base.join("email-rs").join("logs")
    }
}

#[cfg(test)]
mod block_on_tests {
    use super::*;

    /// Regression for WI-5758: awaiting an EmailClient call on a thread with
    /// no tokio context panicked ("no reactor running"). `block_on_tokio`
    /// must provide the reactor for a real DNS-resolving request.
    #[test]
    fn block_on_tokio_provides_reactor_for_http_client() {
        let handle = std::thread::spawn(|| {
            block_on_tokio(async {
                let client = EmailClient::new("http://email-rs-wi5758.invalid:1").unwrap();
                // Connection fails (invalid TLD) but must not panic.
                client.logout().await.is_err()
            })
        });
        assert!(handle.join().expect("no panic").expect("runtime"));
    }
}
