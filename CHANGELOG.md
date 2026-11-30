# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.5.0] - 2026-11-30

### Added

- **Update check and one-click updates**: Transfera looks for a new release on GitHub a few
  seconds after startup and then once a day, shows *Update to vX.Y.Z* in the sidebar and a
  dialog with the release notes (*Update now*, *Later*, *Skip this version*). On Windows the
  update is downloaded, verified against the release's `SHA256SUMS` and applied: the installed
  copy runs the new installer in passive mode and restarts, the portable copy swaps
  `transfera.exe` next to its `data` folder and restarts. On macOS and Linux *Download* opens
  the release page. *Settings → Updates* shows the version, turns the automatic check off and
  checks on demand. The check sends no personal data (only a `Transfera/<version>` user agent).

### Changed

- **License**: Transfera is now licensed under the **GNU General Public License v3.0 or later**
  (`LICENSE`). Releases up to and including v0.4.0 remain available under MIT OR Apache-2.0.

## [0.4.0] - 2026-11-30

### Added

- **True portable mode**: the Windows `.zip` and the Linux `.tar.gz` now ship a `portable.txt`
  marker. When it (or a `data` folder) sits next to the executable, Transfera keeps everything —
  sites, trusted host keys, transfer queue, window and UI preferences — in a `data` folder
  created automatically next to it, so the whole folder can be carried on a USB stick. Delete
  the marker to go back to the per-user folders. The installers are unaffected.
- **Encrypted password vault with a master password** for portable copies: site passwords are
  stored in `data/secrets.vault` (Argon2id key derivation, XChaCha20-Poly1305 encryption) instead
  of the OS keychain, so they travel with the folder. Transfera asks to set the master password
  on first launch and to unlock it on later launches (*Later* skips it: passwords are then
  asked when connecting). *Settings → Portable copy* shows the data folder and changes the
  master password.

### Fixed

- Dialogs could open with their bottom part (and buttons) cut off when their first frame was
  measured shorter than the content.

## [0.3.0] - 2026-10-20

### Added

- **Session tabs**: connect to several servers at once, each in its own tab with independent local
  and remote panes. New connections reuse an empty tab or open a new one; *Open in new tab* in a
  site's menu, *Duplicate tab* / *Close other tabs* on a tab, shortcuts **Ctrl+T**, **Ctrl+W**,
  **Ctrl+Tab** / **Ctrl+Shift+Tab**. The transfer queue stays shared across tabs.

## [0.2.0] - 2026-10-20

### Added

- **SCP** protocol: transfers use the classic `scp -t`/`scp -f` protocol over SSH, browsing and
  file management use POSIX shell commands (`ls`, `mkdir`, `mv`, `rm`). Same authentication and
  trust-on-first-use host keys as SFTP (shared `backends::ssh` module).
- **Resumable transfers**: interrupted downloads continue from their `.transfera-part` file (SFTP,
  FTP `REST`, WebDAV/HTTP `Range`, S3 ranged GET, SCP via `tail -c`); interrupted uploads append to
  the partial remote file (SFTP, FTP `APPE`, SCP via `cat >>`). A `.transfera-part.meta`
  fingerprint (remote size + modification time) guarantees a part is only continued if the remote
  file did not change.
- **Configurable automatic retries**: attempts per file (1–20), growing delay between attempts
  (up to one minute) and a *Resume* switch in Settings. The queue shows "Retrying in Ns (2/5)".
- **Transfers survive a restart**: unfinished jobs are journaled to `queue.toml`; on the next
  start a banner offers to resume or discard them.
- Failed transfers can be retried at any time, even while connected elsewhere, and all at once
  (*Retry all failed*).
- **Site groups**: create, rename and delete groups (empty groups are kept), collapsible groups
  with counters, *Move to group* menu, drag a site onto a group, *New site in this group*, group
  picker in the site editor.
- **Import / export of sites** to a portable TOML file, optionally including passwords (with a
  plain-text warning). Importing never overwrites existing sites.
