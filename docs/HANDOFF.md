# Transfera — Handoff

> Snapshot of the project at **v0.1.0** (2026-10-16). Read this first if you are picking the
> project up: it tells you what works, how to work on it, what is missing and where the traps are.

## 1. What Transfera is

A cross-platform (Windows / macOS / Linux) desktop file-transfer client written in Rust with an
egui interface. It speaks **SFTP, SCP, FTP, FTPS, WebDAV and S3** through a single `RemoteFs`
abstraction and focuses on a modern, polished UI (explicit product goal: *not* FileZilla-like).

- Repository: <https://github.com/th3f3n1x87/transfera> (private at the time of writing)
- License: GPL-3.0-or-later (MIT OR Apache-2.0 up to v0.4.0)
- UI languages: English, Italian · Docs: English

## 2. Status by feature

| Area | Status | Notes |
| --- | --- | --- |
| Local browsing | ✅ Done | Native paths, Windows drive letters via path editor. |
| FTP | ✅ Done, tested in CI | Passive (+NAT workaround) / active, MLSD + LIST (Unix & DOS) parsing. |
| FTPS | ✅ Done | Explicit and implicit; *accept invalid certs* per site. Not covered by automated tests (no TLS test server) — manual test recommended. |
| SFTP | ✅ Done, tested in CI (container) | Password & private key (+passphrase). TOFU host keys. Resume both ways. |
| SCP | ✅ Done, tested in CI (container) | SCP protocol for transfers, shell commands for browsing; needs a shell account. Resume via `tail -c` / `cat >>`. |
| WebDAV | ✅ Done, tested in CI | Basic auth only. |
| S3 | ✅ Done, tested in CI (embedded s3s-fs) | Custom endpoints, path style, prefix folders. Folder rename unsupported. |
| Transfer queue | ✅ Done, tested | Parallel workers, progress/ETA, pause, cancel, recursive folders, overwrite policies, `.transfera-part` downloads. |
| Retries & resume | ✅ Done, tested | Configurable attempts/delay; resume downloads on every protocol, uploads on SFTP/FTP/SCP/local; journal (`queue.toml`) resumes after restart; retry failed jobs anytime. Verified manually with a server restart mid-download (1 GB, SHA-256 identical). |
| Site manager | ✅ Done | TOML + OS keychain. Colours, duplicate, delete. |
| Groups | ✅ Done | Create/rename/delete (empty groups persist), collapse, drag & drop, move-to menu. |
| Import / export | ✅ Done, tested | Portable TOML, optional plain-text passwords, merge never overwrites. |
| Tray & single instance | ✅ Done (Windows verified) | Close to tray (asked once), tray menu, `--hidden`, link forwarding to the running instance. Linux tray via KSNI: compiled, not tried on a desktop. |
| Link handlers | ✅ Windows/Linux | Installer/.deb register `sftp/scp/ftp/ftps`; Settings button on Windows. **Not on macOS** (see limitations). |
| Quick connect | ✅ Done | URL parsing incl. IPv6, S3 bucket URLs. |
| Drag & drop | ✅ Done | Pane↔pane and OS→remote pane. Remote→OS (drag out) not possible in egui. |
| UI / design system | ✅ Done | Light/dark/system theme, Inter + Phosphor, toasts, modals, empty states. Responsive down to 720×520 (rail sidebar, single-pane switch, wrapped connect bar, scrollable dialogs, collapsible queue). |
| i18n | ✅ EN + IT | `rust-i18n`, runtime switch, OS detection. |
| CI | ✅ | fmt, clippy `-D warnings`, release-profile check, tests on 3 OSes, SFTP container job. |
| Release pipeline | ✅ | Tag `v*` → 4 targets, SHA256SUMS, notes from CHANGELOG. |
| Code signing / notarisation | ❌ Not done | See backlog. |
| Installers | ✅ Configured | `cargo-packager`: NSIS (built and inspected locally), deb (built in a Linux container), AppImage and dmg (CI only, not run yet). |

## 3. Getting productive

