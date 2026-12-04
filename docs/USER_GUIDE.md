# email-rs user guide

This guide is for people who use email-rs day to day. It covers the native
desktop app, `email-desktop-fluent` (built on GPUI with `fluent-gpui`
v4.0.0), and the `email-server` backend it runs on. Operators deploying a
shared server should also read [deployment-security.md](deployment-security.md).

- [1. How email-rs is put together](#1-how-email-rs-is-put-together)
- [2. Install and first launch](#2-install-and-first-launch)
- [3. Add an account](#3-add-an-account)
- [4. Everyday use](#4-everyday-use)
- [5. Settings and preferences](#5-settings-and-preferences)
- [6. Back up and restore](#6-back-up-and-restore)
- [7. Troubleshooting](#7-troubleshooting)

## 1. How email-rs is put together

- **`email-desktop-fluent`**: the native desktop window. It starts an
  `email-server` in-process, so a desktop user needs only this one binary.
- **`email-server`**: the Rust/Axum backend. It syncs mail, calendar and
  contacts into one SQLite database, and serves the HTTP API (and the browser
  UI, if its assets are installed). Run it on its own for headless or
  self-hosted use.

All mail, calendar, contact and rule state lives in one SQLite database.
Attachment bytes are kept in an `attachments/` directory beside it. Account
passwords and OAuth tokens are encrypted with the credential key
(`EMAIL_RS_CREDENTIAL_KEY`).

| Item | Linux | Windows |
|---|---|---|
| Database | `~/.local/share/email-rs/email.db` | `%LOCALAPPDATA%\email-rs\email.db` |
| Attachment store | `attachments/` next to the database | same |
| Desktop preferences | `~/.config/email-rs/fluentgui-settings.conf` (or `$XDG_CONFIG_HOME/email-rs/`) | `%LOCALAPPDATA%\email-rs\fluentgui-settings.conf` |

`DATABASE_URL` overrides the database location, and
`EMAIL_RS_FLUENT_SETTINGS_PATH` overrides the preferences file.

## 2. Install and first launch

### Linux (release tarball)

Tagged releases publish an `x86_64-unknown-linux-gnu` `.tar.gz` holding both
`email-server` and `email-desktop-fluent`, with checksums and SBOMs. Verify
the checksum, unpack, and run:

```bash
./email-desktop-fluent
```

Runtime libraries needed on Debian/Ubuntu: `libxcb1`, `libxkbcommon0` and
`libxkbcommon-x11-0`, plus a working Vulkan or OpenGL driver.

With no display (`$DISPLAY` and `$WAYLAND_DISPLAY` both unset) the binary runs
in server-only mode. Set `EMAIL_RS_HEADLESS=1` to force that on a machine
that has a display.

### Windows (MSI)

The Woodpecker Windows pipeline (`.woodpecker/windows-release.yml`) builds
`email-rs-<version>-installer.msi`, which installs `email-desktop-fluent.exe`,
and attaches it to the release. Run the MSI, or install silently:

```powershell
msiexec /i email-rs-<version>-installer.msi /qn
```

### From source

Requires Rust 1.99 or newer (see `rust-toolchain.toml`). On Debian/Ubuntu:

```bash
sudo apt install pkg-config libssl-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
cargo build --release --locked -p email-desktop-fluent
./target/release/email-desktop-fluent
```

See [development.md](development.md) for the pinned `fluent-gpui` dependency
and local overrides.

### Before the first launch: set a credential key

Provider credentials can't be stored without a credential key. Generate it
once and keep it stable:

```bash
export EMAIL_RS_CREDENTIAL_KEY="$(openssl rand -base64 32)"
```

Store it in a password manager or secrets store. If you lose it, the database
can't decrypt account passwords or tokens, and every account has to be signed
in again. Rotating keys is covered in
[deployment-security.md](deployment-security.md).

On first launch the app creates the database, runs migrations and shows the
sign-in screen. Sign in with the application user. For a new database, set
`EMAIL_RS_BOOTSTRAP_PASSWORD` (12 or more characters; the user name defaults
to `admin`, or set `EMAIL_RS_BOOTSTRAP_USERNAME`) for the first start, then
remove it: the stored password is an Argon2id hash.

## 3. Add an account

Open the account wizard from the sidebar or the command palette (Ctrl+K).

### Email-first autodiscovery

Enter your email address first. email-rs looks up server settings from the
Thunderbird ISPDB, the domain's autoconfig files, RFC 6186 SRV records, and
known Google/Microsoft MX records. Only the domain is sent to these services,
never your full address. The results are suggestions: check them before
saving. If nothing is found, enter the servers by hand. Details:
[account-discovery.md](account-discovery.md).

### IMAP/SMTP: STARTTLS or implicit TLS

For a generic account, set the security mode for each server:

| Mode | Typical port | Behaviour |
|---|---|---|
| Implicit TLS (`ssl`) | IMAP 993, SMTP 465 | TLS from the first byte |
| STARTTLS | IMAP 143, SMTP 587 | Plain connection, upgraded to TLS before login |

email-rs uses exactly the mode that was discovered or that you chose. It
never falls back to an unencrypted login. Use an app password where your
provider requires one.

### Gmail (Google OAuth app)

OAuth accounts need your own OAuth app, registered with the provider and
passed in as `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`.

1. In [Google Cloud Console](https://console.cloud.google.com), create a
   project and enable the **Gmail API**, **Google Calendar API** and
   **People API**.
2. Configure the OAuth consent screen and add yourself as a test user while
   the app is in testing.
3. Under Credentials, create an **OAuth client ID** of type *Web application*.
4. Add the authorised redirect URI
   `http://localhost:8585/api/v1/auth/gmail/callback`. For a remote server,
   use `<EMAIL_RS_PUBLIC_URL>/api/v1/auth/gmail/callback`.
5. email-rs requests these scopes: `openid`, `email`, `profile`,
   `https://mail.google.com/`, `https://www.googleapis.com/auth/calendar`,
   and `https://www.googleapis.com/auth/contacts.readonly`.

### Microsoft 365 / Outlook (Entra app registration)

1. In the [Azure portal](https://portal.azure.com), open **App registrations
   → New registration**. Pick the account types you need (personal and/or
   work accounts).
2. Add a **Web** redirect URI
   `http://localhost:8585/api/v1/auth/microsoft/callback`, or
   `<EMAIL_RS_PUBLIC_URL>/api/v1/auth/microsoft/callback`.
3. Create a client secret and set `MICROSOFT_CLIENT_ID` and
   `MICROSOFT_CLIENT_SECRET`.
4. Add the delegated permissions email-rs requests:
   `https://outlook.office.com/IMAP.AccessAsUser.All`,
   `https://outlook.office.com/SMTP.Send`, Microsoft Graph `User.Read`,
   `Contacts.Read`, and `offline_access`.

Gmail API sync and Microsoft Graph delta sync are opt-in
(`EMAIL_RS_GMAIL_API_SYNC=1`, `EMAIL_RS_MICROSOFT_GRAPH_SYNC=1`). Without
them, OAuth accounts sync over IMAP.

## 4. Everyday use

The window has three panes: the sidebar (accounts, smart folders, folders,
calendar), the message list, and the reading pane. Drag the dividers to
resize them; widths are saved.

### Keyboard shortcuts

Press **Shift+?** in the app for the full list. Defaults:

| Keys | Action |
|---|---|
| Ctrl+K / Cmd+K | Command palette |
| c | Compose |
| r | Reply |
| f | Forward |
| a | Archive |
| s | Star / unstar |
| l | Mark read / unread |
| / | Search (advanced search) |
| v or m | Move to… (in the message list) |
| g i / g t / g d / g a | Go to Inbox / Sent / Drafts / Archive |
| F6 | Cycle focus between panes |
| Ctrl+Shift+L / Ctrl+Shift+D | Light / dark theme |
| Ctrl+Plus / Ctrl+Minus | Increase / decrease density |
| Shift+? | Shortcut help |
| Escape | Close the open popover, search or message |

Single-letter shortcuts don't fire while you are typing in a text field. You
can rebind any shortcut except Move to… in the preferences file (see [Settings](#5-settings-and-preferences)).

### Triage

Archive, delete, move, star and mark read/unread work on the selected message or on a multi-selection. Right-click a message
for its context menu. Folder rows in the sidebar offer **Mark all as read**.
You can also drag messages onto a folder. Actions taken offline are queued
and replayed when the server is reachable again.

### Conversation view

With conversation view on (the default), messages are grouped into threads
and the reading pane shows the whole conversation. Turn it off in Settings
to list single messages.

### Compose and undo send

Compose, reply, reply-all and forward open the compose view. Recipient fields
suggest addresses from your contacts and mail history. After you press Send,
the status bar shows an **Undo** action for the undo window (5 seconds by
default, 1–30 seconds configurable). The message is sent only once that
window has passed.

### Attachments and PDF preview

The reading pane lists attachments with their size. Saving one shows
progress, and a long download can be cancelled. PDFs open in your system PDF
viewer from a private temporary directory; only files that really are PDFs
(checked by their signature) are opened this way. You can also save a whole
message as an `.eml` file.

### Remote images

External images are blocked by default. A banner shows how many were
blocked. Load them once, or always allow a trusted sender, which adds the
sender to the remote-image allowlist.

### Search and rules

Type in the sidebar search box for quick full-text search (SQLite FTS5,
ranked). Use advanced search (`/`) for a condition builder with AND/OR
groups over any message field. Calendar events also appear in results.
Rules (in Settings) apply automatic actions to incoming mail that matches
your conditions.

### Calendar and invitations

Google Calendar is synced and shown in a week view with event details. The
server API handles iCalendar (`text/calendar`) invitations. The desktop app
doesn't yet have accept/decline buttons in the reading pane.

### Contacts

Contacts sync from Google People (Gmail accounts), Microsoft Graph
(Microsoft accounts) and CardDAV, and feed recipient autocomplete.

### Vacation auto-reply

Report spam / not spam, and a per-account Gmail vacation auto-reply (sent by
Gmail server-side), are available through the server API
(`/api/v1/openapi.json`). The desktop app has no controls for them yet.

## 5. Settings and preferences

Open Settings from the sidebar or the command palette. Desktop preferences
are saved to `fluentgui-settings.conf` (see [section 1](#1-how-email-rs-is-put-together)).

| Setting | Default | Notes |
|---|---|---|
| Theme | Dark | Light or dark; also Ctrl+Shift+L / Ctrl+Shift+D |
| Density | Default level | Compact to comfortable; also Ctrl+Plus / Ctrl+Minus |
| Conversation view | On | Group messages into threads |
| Mark-read delay | 0 s (immediately) | 0–30 s; a message opened for less time stays unread |
| Reply-all by default | Off | Make `r` and Reply act as Reply all |
| Undo-send window | 5 s | 1–30 s |
| Remote image allowlist | Empty | Senders whose remote images always load |
| Notifications | On | Desktop notifications for new mail |
| Notify for Inbox only | On | Don't notify for mail filtered into other folders |
| Keyboard shortcuts | Defaults above | No settings screen yet. Add `key.<id>=<keystroke>` lines to the file, for example `key.archive=e`. Ids: `palette`, `theme-light`, `theme-dark`, `density-up`, `density-down`, `reply`, `archive`, `forward`, `compose`, `search`, `star`, `mark-read`, `help`, `cycle-pane`, `go-inbox`, `go-sent`, `go-drafts`, `go-archive`. A binding that conflicts with another is refused. |

**Locale.** Interface strings and date formats follow `EMAIL_RS_LOCALE`, then
`LC_ALL`, `LC_TIME` and `LANG`. For example,
`EMAIL_RS_LOCALE=en-GB email-desktop-fluent` gives day-first dates.

## 6. Back up and restore

Back up all three of these. Each alone is not enough:

1. **The SQLite database**: `email.db`.
2. **The attachment store**: the `attachments/` directory beside it.
3. **The credential key**: `EMAIL_RS_CREDENTIAL_KEY`, plus any previous keys
   still listed in `EMAIL_RS_CREDENTIAL_PREVIOUS_KEYS`. Keep it apart from
   the database backup, but where you can get it back.

The database runs in WAL mode, so don't `cp` it while the app runs. Use the
online backup API:

```bash
umask 077
sqlite3 ~/.local/share/email-rs/email.db ".backup '$HOME/backups/email-$(date +%F).db'"
sqlite3 ~/backups/email-$(date +%F).db "PRAGMA integrity_check;"   # must print: ok
tar -C ~/.local/share/email-rs -czf ~/backups/attachments-$(date +%F).tar.gz attachments
```

Optionally back up `fluentgui-settings.conf` too.

**Restore:** quit the app (or stop the server). Move `email.db` aside and
delete `email.db-wal` and `email.db-shm`. Put the backup in place as
`email.db` and restore the `attachments/` directory. Set the same credential
key, then start the app. Migrations upgrade an older backup. A backup from a
newer release than the binary is not supported. The next sync fetches mail
newer than the backup. Full procedure:
[operations/backup-restore.md](operations/backup-restore.md).

## 7. Troubleshooting

| Symptom | Likely cause and fix |
|---|---|
| `EMAIL_RS_CREDENTIAL_KEY is required ...` | No credential key is set. Set the key you used before. A new key can't open existing credentials. |
| Startup fails: no configured key opens stored credentials | Wrong key. Restore the original key, or list the old one in `EMAIL_RS_CREDENTIAL_PREVIOUS_KEYS` during a rotation. |
| `database integrity check failed` at startup | The database is corrupt. Restore the latest good backup. `EMAIL_RS_ALLOW_CORRUPT_DATABASE=true` is only for exporting data from a damaged file. |
| App starts as a server, with no window | No display was detected, or `EMAIL_RS_HEADLESS=1` is set. |
| Window fails to open on Linux | Install the X11/xkbcommon libraries and a Vulkan or OpenGL driver. |
| OAuth sign-in returns `redirect_uri_mismatch` | The redirect URI in the provider console must match exactly, including the scheme, host, port and `/api/v1/auth/<provider>/callback`. |
| Google says the app is unverified or blocks access | Add your account as a test user on the consent screen, or publish the app. |
| Microsoft accounts can't log in over IMAP/SMTP | Add the `IMAP.AccessAsUser.All` and `SMTP.Send` permissions. The tenant admin may also need to enable authenticated SMTP. |
| Generic account fails with a TLS error | The security mode doesn't match the port. Use implicit TLS with 993/465 and STARTTLS with 143/587. |
| Images don't load | Remote images are blocked by default. Use the banner, or add the sender to the allowlist. |
| Wrong date format or language | Set `EMAIL_RS_LOCALE`. |

For logs, start the app from a terminal. `EMAIL_RS_LOG_FORMAT=json` gives
structured logs. When reporting a bug, include the version, your platform and
the relevant log lines, with addresses and tokens removed.
