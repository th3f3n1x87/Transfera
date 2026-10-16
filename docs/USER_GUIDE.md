# Transfera User Guide

## The window at a glance

```
┌────────────┬─────────────────────────────────────────────────────────────────────┐
│ Transfera  │ [SFTP▾] host · port · user · password   [Connect]     ● Site  [⏏]   │  ← quick connect / status
│ + New site ├──────────────────────────────────┬──────────────────────────────────┤
│            │ 🖥 This computer   filter ← → ↑ ⟳ │ ☁ Remote          filter ← → ↑ ⟳ │
│ SITES      │ C: › Users › me             ✎    │ / › var › www              ✎     │  ← breadcrumbs
│  ● Prod    │ Name          Size   Modified    │ Name     Size  Modified  Perms   │
│  ○ NAS     │ …                                │ …                                │
│            │ 12 items             [Upload →]  │ 3 selected · 2 MB  [← Download]  │
│            ├──────────────────────────────────┴──────────────────────────────────┤
│ ◐ ⚙   IT EN│ Queue 2 · Completed 14 · Failed · Activity          ⚡ 12 MB/s ⏸ ✕ 🧹│  ← transfers
└────────────┴─────────────────────────────────────────────────────────────────────┘
```

## Connecting

### Quick connect

Type an address in the top bar and press **Enter** or click **Connect**:

| You type | Result |
| --- | --- |
| `example.com` | SFTP on port 22 (default protocol of the selector) |
| `sftp://alice@example.com:2222/var/www` | SFTP as *alice*, port 2222, opens `/var/www` |
| `ftp://ftp.example.com` | Plain FTP (anonymous if no user) |
| `ftps://example.com:990` | FTPS with implicit TLS |
| `https://cloud.example.com/remote.php/dav/files/alice` | WebDAV over HTTPS |
| `s3://my-bucket/photos` | S3 bucket *my-bucket* (fill access/secret key fields) |

After a successful quick connect, click the 💾 icon next to the green status chip to save it as a
site.

### Saved sites

Click **New site** (or right-click a site → *Edit*). Fields depend on the protocol:

- **SFTP** — host, port, user, password *or* private key (OpenSSH/PEM; the password field then
  becomes the key passphrase).
- **FTP / FTPS** — passive mode (recommended), implicit TLS (port 990), accept self-signed
  certificates.
- **WebDAV** — use *Start folder* for the server mount point (e.g. `/remote.php/dav/files/alice`
  for Nextcloud), toggle HTTPS.
- **S3** — endpoint (leave empty for AWS), bucket, region, access key, secret key, path-style URLs
  (enable for MinIO and most self-hosted stores).

*Group* and *Colour* organise the sidebar. With *Remember password* enabled the secret is stored
in your OS keychain. If you disable it, nothing is stored: open the site (*Edit*), type the
password and use **Save & connect** each time.

Click a site in the sidebar to connect. Right-click for *Connect / Edit / Duplicate / Delete*.

### First connection to an SFTP server

Transfera shows the server's **SHA-256 fingerprint**. Compare it with the one provided by your
administrator (`ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` on the server) and click
**Trust and connect**. If a known server later presents a different key, the connection is
refused and a warning explains why.

## Browsing

- Double-click a folder (or press **Enter**) to open it; **Backspace** or ↑ goes to the parent.
- ← / → move through history.
- Click any breadcrumb to jump there, or the ✎ pencil to type a path.
- The *Filter* box narrows the current listing; click column headers to sort.
- Hidden files (dot-files) can be shown in **Settings**.

## Transferring

- **Double-click** a file: it is sent to the other pane's current folder.
- **Drag** files/folders onto the other pane, or drop files from your OS file manager onto the
  remote pane.
- Select several items (**Ctrl/Cmd+click**, **Shift+click**, **Ctrl+A**) and use **Upload** /
  **Download** or the context menu.

The **Queue** tab shows active jobs with progress, speed and ETA. Folders are scanned first and
then each file appears as its own job. Use ⏸ to pause the queue (running files finish), ✕ to cancel
everything, or the ✕ on a single row. Failed jobs can be retried from the **Failed** tab while
connected to the same site. **Activity** keeps a timestamped log of everything that happened.

### When a file already exists

Choose the behaviour in **Settings → When a file exists**:

| Policy | Behaviour |
| --- | --- |
| Always overwrite | Replace the destination (default). |
| Overwrite if source is newer | Compare modification times. |
| Overwrite if size differs | Cheap "sync" for re-uploading a folder. |
| Skip existing files | Never touch existing files. |

## File operations

Right-click → **Rename**, **New folder**, **Delete**, **Copy path**. Deleting a folder removes its
whole content after confirmation. Shortcuts: **F2** rename, **Delete** delete, **F5** refresh.

## Settings

| Setting | Notes |
| --- | --- |
| Parallel transfers | 1–8 simultaneous jobs; applied after restart. |
| When a file exists | See above. |
| Show hidden files | Shows names starting with `.`. |
| Theme (sidebar ◐) | Follow system → Light → Dark. |
| Language (sidebar IT/EN) | Applied immediately. |

## Troubleshooting

| Problem | Try |
| --- | --- |
| FTP listing hangs or fails behind a router | Keep *Passive mode* enabled. |
| FTPS: certificate error on a self-hosted server | Enable *Accept self-signed or invalid certificates* for that site only. |
| WebDAV 401 | Check user/password and the *Start folder*; Transfera uses Basic auth (HTTPS strongly recommended). |
| S3 `SignatureDoesNotMatch` | Wrong secret key or region; enable path-style URLs for MinIO. |
| Linux: password not remembered | A Secret Service provider (GNOME Keyring, KWallet) must be running. |
| SFTP "host key has changed" after reinstalling a server | Remove the `host:port` line from `known_hosts` in the config folder. |
| Something else | Run from a terminal with `RUST_LOG=debug` and open an issue with the log. |