- **System tray**: closing the window can keep Transfera running in the tray (asked the first
  time, configurable) so transfers continue; tray menu with Show, Pause/Resume and Quit.
- **Single instance and links**: `transfera sftp://user@host/path` (also `scp://`, `ftp://`,
  `ftps://`) connects, reusing a matching saved site; a second launch hands the link to the
  running instance. `--hidden` starts in the tray.
- **Default app for links**: the Windows installer and Linux packages register the schemes;
  on Windows *Settings → Links* registers a portable copy too.
- **Installers**: NSIS setup for Windows (per-user, no admin), `.deb` and AppImage for Linux,
  `.dmg` for macOS, built with `cargo-packager` by the release workflow. The Windows executable
  now embeds its icon and version information.
- **Responsive layout**: the sidebar becomes an icon rail on narrow windows, the two panes become
  one pane with a *This computer / Remote* switch, the quick-connect bar wraps onto two lines,
  pane headers hide the filter behind an icon, file columns appear only when they fit, dialogs
  scroll and never exceed the window. The transfer panel can be collapsed. Minimum window size
  is now 720×520.

### Fixed

- After a dropped connection the remote folder could not be opened again, not even with
  *Retry*: *Retry* now reconnects to the site and reopens the same folder, and a listing or file
  operation that fails because the connection died reconnects automatically once.
- Pressing **Enter** did not confirm the *New folder* and *Rename* dialogs.
- File list columns could overflow the pane (and be drawn under the other pane) after the
  window was made smaller.

### Changed

- Quitting no longer cancels running transfers: they are resumed on the next start.
- More errors count as temporary and are retried: FTP 421/425/426/450/451, HTTP 502/503/504,
  S3 500/502/503/504, SFTP "connection lost".
- With `TRANSFERA_CONFIG_DIR` set, the UI state (`ui.ron`) is stored in that folder as well.

## [0.1.0] - 2026-10-16

First public release of Transfera 🎉

### Added

- **Protocols**: FTP, FTPS (explicit `AUTH TLS` and implicit), SFTP (password or private key,
  trust-on-first-use host keys), WebDAV/WebDAV over HTTPS and S3-compatible object storage
  (AWS, MinIO, Backblaze B2, Wasabi, Cloudflare R2…).
- **Dual-pane browser** with breadcrumbs, path editing, filtering, sortable columns, multi-select,
  keyboard shortcuts, context menus and helpful empty states.
- **Transfer queue** with configurable parallelism (1–8), live progress, speed and ETA,
  pause/resume, cancel, automatic retries on network errors, overwrite policies
  (always, if newer, if size differs, skip) and recursive folder transfers.
  Downloads are written to a temporary `.transfera-part` file and renamed when complete.
- **Drag & drop** between panes and from the operating system's file manager.
- **Site manager** with groups, colours and search; passwords stored in the OS keychain.
- **Quick connect** accepting URLs such as `sftp://user@host:2222/var/www`.
- **Modern UI**: custom design system, Inter font, Phosphor icons, light/dark themes that follow
  the OS, toasts and an activity log.
- **Localisation**: English and Italian, auto-detected and switchable at runtime.
- **Tooling**: CI on Windows, macOS and Linux (fmt, clippy, unit tests, embedded FTP/WebDAV
  and S3 integration tests, SFTP tests against an OpenSSH container) and a tag-driven release workflow that
  publishes binaries for Windows, Linux and macOS (Intel + Apple Silicon) with SHA-256 checksums.
- `test_servers` example that serves a demo folder over FTP and WebDAV for local testing.

[Unreleased]: https://github.com/th3f3n1x87/transfera/compare/v0.5.0...HEAD
[0.5.0]: https://github.com/th3f3n1x87/transfera/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/th3f3n1x87/transfera/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/th3f3n1x87/transfera/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/th3f3n1x87/transfera/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/th3f3n1x87/transfera/releases/tag/v0.1.0
