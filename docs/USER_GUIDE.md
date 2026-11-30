# Transfera User Guide

## The window at a glance

```
┌────────────┬─────────────────────────────────────────────────────────────────────┐
│ Transfera  │ [● Prod  ×] [● NAS] [+]                                             │  ← session tabs
│            │ [SFTP▾] host · port · user · password   [Connect]     ● Site  [⏏]   │  ← quick connect / status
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
| `scp://root@10.0.0.5` | SCP as *root* on port 22 |
| `ftp://ftp.example.com` | Plain FTP (anonymous if no user) |
| `ftps://example.com:990` | FTPS with implicit TLS |
| `https://cloud.example.com/remote.php/dav/files/alice` | WebDAV over HTTPS |
| `s3://my-bucket/photos` | S3 bucket *my-bucket* (fill access/secret key fields) |

After a successful quick connect, click the 💾 icon next to the green status chip to save it as a
site.

### Saved sites

Click **New site** (or right-click a site → *Edit*). Fields depend on the protocol:

- **SFTP / SCP** — host, port, user, password *or* private key (OpenSSH/PEM; the password field
  then becomes the key passphrase). SCP needs an account with a POSIX shell and the `scp` program
  on the server (any normal Linux/BSD/macOS account); SFTP-only accounts must use SFTP.
- **FTP / FTPS** — passive mode (recommended), implicit TLS (port 990), accept self-signed
  certificates.
- **WebDAV** — use *Start folder* for the server mount point (e.g. `/remote.php/dav/files/alice`
  for Nextcloud), toggle HTTPS.
- **S3** — endpoint (leave empty for AWS), bucket, region, access key, secret key, path-style URLs
  (enable for MinIO and most self-hosted stores).

*Group* and *Colour* organise the sidebar. With *Remember password* enabled the secret is stored
in your OS keychain. If you disable it, nothing is stored: open the site (*Edit*), type the
password and use **Save & connect** each time.

Click a site in the sidebar to connect. Right-click for *Connect / Open in new tab / Edit /
Duplicate / Move to group / Delete*.

### Tabs: several servers at once

Every tab is an independent session with its own local and remote pane, folders and history, so
you can keep several servers open side by side and switch between them.

- Clicking a site (or quick-connecting, or opening a link) uses the current tab when it is empty,
  otherwise it opens a **new tab**. Clicking a site that is already open switches to its tab.
- Right-click a site → *Open in new tab* opens a second session to the same server.
- **+** or **Ctrl+T** opens an empty tab; **Ctrl+Tab** / **Ctrl+Shift+Tab** cycle through tabs.
- **×**, a middle-click or **Ctrl+W** closes a tab and its connection. Right-click a tab for
  *Duplicate tab* (same server, same folder) and *Close other tabs*.
- The transfer queue is shared: transfers keep running when you switch or close the tab that
  started them.

### Groups

- **Create** a group from the sidebar **⋯** menu → *New group* (it stays even while empty), or by
  typing a new name in the *Group* field of a site.
- **Move** a site by dragging it onto a group header, or right-click → *Move to group*. Drop it on
  the *Sites* label (or pick *No group*) to take it out of its group.
- **Right-click a group** for *New site in this group*, *Rename group* and *Delete group* (its
  sites are kept, without a group). Click a group header to collapse or expand it; the counter
  shows how many sites it contains.

### Import and export

Sidebar **⋯** → *Export sites…* writes all sites and groups to a `.toml` file. Tick *Include
passwords* only if you need them on the other computer: they are written **in plain text**, so
keep the file private and delete it after importing. *Import sites…* reads such a file (or a
`sites.toml` copied from another installation): new sites are added, identical ones are skipped
and a site that differs from an existing one with the same id is added as a copy — nothing is
overwritten. Imported passwords go to the OS keychain (to the encrypted vault in a portable copy).

### Opening links

`sftp://`, `scp://`, `ftp://` and `ftps://` links (for example in a browser, a chat or a
shortcut) open in Transfera: it connects, reusing a saved site with the same protocol, host, port
and user (so its stored password is used). If Transfera is already running — even hidden in the
tray — the link goes to that window. The Windows installer and the Linux packages register
Transfera for these links; with the portable Windows build use **Settings → Links**, then confirm
Transfera in the Windows *Default apps* page that opens. You can also start
`transfera sftp://user@host/path` from a terminal; `--hidden` starts directly in the tray.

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
everything, or the ✕ on a single row. Failed jobs can be retried from the **Failed** tab (one by
one or with *Retry all failed*), whichever site you are connected to. **Activity** keeps a
timestamped log of everything that happened. The ⌄ button collapses the panel to its tab bar.

### Retries and resume

When a transfer fails because of the network or the server (connection reset, timeout, server
restart, "421 Service not available", HTTP 503…), Transfera waits and tries again — the row shows
*Retrying in 6s (attempt 3/5)*. With **Resume** enabled the next attempt continues from where the
previous one stopped instead of starting over:

| Protocol | Downloads | Uploads |
| --- | --- | --- |
| SFTP | ✅ | ✅ |
| FTP / FTPS | ✅ (`REST`) | ✅ (`APPE`) |
| SCP | ✅ | ✅ |
| WebDAV | ✅ (HTTP `Range`) | restarts |
| S3 | ✅ (ranged GET) | restarts |

