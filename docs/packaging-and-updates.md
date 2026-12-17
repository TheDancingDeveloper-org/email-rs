# Packaging, code signing and update checks

This covers the Linux packages, Windows code signing, the signed update
manifest and the in-app update check (GitHub #88).

## Linux packages

`desktop-binaries` in `.github/workflows/release.yml` (and the dry run in
`release-dry-run.yml`) builds `email-desktop-fluent` on the
`[self-hosted, rust-heavy]` pool and then runs:

| Script | Output |
| --- | --- |
| `scripts/package-linux-deb.sh <bin> <version> <out> [arch]` | `email-desktop-fluent_<version>_amd64.deb` |
| `scripts/package-linux-appimage.sh <bin> <version> <out> [arch]` | `email-desktop-fluent-<version>-x86_64.AppImage`, or `…AppDir.tar.gz` when no `appimagetool` is available |

Both scripts stage `packaging/linux/email-desktop-fluent.desktop` and
`email-desktop-fluent.svg`. They never install anything on the shared
runners. No `apt-get` or `dpkg` is used:

- The `.deb` is assembled with `ar`, `tar` and `gzip` (`debian-binary`,
  `control.tar.gz`, `data.tar.gz`, in that order). The tar members are owned
  by root, sorted and dated `SOURCE_DATE_EPOCH`.
- The AppImage needs `appimagetool`. CI downloads a pinned copy into
  `$RUNNER_TEMP` only when the repository variables `APPIMAGETOOL_URL` and
  `APPIMAGETOOL_SHA256` are set. The digest is checked before use, and the tool
  runs with `--appimage-extract-and-run`, so no FUSE is needed. When the
  variables are not set, an AppDir tarball (`AppRun`, desktop entry and icon)
  ships in its place.

Both scripts are `shellcheck`-clean with no disables.

## Code signing

### Windows

Windows signing has two entry points: the Windows leg of `desktop-binaries` in
`release.yml` (it only runs on a Windows runner) and the `build-msi` step of
`.woodpecker/windows-release.yml`, which signs the `.exe` and then the MSI.
Each tries these in order:

1. **Azure Trusted Signing**, when `AZURE_CLIENT_SECRET` and
   `TRUSTED_SIGNING_ACCOUNT` are set. It also uses `AZURE_TENANT_ID`,
   `AZURE_CLIENT_ID`, `TRUSTED_SIGNING_ENDPOINT` and `TRUSTED_SIGNING_PROFILE`,
   and needs the `Azure.CodeSigning.Dlib.dll` dlib on the signing host.
2. **A PFX certificate with `signtool`**, when `WINDOWS_SIGNING_PFX_BASE64` is
   set (with `WINDOWS_SIGNING_PFX_PASSWORD`). The PFX is written to a temporary
   file and deleted after use.
3. **No signing secrets:** the build continues unsigned and logs a notice.
   With `REQUIRE_CODE_SIGNING=true`, it fails instead.

Every signature is timestamped (`/tr http://timestamp.acs.microsoft.com`) and
checked with `signtool verify /pa`.

Where the settings live:

- **GitHub:** the Azure client ID, tenant ID and secret, and the PFX and its
  password, are repository **secrets**. `TRUSTED_SIGNING_*` and
  `REQUIRE_CODE_SIGNING` are repository **variables**.
- **Woodpecker:** these are environment variables on the Windows agent host
  (local backend). They are not set with `from_secret`, because a missing
  Woodpecker secret would fail every unsigned build.

### Checksums and Sigstore

`attach-binaries` writes one `SHA256SUMS` covering every release asset,
including the `.deb`, the AppImage and `update-manifest.json`. It then signs
`SHA256SUMS` and `update-manifest.json` with keyless cosign (GitHub OIDC),
which produces `<file>.sigstore.json` bundles. To verify one:

```sh
cosign verify-blob --bundle SHA256SUMS.sigstore.json \
  --certificate-identity-regexp '(?i)^https://github\.com/TheDancingDeveloper-org/email-rs/\.github/workflows/release\.yml@refs/tags/v' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing
```

## Update manifest contract

`scripts/generate-update-manifest.sh <asset-dir> <tag> <owner/repo>` writes
`update-manifest.json` and an `update-manifest.json.sha256` sidecar. Schema 1:

```json
{
  "schema": 1,
  "version": "0.9.0",
  "tag": "v0.9.0",
  "release_url": "https://github.com/<owner>/<repo>/releases/tag/v0.9.0",
  "signature_bundle": "update-manifest.json.sigstore.json",
  "assets": [
    {"name": "email-desktop-fluent_0.9.0_amd64.deb",
     "url": "https://github.com/<owner>/<repo>/releases/download/v0.9.0/email-desktop-fluent_0.9.0_amd64.deb",
     "sha256": "<64 hex>"}
  ]
}
```

Rules the client enforces:

- `schema` must be `1`. `version` and `tag` must be valid semver and must agree.
- Every URL must be `https://`. Plain `http://` is accepted only for
  `localhost`, `127.0.0.1` and `::1`, for testing.
- `signature_bundle` must be present and non-empty, or the manifest is
  treated as unsigned and rejected.
- Each asset has a 64-digit hex `sha256`. `assets` cannot be empty.
- Duplicate JSON keys, trailing data and nesting deeper than 32 levels are
  rejected.

## In-app update check

`crates/email-desktop-fluent/src/update_check.rs`

- **Opt-in and explicit.** The check runs only from the command palette entry
  **Check for updates**. Nothing checks at startup or in the background.
  `EMAIL_RS_UPDATE_CHECK=off` (also `0`, `false`, `no` or `disabled`) turns the
  action off, and `EMAIL_RS_UPDATE_URL` points it at another manifest.
- **Steps:** fetch the manifest and its `.sha256` sidecar with `curl`
  (`--proto =https`, 1 MiB cap, 20 s timeout). Check the SHA-256, parse and
  validate the manifest, then fetch the cosign bundle. If `cosign` is on
  `PATH`, verify the bundle against the release workflow's identity. Finally,
  compare versions.
- **Result:** "up to date", or "X.Y.Z is available" with the release link.
  When cosign could not run, the result says that only the digest was
  verified. A manifest offering an older version than the one running is
  reported as a refused downgrade, not as "up to date".
- **Where it shows:** a desktop notification. A failure also goes to
  `last_error` in the status bar.
- **Limit:** the sidecar digest protects against corruption, but it comes
  from the same origin as the manifest. Authenticity rests on the cosign
  bundle, which the app can verify only when `cosign` is installed. Embedding
  a Sigstore verifier would need new crate dependencies; that is a follow-up.

Tests: `cargo test -p email-desktop-fluent update_check`.