```sh
# build & run
cargo run -p transfera-app

# local FTP (2121) + WebDAV (4918) servers with demo data
cargo run -p transfera-core --example test_servers

# what CI runs
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Useful env vars: `TRANSFERA_CONFIG_DIR` (isolated config), `TRANSFERA_DEBUG_UI=1` (debug builds
only: outline interactive widgets), `RUST_LOG=debug`, `TRANSFERA_TEST_SFTP` / `TRANSFERA_TEST_S3` (enable
container tests, format in `CONTRIBUTING.md`).

### Windows development machine notes

- Requires **Visual Studio 2022 C++ Build Tools** (installed with
  `winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`).
- **Run cargo from PowerShell/cmd, not Git Bash**: Git Bash's `/usr/bin/link` shadows MSVC's
  `link.exe` and linking fails with `link: extra operand`.

## 4. Code map

| Path | Responsibility |
| --- | --- |
| `crates/transfera-core/src/vfs.rs` | `RemoteFs` trait, `Entry`, recursive helpers |
| `crates/transfera-core/src/backends/*.rs` | One file per protocol + `connect()` factory, shared rustls config (`tls.rs`) |
| `crates/transfera-core/src/transfer.rs` | Queue, workers, progress/cancel wrapper, overwrite policy |
| `crates/transfera-core/src/site.rs` | `Site`, `Protocol`, URL parsing, `SiteStore` |
| `crates/transfera-core/src/{secrets,known_hosts,config,path,error}.rs` | Keychain, TOFU store, config dir, POSIX paths, error type |
| `crates/transfera-core/tests/` | Conformance suite + embedded servers + env-gated SFTP/S3 |
| `crates/transfera-core/examples/test_servers.rs` | Local demo servers |
| `crates/transfera-app/src/app.rs` | App state, event handling, layout |
| `crates/transfera-app/src/bridge.rs` | Tokio runtime ↔ UI channel |
| `crates/transfera-app/src/theme.rs` | Palette, fonts, custom widgets (+ synthetic click tests) |
| `crates/transfera-app/src/ui/*.rs` | Sidebar, connect bar, file pane, transfers panel, dialogs, toasts |
| `crates/transfera-app/locales/{en,it}.yml` | Translations (keep in sync!) |
| `.github/workflows/{ci,release}.yml` | CI and release automation |
| `packaging/` | macOS `Info.plist`, Linux `.desktop` |

Architecture details: [ARCHITECTURE.md](ARCHITECTURE.md).

## 5. Known limitations (honest list)

1. **FTPS** has no automated test (needs a TLS-enabled test server; libunftp supports FTPS and
   could be wired in with a self-signed cert).
2. **Overwrite "ask"** mode is not implemented — policies are global, chosen in Settings.
3. **Upload resume** is not available on WebDAV and S3 (they restart the file); S3 multipart
   resume would need upload-id bookkeeping.
4. **Restored/retried jobs of sites without a stored password** only work while that site is
   connected (the password is taken from the open session) — otherwise they fail with an auth
   error and can be retried after connecting.
5. **Parallelism** change requires an app restart (workers are spawned once).
6. **SFTP**: no ssh-agent, no keyboard-interactive/2FA, no host-key management UI (edit
   `known_hosts` manually).
7. **WebDAV**: Basic auth only (no Digest/NTLM/OAuth).
8. **S3**: bucket must be specified (no bucket picker); renaming folders unsupported; very large
   folder listings are fetched fully (paginated by rust-s3) before display.
9. **Saved site without stored password** has no password prompt — user must use the editor's
   *Save & connect* (see backlog #1).
10. **Linux keychain** requires a running Secret Service; otherwise saving a password shows an
    error toast and nothing is stored.
11. **Binaries are unsigned** → SmartScreen / Gatekeeper warnings.
12. The bundled Inter font is the Latin subset; other scripts fall back to egui's default fonts.
13. GUI testing is limited to logic/state tests and synthetic egui click tests; there are no
    screenshot/regression tests (consider `egui_kittest`).
14. Desktop automation note: synthetic OS clicks that *teleport* the cursor and click instantly may
    be ignored by custom icon buttons on Windows; real mouse use (hover then click) works. If you
    automate UI tests, hover ~250 ms before clicking.
15. **macOS links**: macOS delivers `sftp://` links as Apple Events, which winit/eframe 0.36 do
    not expose, so the schemes are deliberately not registered there (the release job strips the
    table). Implementing it needs an `NSAppleEventManager` handler (objc2).
16. **SCP** requires a POSIX shell on the server (`sh`, `ls`, `mkdir`, `mv`, `rm`, `tail`, `cat`);
    Windows OpenSSH servers (cmd.exe shell) are not supported — use SFTP there.
17. The Linux tray uses the StatusNotifierItem D-Bus protocol: plain GNOME needs the AppIndicator
    extension. Without a tray host the window can still be brought back by launching Transfera
    again (single-instance forwarding).

## 6. Prioritised backlog

| # | Item | Why / hint |
| --- | --- | --- |
| 1 | Password prompt modal when a saved site has no stored secret | UX gap (#9). Add `Dialog::Password { site }` in `ui/dialogs.rs`, trigger from `TransferaApp::connect`. |
| 2 | "Ask on conflict" dialog | Resume is done; the per-file overwrite question is still missing. |
| 3 | FTPS integration test with libunftp + self-signed cert | Close the only untested protocol path. |
| 4 | Code signing (Windows Authenticode) & macOS notarisation, DMG/MSI/AppImage | Removes OS warnings; `cargo-packager` or `cargo-dist` are good candidates. |
| 5 | SSH agent + keyboard-interactive auth; host-key manager UI | Common enterprise needs. |
| 6 | Folder synchronisation / compare view | Builds on `IfDifferentSize`/`IfNewer` policies. |
| 7 | Multiple remote tabs / sessions | Today: one remote connection at a time. |
| 8 | Bookmarks per site, remote file editing (open with local editor & re-upload) | Classic power features. |
| 9 | More protocols: Azure Blob, Google Drive, Dropbox (OpenDAL could help) | Implement `RemoteFs` + conformance suite. SCP is done. |
| 13 | macOS link handling | Apple Event handler, then re-enable the deep-link table for macOS. |
| 14 | S3 multipart upload resume, WebDAV chunked upload resume (Nextcloud) | Protocol-specific bookkeeping. |
| 10 | Live concurrency change, bandwidth limiting | Engine: semaphore + token bucket in `ProgressIo`. |
| 11 | More languages (DE/FR/ES) | Copy `en.yml`. |
| 12 | Screenshot regression tests (`egui_kittest`) | Protect the visual design. |

## 7. Gotchas & decisions

- **egui 0.36 is pinned** (not 0.37) because `egui-phosphor 0.14` depends on egui 0.36. Upgrade
  them together; egui 0.36 introduced `App::ui(&mut self, ui, frame)` and unified
  `egui::Panel::{left,right,top,bottom}` — older examples on the web won't compile.
- **Toasts are custom** (`ui/toasts.rs`) instead of `egui-notify` for the same version reason and
  for design control.
- **MSRV 1.95** is dictated by egui/eframe 0.36; the code uses edition 2024 let-chains.
- **suppaftp 12** defaults to ASCII transfers — `FtpFs::connect` switches to binary (`TYPE I`);
  don't remove it or binaries get corrupted. Implicit FTPS needs the `deprecated` feature.
- **quick-xml 0.42** is `&str`-based and emits entity references (`&amp;`) as separate
  `Event::GeneralRef` events — the WebDAV parser accumulates text per element for that reason.
- **keyring 4** keeps the old API under its default `v1` feature (`keyring::Entry`).
- **rust-s3 0.38** pulls in reqwest 0.12 while WebDAV uses reqwest 0.13 — two versions in the tree
  (binary size). Acceptable for now; revisit when rust-s3 updates.
- **TLS stack**: rustls with **aws-lc-rs** everywhere (no OpenSSL). aws-lc builds fine on all CI
  runners; if a target ever fails, switching suppaftp/tokio-rustls/russh to `ring` is the fallback.
- **WebDAV upload** streams via an mpsc channel because reqwest bodies must be `'static` while the
  `RemoteFs::upload` source is borrowed.
- **Directory jobs** are expanded by workers into per-file jobs (`JobInfo::parent` links them). The
  UI hides finished folder jobs from the *Completed* tab.
- **Idle refresh**: when the queue becomes idle, both panes are re-listed so new files appear.
- **`logic()` vs `ui()`**: all event draining lives in `App::logic`, which eframe also calls while
  the window is hidden. Anything decided inside `ui()` that needs `logic` (hide/quit from a
  dialog) must `request_repaint()`, otherwise it waits for the next input event.
- **egui_extras tables keep the width of resizable columns** across window resizes: the name
  column is `resizable(false)` so it absorbs the remaining space and the table never overflows.
- **`Response::lost_focus()` is evaluated lazily**: read it (Enter-to-confirm) *before* calling
  `request_focus()` again, or Enter never confirms (this was a bug in the v0.1.0 dialogs).
- **Resume fingerprint**: compare remote size + mtime with the values stored in
  `.transfera-part.meta`, never remote mtime against the local file time (FTP LIST times are in
  the server's time zone).
- **SCP listing** uses `ls -lAL --time-style=+%s` and falls back to plain `ls -l` (the GNU flag
  is remembered per connection). Everything runs through `sh -c` so the user's login shell
  (fish, csh…) does not matter.
- **Single instance** uses a localhost socket + token in `instance.lock`; a stale file is simply
  replaced. With `TRANSFERA_CONFIG_DIR` set, eframe's UI state goes to `ui.ron` in that folder
  (handy for isolated test runs).
- **Windows registry** writes are per-user (`HKCU\Software\Classes`); Windows still requires the
  user to confirm the default app in Settings when another app owns the scheme.
- Settings are persisted through eframe storage (`Settings` struct, key `transfera.settings`);
  sites/known_hosts/passwords are **not** in eframe storage.

## 8. Release & CI facts

- CI: `.github/workflows/ci.yml` — jobs `fmt`, `clippy`, `test` (ubuntu/windows/macos),
  `integration` (Docker: `atmoz/sftp`). MinIO images are no longer published on Docker Hub, which is why S3 uses the embedded `s3s-fs` server.
- Release: push tag `vX.Y.Z` matching `Cargo.toml` → `.github/workflows/release.yml`.
  Procedure in [RELEASING.md](RELEASING.md).
- Dependabot: weekly updates for Cargo (egui family grouped) and GitHub Actions.

## 9. Verification log for v0.1.0

| Check | Result |
| --- | --- |
| Local (Windows 11): `fmt`, `clippy -D warnings`, `cargo test --workspace` | ✅ 43 tests (13 app, 19 core unit, 11 integration) |
| CI run on `main` (Linux, macOS, Windows + SFTP container) | ✅ all jobs green |
| SFTP conformance against real OpenSSH (`atmoz/sftp`), incl. unknown-host-key flow | ✅ |
| Release workflow for tag `v0.1.0` | ✅ 4 archives + `SHA256SUMS` published |
| Downloaded Windows zip: checksum verified, app launches | ✅ |
| Manual GUI session (Windows): quick connect, saved site, upload/download, folder drag & drop, 1.4 GB upload with progress, rename/delete dialogs, IT/EN switch, light/dark theme | ✅ |
| macOS / Linux binaries | Built and packaged in CI; **not manually launched** — please smoke-test on real machines. |
| FTPS against a real server | **Not verified** (no automated or manual test yet). |

Release page: <https://github.com/th3f3n1x87/transfera/releases/tag/v0.1.0>

## 9b. Verification log for v0.2.0 (resume / SCP / tray, 2026-10-20)

| Check | Result |
| --- | --- |
| Windows 11: `fmt`, `clippy -D warnings`, `cargo test --workspace` | ✅ 19 app + 32 core unit + 12 integration tests |
| SFTP + SCP conformance (incl. resume) against `linuxserver/openssh-server` in Docker | ✅ |
| FTP, WebDAV, S3 (embedded) conformance incl. ranged download / append upload | ✅ |
| GUI: 1 GB SFTP download, server restarted mid-transfer → retry 2/5 → "resuming from 673 MB" → SHA-256 identical | ✅ |
| GUI: app killed mid-download → banner "1 transfer interrupted" → Resume → continued from 643 MB, SHA-256 identical | ✅ |
| GUI: remote folder after server restart → refresh/Retry reconnects and lists the same folder | ✅ |
| GUI: groups (create/rename via Enter/context menu), import/export through native dialogs | ✅ |
| GUI: close → "keep running in tray?" → hidden; second launch with `scp://` link → forwarded, window shown, connected to the saved SCP site | ✅ |
| GUI: layouts at 1320×840, 1000×700, 900×640, 720×520 (connected and disconnected) | ✅ no overlapping controls |
| NSIS installer built locally; generated script registers the four URL schemes | ✅ (not installed on the dev machine) |
| Linux (Docker, Debian bookworm): fmt, clippy, 63 tests, `.deb` (deps, icons, `x-scheme-handler` MIME types) | ✅ |
| macOS build, AppImage, dmg | ⏳ CI only |

## 9c. Verification log for v0.4.0 (portable mode + master-password vault, 2026-11-30)

| Check | Result |
| --- | --- |
| Windows 11, Rust 1.100: `fmt`, `clippy -D warnings`, `cargo test --workspace` | ✅ 19 app + 36 core unit (3 vault, 1 portable detection) + 12 integration tests |
| Portable copy (`transfera.exe` + `portable.txt`): `data/` created on first launch, *Set a master password* dialog shown | ✅ |
| Dialog clipping (buttons cut off when a modal is open from the first frame) | ✅ fixed and re-checked |
| Typing in the vault dialogs / unlock on second launch | ⏳ not driven end-to-end (posted input does not reach winit); covered by the vault unit tests — please try it by hand |
| NSIS installer 0.4.0 built locally, installed silently (`/S`): per-user in `%LOCALAPPDATA%\Transfera`, Start-menu entry, uninstaller, `sftp/scp/ftp/ftps` handlers | ✅ |
| Installed copy: uses `%APPDATA%\transfera` + keychain, no vault prompt, no `data/` next to the exe | ✅ |
| egui 0.37 (Dependabot #6) | ⏸ held back: `egui-phosphor` 0.14 still requires egui 0.36 |

Portable-mode facts: `config::location()` → `Env` (`TRANSFERA_CONFIG_DIR`) > `Portable`
(`portable.txt` or `data/` next to the exe) > `User`. With `Portable`, `secrets` uses
`vault::Vault` (`data/secrets.vault`: Argon2id 64 MiB/t=3 → XChaCha20-Poly1305, header as AAD)
instead of `keyring`. A password saved while the vault is locked is kept in memory
(`pending_secret`) and written once the user creates/unlocks the vault.

## 9d. Update check (v0.5.0, 2026-11-30)

- `crates/transfera-app/src/updater.rs`: `latest()` reads
  `api.github.com/repos/th3f3n1x87/Transfera/releases/latest` anonymously (the repo is public
  since 2026-11-30), `download()` streams the asset and checks it against `SHA256SUMS`,
  `apply()` runs `…-setup.exe /P /R /NS` (passive, restart, no new shortcuts; the NSIS template
  kills the running app in passive/silent mode) or, for portable copies, renames
  `transfera.exe` → `transfera.exe.old`, writes the new exe and starts it with
  `--after-update <pid>` (it waits for the old process, then deletes `.old`).
- Debug builds and non-Windows targets are `InstallKind::Manual` (link to the release page).
- Verified: live test against v0.4.0 (`cargo test -p transfera-app -- --ignored live_release`):
  download, SHA-256 check, tampered file rejected, exe extracted. A v0.3.9 build found v0.4.0,
  showed the sidebar badge and the dialog. Portable copy: *Update now* from v0.3.9 swapped the
  exe and restarted as v0.4.0 (checked by hand by the owner). Installer path (`/P /R /NS`) not
  yet exercised end to end: check it with the first update from v0.5.0.

## 10. Contacts / ownership

- Owner: `th3f3n1x87` (GitHub).
- Initial implementation: pair-programmed with Claude (Anthropic), October 2026.
