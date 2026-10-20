# Architecture

Transfera is a Cargo workspace with two crates:

```
┌──────────────────────────── transfera-app (binary "transfera") ───────────────────────────┐
│  eframe/egui UI thread                                                                   │
│  ┌────────┐ ┌────────────┐ ┌───────────┐ ┌─────────────┐ ┌─────────┐ ┌──────────────┐     │
│  │Sidebar │ │ConnectBar  │ │Pane×2     │ │TransfersPanel│ │Dialogs  │ │Toasts        │     │
│  └───┬────┘ └─────┬──────┘ └────┬──────┘ └──────┬──────┘ └────┬────┘ └──────────────┘     │
│      └──── actions (enums) ─────┴───────► TransferaApp (app.rs) ◄── AppEvent ──┐          │
│                                              │ spawn futures                    │          │
│                                       Bridge (bridge.rs): Tokio runtime ────────┘          │
└──────────────────────────────────────────────┼────────────────────────────────────────────┘
                                               ▼
┌──────────────────────────────────── transfera-core (library) ─────────────────────────────┐
│  backends::connect(&Site) ──► Arc<dyn RemoteFs>                                           │
│  local · ftp/ftps (suppaftp) · sftp + scp (russh, shared ssh.rs) · webdav · s3 (rust-s3)  │
│  transfer::TransferManager ── N workers ── retries/resume ── journal ── TransferEvent      │
│  site::SiteStore (TOML) · secrets (OS keychain) · known_hosts (TOFU) · path · vfs helpers │
└───────────────────────────────────────────────────────────────────────────────────────────┘
```

## transfera-core

### `RemoteFs` (vfs.rs)

The single abstraction every protocol implements. All methods take `&self`; stateful protocols
serialise internally (FTP keeps its control connection behind a `tokio::sync::Mutex`).

| Method | Notes |
| --- | --- |
| `home`, `list`, `stat` | `list` never returns `.`/`..`. Entries carry name, full path, kind, size, mtime, Unix permissions. |
| `mkdir`, `remove_file`, `remove_dir`, `rename` | `remove_dir` only removes empty folders; use `vfs::remove_recursive`. |
| `download(path, sink)` / `upload(path, source, size)` | Streaming through `AsyncWrite`/`AsyncRead`; nothing is buffered in memory. |
| `download_from(path, offset, sink)` / `upload_from(path, offset, source, size)` | Resume support, advertised by `can_resume_download` / `can_resume_upload`. Default implementations only accept offset 0. |
| `join`, `parent` | Path syntax hooks: POSIX for remote backends, native for `LocalFs`. |

Helpers: `mkdir_all`, `remove_recursive` (iterative post-order, no recursion in async),
`sort_entries`.

### Backends

| Backend | Crate(s) | Highlights |
| --- | --- | --- |
| `local` | `tokio::fs` | Native paths, drive roots on Windows. |
| `ftp` | `suppaftp` (tokio + rustls/aws-lc) | Explicit/implicit TLS, passive (with NAT workaround) or active, binary mode, MLSD with LIST fallback (Unix and DOS formats). |
| `ssh` | `russh` | Shared by SFTP and SCP: handshake, host-key check in `ClientHandler::check_server_key` using `KnownHosts`, password or private-key authentication. |
| `sftp` | `russh-sftp` | Keepalive, symlinked folders resolved, resume by seeking the remote file. |
| `scp` | `russh` exec channels | One SSH session, one `sh -c` exec channel per operation. Transfers speak the SCP protocol (`scp -f` / `scp -t`, `C<mode> <size> <name>` records with `\0` acks); resume uses `tail -c +N` / `cat >>`. Listing parses `ls -lAL --time-style=+%s` (GNU) and falls back to classic `ls -l` dates (BSD, BusyBox). |
| `webdav` | `reqwest`, `quick-xml` | PROPFIND/MKCOL/MOVE/DELETE/GET/PUT, Basic auth, streaming PUT through a channel so the borrowed source can feed a `'static` body. |
| `s3` | `rust-s3` | Custom endpoints, path-style addressing, prefixes as folders, `prefix/` marker objects for empty folders, multipart streaming upload. |

