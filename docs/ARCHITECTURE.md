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
│     local · ftp/ftps (suppaftp+rustls) · sftp (russh) · webdav (reqwest) · s3 (rust-s3)   │
│  transfer::TransferManager ── N workers ── per-worker connection cache ── TransferEvent    │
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
| `join`, `parent` | Path syntax hooks: POSIX for remote backends, native for `LocalFs`. |

Helpers: `mkdir_all`, `remove_recursive` (iterative post-order, no recursion in async),
`sort_entries`.

### Backends

| Backend | Crate(s) | Highlights |
| --- | --- | --- |
| `local` | `tokio::fs` | Native paths, drive roots on Windows. |
| `ftp` | `suppaftp` (tokio + rustls/aws-lc) | Explicit/implicit TLS, passive (with NAT workaround) or active, binary mode, MLSD with LIST fallback (Unix and DOS formats). |
| `sftp` | `russh`, `russh-sftp` | Password or private key (with passphrase), keepalive, symlinked folders resolved. Host-key check in `ClientHandler::check_server_key` using `KnownHosts`. |
| `webdav` | `reqwest`, `quick-xml` | PROPFIND/MKCOL/MOVE/DELETE/GET/PUT, Basic auth, streaming PUT through a channel so the borrowed source can feed a `'static` body. |
| `s3` | `rust-s3` | Custom endpoints, path-style addressing, prefixes as folders, `prefix/` marker objects for empty folders, multipart streaming upload. |

`backends::connect` validates the `Site`, picks the backend and returns `Arc<dyn RemoteFs>`.
Errors are normalised into `transfera_core::Error` (`Connection`, `Auth`, `NotFound`,
`UnknownHostKey { fingerprint, key }`, `HostKeyMismatch`, `Cancelled`, …).
`Error::is_transient()` drives automatic retries.

### Transfer engine (transfer.rs)

```
enqueue(site, request) ─► unbounded queue ─► worker 1..N
                                              ├─ waits while paused
                                              ├─ connection cache per site (reconnect on transient errors)
                                              ├─ folder job → walks the tree, creates folders,
                                              │               enqueues one child job per file
                                              └─ file job  → overwrite policy → stream through ProgressIo
                                                             (progress every 120 ms, cancellation flag)
```

- Each worker owns its own connections, so FTP's single data channel is never shared and browsing
  (which uses the pane's connection) is never blocked by transfers.
- Downloads go to `<name>.transfera-part` and are renamed on success; partial files are removed
  on failure/cancel.
- Up to 3 attempts with linear back-off for transient errors.
- Idle workers disconnect after 90 s.
- Events: `Queued`, `Started`, `Progress`, `Completed`, `Skipped`, `Failed`, `Cancelled`, `Idle`.

### Persistence

- `SiteStore` → `sites.toml` (atomic write via temp file + rename). The `password` field is
  `#[serde(skip)]`.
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
3. At the start of each frame `TransferaApp::ui` drains `bridge.poll()` and applies events.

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
| Containers | SFTP (`atmoz/sftp`) on Linux CI via `TRANSFERA_TEST_SFTP`; `TRANSFERA_TEST_S3` optionally targets a real S3 service. |
