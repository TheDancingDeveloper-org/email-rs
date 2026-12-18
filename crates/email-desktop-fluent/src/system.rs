use crate::prelude::*;
#[cfg(target_os = "windows")]
use crate::shell_open;

pub(crate) fn open_url_in_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        return shell_open(std::ffi::OsStr::new(url)).context("launch default browser");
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
        return shell_open(path.as_os_str()).with_context(|| format!("open {}", path.display()));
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

/// Process-wide multi-thread tokio runtime for every HTTP call the desktop
/// makes. gpui's executor threads (and plain `std::thread`s) carry no tokio
/// context, so reqwest/hyper panic there with "there is no reactor running"
/// unless the future is driven through this runtime.
pub(crate) fn shared_runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("email-desktop-tokio")
            .enable_all()
            .build()
            .expect("create shared tokio runtime")
    })
}

/// Drives a future that needs a tokio reactor (reqwest/hyper) to completion
/// on the calling thread, using the shared runtime. Safe from gpui background
/// executor threads and plain threads. Must not be called from inside another
/// runtime's async context.
pub(crate) fn block_on_tokio<T>(future: impl std::future::Future<Output = T>) -> Result<T> {
    Ok(shared_runtime().handle().block_on(future))
}

/// Whether the embedded server's database already has its user. If it can't be
/// read, assume it does: the sign-in form can still switch to setup.
pub(crate) fn app_user_exists(database_url: &str) -> bool {
    block_on_tokio(email_server::auth::app::app_user_exists(database_url))
        .and_then(|result| result)
        .unwrap_or_else(|err| {
            tracing::warn!("could not check for an existing user: {err:#}");
            true
        })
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

    /// Every `EmailClient::new` call site must be driven by a runtime
    /// (`block_on_tokio` or `rt.block_on`) a few lines above it. A bare
    /// `background_executor().spawn(async { client.x().await })` panics on a
    /// gpui thread (WI-5763: account discovery did).
    #[test]
    fn every_email_client_use_is_driven_by_a_runtime() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".rs")
                || matches!(
                    name.as_str(),
                    "tests.rs" | "gui_tests.rs" | "sync_events.rs" | "system.rs"
                )
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                if line.contains("EmailClient::new") || line.contains("EmailClient::with_http") {
                    let from = i.saturating_sub(6);
                    if !lines[from..=i].iter().any(|l| l.contains("block_on")) {
                        offenders.push(format!("{name}:{}", i + 1));
                    }
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "EmailClient used without a runtime: {offenders:?}"
        );
    }
}
