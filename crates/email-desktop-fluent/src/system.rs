use crate::prelude::*;
use crate::*;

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

/// Raises a desktop notification through the platform's notifier.
pub(crate) fn show_desktop_notification(notification: &DesktopNotification) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification {:?} with title {:?}",
            notification.body, notification.title
        );
        Command::new("osascript")
            .args(["-e", &script])
            .spawn()
            .context("launch osascript")?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("notify-send")
            .args(["--app-name=email-rs", "--"])
            .arg(&notification.title)
            .arg(&notification.body)
            .spawn()
            .context("launch notify-send")?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Err(anyhow!(
        "desktop notifications are not supported on this platform"
    ))
}
