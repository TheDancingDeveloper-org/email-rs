//! Build identity (version, git sha, CI build number) shown in Settings and
//! logged on startup, so a user can tell which build is running.
//!
//! CI sets `EMAIL_RS_GIT_SHA` and `EMAIL_RS_BUILD_NUMBER` at compile time;
//! local builds report `unknown` / no build number.

pub(crate) fn summary() -> String {
    let sha = option_env!("EMAIL_RS_GIT_SHA")
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown");
    let sha = &sha[..sha.len().min(12)];
    match option_env!("EMAIL_RS_BUILD_NUMBER").filter(|s| !s.is_empty()) {
        Some(build) => format!("{} build {build} ({sha})", env!("CARGO_PKG_VERSION")),
        None => format!("{} ({sha})", env!("CARGO_PKG_VERSION")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn summary_starts_with_the_crate_version() {
        assert!(super::summary().starts_with(env!("CARGO_PKG_VERSION")));
    }
}
