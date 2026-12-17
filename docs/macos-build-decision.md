# macOS build decision and crash reporting

## Decision

macOS is **not** a supported or built target today. Release artifacts are
Linux (`x86_64`/`aarch64`-gnu) and Windows (`x86_64-pc-windows-gnu`, `.zip`).
The release matrix keeps an `aarch64-apple-darwin` entry, but the job skips it
and uploads nothing, because the estate's `rust-heavy` runner pool has no macOS
runner.

## Current posture

- Linux and Windows `email-server` archives are built on self-hosted
  `rust-heavy` runners; cross targets link with `cargo-zigbuild`.
- Apple targets cannot be cross-built from Linux here: the desktop app links
  Apple system frameworks (GPUI/Metal), and signing/notarization needs macOS.
- The code stays portable (`cfg(target_os = "macos")` paths exist, for example
  the crash directory), but nothing verifies a macOS build in CI.

## What adding macOS requires

1. A macOS runner (self-hosted Apple hardware or a hosted `macos-*` runner)
   added to the pool, with a label the release matrix can target.
2. An Apple Developer ID certificate and notarization credentials in the
   secrets store (never in version control), plus `codesign`/`notarytool` steps.
3. A `.app`/`.dmg` packaging step and a CI job building the desktop crate on
   macOS (the skip in `release.yml` is removed once the runner exists).
4. Operator approval for the added cost and the signing identity.

Until then, macOS users can build from source with
`cargo build -p email-desktop-fluent --release`, unsupported.

## Opt-in crash reporting

Crash reporting is local-first and **off by default**.

- Enable it in Settings > Crash reports. When on, a panic hook writes a
  redacted text report (version, OS, thread, location, message, backtrace) to
  the local crash directory.
- Directory: `XDG_DATA_HOME/email-rs/crashes` (Linux, default
  `~/.local/share`), `%LOCALAPPDATA%\email-rs\crashes` (Windows),
  `~/Library/Application Support/email-rs/crashes` (macOS); override with
  `EMAIL_RS_CRASH_DIR`. The newest 20 reports are kept.
- Nothing is uploaded and no third-party telemetry is used. Tokens, passwords,
  bearer values, cookies and long secret-looking strings are masked before
  writing. To share a report, attach the file yourself after reviewing it.
- Settings shows the report count and the latest report, and a button clears
  all reports.