A download is written to `<name>.transfera-part` and renamed when complete; next to it a small
`.transfera-part.meta` file remembers the remote file's size and date, so a part is only continued
if the remote file has not changed meanwhile.

If Transfera is closed (or crashes) while transfers are running, they are remembered: at the next
start a banner in the transfer panel says how many were interrupted — **Resume** continues them,
**Discard** forgets them and deletes their partial files. Errors that cannot go away by waiting
(wrong password, permission denied, file not found) are not retried.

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

## Installer or portable copy

- **Installer** (`…-setup.exe`, `.dmg`, `.deb`, `.AppImage`): Transfera is installed for your
  user, data lives in your profile and passwords in the operating system's keychain.
- **Portable copy** (`.zip` on Windows, `.tar.gz` on Linux): unzip it anywhere, even on a USB
  stick. The `portable.txt` file next to the program turns on portable mode: everything is saved
  in a `data` folder created next to it, and site passwords go into an encrypted file
  (`data/secrets.vault`) protected by a **master password**.
  - First launch: choose the master password (at least 8 characters). There is no way to
    recover it: if you forget it, delete `data/secrets.vault` and enter the site passwords
    again.
  - Later launches: Transfera asks for it to unlock the saved passwords. *Later* skips it;
    passwords are then asked when you connect, and you can unlock from *Settings*.
  - *Settings → Portable copy* shows the data folder and changes the master password.
  - Move or back up the copy by copying the whole folder.

## Updates

Transfera checks GitHub for a new version a few seconds after it starts and then once a day.
When one is available, *Update to vX.Y.Z* appears under the logo and a dialog shows what's new:

- **Update now** (Windows): downloads the update, checks it against the release's `SHA256SUMS`
  and restarts into the new version. The installed copy runs the new installer (a small
  progress window, no questions); the portable copy replaces `transfera.exe` and keeps its
  `data` folder. Running transfers stop and can be resumed after the restart.
- **Download** (macOS, Linux): opens the release page.
- **Later** hides the dialog until the next start; **Skip this version** never offers that
  version again (a newer one is still offered).

*Settings → Updates* shows the installed version, turns the automatic check off and has a
**Check now** button. The check only asks GitHub for the latest release; no personal data is sent.

## Settings

| Setting | Notes |
| --- | --- |
| Parallel transfers | 1–8 simultaneous jobs; applied after restart. |
| When a file exists | See above. |
| Attempts per file | 1–20 (1 = no automatic retry). Default 5. |
| Wait between attempts | 1–60 s; grows with every attempt, up to one minute. Default 3 s. |
| Resume | Continue interrupted transfers where they stopped. On by default. |
| Show hidden files | Shows names starting with `.`. |
| Close button | *Keep running in the system tray*: closing the window hides it while transfers continue. Asked the first time you close the window. |
| Links (Windows) | Registers Transfera for `sftp://`, `scp://`, `ftp://`, `ftps://` links. |
| Updates | Installed version, automatic check on/off, *Check now*. |
| Portable copy | Only in portable mode: data folder location and master password (set, unlock, change). |
| Theme (sidebar ◐) | Follow system → Light → Dark. |
| Language (sidebar IT/EN) | Applied immediately. |

## System tray

With *Keep running in the system tray* enabled, closing the window hides Transfera instead of
quitting: transfers keep running and the tray icon's tooltip shows how many are in progress.
Click the tray icon (or choose *Show Transfera*) to bring the window back; the tray menu also
pauses/resumes the queue and quits. On Linux the tray needs a StatusNotifier host (KDE Plasma,
or GNOME with the *AppIndicator* extension); without one, launching Transfera again shows the
hidden window.

## Small windows

Transfera adapts to the window size: below about 1000 px the sidebar becomes a rail of site
avatars (hover for the name, right-click for the menu), and when two panes no longer fit a
*This computer | Remote* switch shows one pane at a time. Upload/Download buttons, the context
menu and double-click keep working in single-pane mode.

## Troubleshooting

| Problem | Try |
| --- | --- |
| FTP listing hangs or fails behind a router | Keep *Passive mode* enabled. |
| FTPS: certificate error on a self-hosted server | Enable *Accept self-signed or invalid certificates* for that site only. |
| WebDAV 401 | Check user/password and the *Start folder*; Transfera uses Basic auth (HTTPS strongly recommended). |
| S3 `SignatureDoesNotMatch` | Wrong secret key or region; enable path-style URLs for MinIO. |
| Linux: password not remembered | A Secret Service provider (GNOME Keyring, KWallet) must be running. |
| SFTP "host key has changed" after reinstalling a server | Remove the `host:port` line from `known_hosts` in the config folder. |
| SCP: "the server does not allow shell commands" | The account is SFTP-only (e.g. `ForceCommand internal-sftp`): use SFTP. |
| The remote folder shows an error after a network change | Click **Retry**: Transfera reconnects and reopens the same folder. |
| A download restarts from zero instead of resuming | The remote file changed since the first attempt, *Resume* is off, or the protocol cannot resume uploads (WebDAV, S3). |
| Something else | Run from a terminal with `RUST_LOG=debug` and open an issue with the log. |
