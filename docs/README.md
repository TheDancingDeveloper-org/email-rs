# Documentation index

## Current documentation

- [User guide](USER_GUIDE.md): installation, account setup and OAuth app registration, shortcuts and triage, settings, backup/restore and troubleshooting for the GPUI desktop app and server.
- [Backup and restore](operations/backup-restore.md): online SQLite backup, verification and restore.
- [Account discovery](account-discovery.md): email-first IMAP/SMTP autodiscovery.

- [Recovery audit and remaining work](recovery-audit-2026-07-10.md) — authoritative implementation status, verification results, and next delivery order.
- [Secure deployment](deployment-security.md) — first-user bootstrap, HTTPS/Caddy, CORS, and backup retention.
- [Application authentication](application-authentication.md) — session model, endpoints, cookie/bearer behavior, and client integration status.
- [Development and reproducible builds](development.md) — system dependencies, pinned FluentGUI dependencies, local overrides, CI commands, and clean-clone verification.
- [macOS build decision and crash reporting](macos-build-decision.md) — why macOS is not built, what it needs, and the opt-in local crash reports.
- [Message identity migration](message-identity-migration.md) — mailbox identity, UIDVALIDITY handling, backup lifecycle, and reconciliation behavior.
- [FluentGUI feature tracker](fluentgui-feature-tracker.md) — native UI parity matrix.
- [FluentGUI shortcuts and context menus](fluentgui-shortcuts-context-menus.md): shortcuts and context menus of the React browser frontend. The desktop app's shortcuts are in the [user guide](USER_GUIDE.md#keyboard-shortcuts).

## Historical records

The FluentGUI phase progress files are archived in [`archive/fluentgui-phases/`](archive/fluentgui-phases/). They, `fluentgui-current-ui-observations.md`, and the original migration plan are milestone snapshots. They intentionally preserve statements that were true when each phase completed, including references to local FluentGUI paths and earlier attachment limitations. Do not use them as current build or deployment instructions.
