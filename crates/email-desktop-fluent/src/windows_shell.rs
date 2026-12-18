//! Desktop-shell integration that a windowed (no console) Windows build needs:
//! opening links, running console helpers unseen, reporting a failed start and
//! handing over to a copy that is already running.

use crate::prelude::*;
use crate::*;

/// Open a URL or file with its default program. Not `cmd /C start`: cmd splits
/// the URL at every `&`, which broke OAuth links, and flashes a console.
#[cfg(target_os = "windows")]
pub(crate) fn shell_open(target: &std::ffi::OsStr) -> Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use std::ptr::{null, null_mut};

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            window: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    const SW_SHOWNORMAL: i32 = 1;

    let target: Vec<u16> = target.encode_wide().chain([0]).collect();
    // SAFETY: `target` is NUL-terminated and outlives the call; a null
    // operation means the default verb.
    let code = unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    // Documented: values above 32 mean success.
    if code > 32 {
        Ok(())
    } else {
        Err(anyhow!("Windows could not open it (code {code})"))
    }
}

/// A command for a console helper (curl, PowerShell). The app has no console,
/// so on Windows a plain spawn would pop one up.
pub(crate) fn background_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Tell the user why the app did not start. Windows builds have no console, so
/// without this a failed start looks like nothing happened.
pub(crate) fn show_startup_error(error: &anyhow::Error) {
    if cfg!(target_os = "windows") {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("email-rs could not start")
            .set_description(format!(
                "{error:#}\n\nLog file: {}",
                log_dir().join("email-desktop.log").display()
            ))
            .show();
    }
}

pub(crate) fn address_in_use(bind_addr: &str) -> bool {
    std::net::TcpListener::bind(bind_addr)
        .is_err_and(|err| err.kind() == std::io::ErrorKind::AddrInUse)
}

/// Bring the window of an already running copy to the front.
#[cfg(not(target_os = "windows"))]
pub(crate) fn activate_running_window() -> bool {
    false
}

/// Bring the window of an already running copy to the front.
#[cfg(target_os = "windows")]
pub(crate) fn activate_running_window() -> bool {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowExW(
            parent: *mut c_void,
            after: *mut c_void,
            class: *const u16,
            title: *const u16,
        ) -> *mut c_void;
        fn GetWindowTextW(window: *mut c_void, text: *mut u16, capacity: i32) -> i32;
        fn IsIconic(window: *mut c_void) -> i32;
        fn ShowWindow(window: *mut c_void, command: i32) -> i32;
        fn SetForegroundWindow(window: *mut c_void) -> i32;
    }
    const SW_RESTORE: i32 = 9;

    let class: Vec<u16> = "Zed::Window\0".encode_utf16().collect();
    let mut window = null_mut();
    loop {
        // SAFETY: `class` is NUL-terminated; `window` is null or a handle
        // FindWindowExW returned. A stale handle only makes a call fail.
        unsafe {
            window = FindWindowExW(null_mut(), window, class.as_ptr(), null());
            if window.is_null() {
                return false;
            }
            let mut title = [0_u16; 256];
            let len = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
            // The title may start with an unread count.
            if String::from_utf16_lossy(&title[..len.max(0) as usize]).ends_with(APP_TITLE) {
                if IsIconic(window) != 0 {
                    ShowWindow(window, SW_RESTORE);
                }
                SetForegroundWindow(window);
                return true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_in_use_sees_a_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        assert!(address_in_use(&addr));
        drop(listener);
        assert!(!address_in_use(&addr));
    }
}