`backends::connect` validates the `Site`, picks the backend and returns `Arc<dyn RemoteFs>`.
Errors are normalised into `transfera_core::Error` (`Connection`, `Auth`, `NotFound`,
`UnknownHostKey { fingerprint, key }`, `HostKeyMismatch`, `Cancelled`, …).
`Error::is_transient()` (`Connection` and `Io`) drives automatic retries; backends map
temporary server answers (FTP 421/425/426/450/451, HTTP 502/503/504, S3 5xx, SFTP connection
lost) to `Connection`.

### Transfer engine (transfer.rs)

```
enqueue(site, request) ─► unbounded queue ─► worker 1..N
                                              ├─ waits while paused
                                              ├─ connection cache per site (reconnect on transient errors)
                                              ├─ folder job → walks the tree, creates folders,
                                              │               enqueues one child job per file
                                              ├─ file job  → overwrite policy → resume offset → stream through
                                              │              ProgressIo (progress every 120 ms, cancellation flag)
                                              └─ transient error → Retrying event → wait (cancellable) → again
```

- Each worker owns its own connections, so FTP's single data channel is never shared and browsing
  (which uses the pane's connection) is never blocked by transfers.
- Downloads go to `<name>.transfera-part` and are renamed on success. A sidecar
  `<name>.transfera-part.meta` stores the remote *fingerprint* (size + mtime as reported by the
  backend, so server time-zone quirks cancel out); a later attempt continues the part only if the
  fingerprint still matches. Parts are kept on failure (when resumable) and removed on cancel.
- Uploads remember (`Job::started`) that they wrote to the destination; a retry then appends from
  the remote size instead of applying the overwrite policy, and verifies the final size.
- `RetryPolicy { max_attempts, delay_secs, resume }` (settings): delay grows linearly, capped at
  60 s. A folder job retried after a partial expansion does not queue its children twice.
- **Journal**: every queued/running/failed job is kept in `records` and written (debounced,
  atomically) to `queue.toml`; on startup the file becomes `restorable()` jobs that the UI resumes
  (`resume_restorable`, with a hook to fill passwords) or discards. Children whose folder job is
  also in the journal are dropped (the folder is expanded again).
- Failed jobs stay in `records`, so `retry(id)` / `retry_with(id, fill)` work regardless of the
  site the UI is connected to.
- Idle workers disconnect after 90 s.
- Events: `Queued`, `Started`, `Resumed`, `Progress`, `Retrying`, `Completed`, `Skipped`,
  `Failed`, `Cancelled`, `Idle`.

### Persistence

- `SiteStore` → `sites.toml` (atomic write via temp file + rename). The `password` field is
  `#[serde(skip)]`. Explicit groups (`groups = [...]`) keep empty groups alive; group helpers
  (`group_names`, `rename_group`, `remove_group`, `set_group`) and `merge` for imports.
- `site::export_sites` / `import_sites` → portable TOML (`transfera_export = 1`) with an optional
  `[passwords]` table; plain `sites.toml` files are accepted too.
- `TransferManager` journal → `queue.toml`.
- `secrets` → `keyring` crate v4 (`v1` API): Windows Credential Manager, macOS Keychain,
  Secret Service (zbus, pure Rust) on Linux.
- `KnownHosts` → `known_hosts` (`host:port <openssh key>` per line).
- `config::config_dir()` honours `TRANSFERA_CONFIG_DIR`.

## transfera-app

### Threading model

egui is immediate-mode and runs on the main thread. `Bridge` owns a multi-threaded Tokio runtime
(4 workers) and an `std::sync::mpsc` channel:

1. UI code calls `bridge.spawn(async move { … AppEvent::X })`.
2. The future runs on Tokio; its result is sent back and `ctx.request_repaint()` wakes the UI.
3. `TransferaApp::logic` drains `bridge.poll()`, tray commands and requests forwarded by other
   launches. eframe calls `logic` before every frame **and while the window is hidden** in the
   tray, so transfers and links are processed in the background; `ui` only draws.

### Desktop integration

- `tray.rs` — `tray-icon` (KSNI D-Bus backend on Linux, no GTK). Menu/click handlers run on the
  platform thread: they push `TrayCommand`s into a channel and request a repaint.
- `instance.rs` — single instance: the first process listens on `127.0.0.1:<random>` and writes
  `instance.lock` (`addr token`) to the config dir; later launches send `SHOW` / `OPEN <url>`
  with the token and exit.
- `protocols.rs` — command line (`<url>`, `--hidden`), link parsing helpers and, on Windows, the
  per-user registry entries + `RegisteredApplications` capabilities for the Default Apps page.
- Closing: `logic` intercepts `close_requested`, cancels it and hides the window when
  *close to tray* is on (asked once through `Dialog::CloseChoice`).

### Responsive layout

Layout decisions are made from the available width every frame: sidebar rail below
`sidebar::COMPACT_BELOW`, single pane + switch below `2 × PANE_MIN_WIDTH`, wrapped quick-connect
capsule, pane header with an elastic (or iconified) filter, optional table columns. The file
table's name column is **not resizable** on purpose: egui_extras keeps the stored width of
resizable columns, which made the table overflow after shrinking the window.

Listing requests carry a monotonically increasing **token** per pane, and connections a
**session** number, so stale results (slow server, user already navigated away) are ignored.

### UI composition (app.rs)

Panels are laid out in this order: left sidebar → top bar → bottom transfers panel → central
panes (split manually so both panes always get exactly half). Modals and toasts are drawn last.
Components never mutate global state directly: they return action enums
(`SidebarAction`, `ConnectAction`, `PaneAction`, `TransferAction`, `DialogOutcome`) which
`TransferaApp` executes. This keeps components testable and the data flow obvious.

### Design system (theme.rs)

- `Palette` holds every colour token for light and dark themes; `apply()` maps them onto egui
  `Visuals`, spacing and text styles.
- Fonts: Inter Regular/SemiBold (Latin subset, OFL) + Phosphor icons as a fallback font, so icons
  can be embedded in any label (`format!("{} Upload", icons::UPLOAD_SIMPLE)`).
- Custom widgets: `icon_button`, `primary_button`, `secondary_button`, `danger_button`, `badge`,
  `avatar`, `progress_bar`, `logo`, `card`.
- The window icon is rendered procedurally (`icon.rs`) — no binary asset to keep in sync.

### Localisation

`rust-i18n` loads `locales/en.yml` and `locales/it.yml` at compile time. The locale is chosen
from settings, otherwise detected from `LANG`/`LC_*` or the Windows registry, and can be switched
live from the sidebar. Singular forms use `<key>_one`.

## Testing strategy

| Layer | Tests |
| --- | --- |
| Pure logic | Path normalisation, URL parsing, site store round-trip, known-hosts TOFU, FTP LIST/MLSD parsing, WebDAV multistatus parsing, overwrite policy, name sanitising, formatting, UI state machines (pane filtering/sorting, transfer panel), synthetic egui click tests. |
| Conformance suite | `tests/common/mod.rs::conformance` exercises every `RemoteFs` operation; `queue_roundtrip` uploads and downloads a tree through `TransferManager`. |
| Embedded servers | `libunftp` (FTP), `dav-server` (WebDAV) and `s3s-fs` (S3) run in-process on every OS in CI. |
| Conformance (resume) | `download_from` / `upload_from` are exercised for every backend that advertises them. |
| Engine | Resume from a part file, stale part rejected, journal restore + upload resume, retry by id (local backend). |
| Containers | SFTP (`atmoz/sftp`) and SCP (`linuxserver/openssh-server`, needs a shell) on Linux CI via `TRANSFERA_TEST_SFTP` / `TRANSFERA_TEST_SCP`; `TRANSFERA_TEST_S3` optionally targets a real S3 service. |
| Desktop | Single-instance forwarding over a real socket, command-line/link parsing, settings backward compatibility. |
