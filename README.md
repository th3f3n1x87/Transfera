<div align="center">

# Transfera

**A fast, modern and good-looking file transfer client — written in Rust.**

SFTP · SCP · FTP · FTPS · WebDAV · S3-compatible storage

[![CI](https://github.com/th3f3n1x87/transfera/actions/workflows/ci.yml/badge.svg)](https://github.com/th3f3n1x87/transfera/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/th3f3n1x87/transfera?sort=semver)](https://github.com/th3f3n1x87/transfera/releases)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-6E8BFF)
![License](https://img.shields.io/badge/license-GPL--3.0--or--later-9B6BFF)

![Transfera — dark theme](docs/screenshots/dark.png)

</div>

## Why Transfera?

Classic transfer clients work, but they look and feel like 2005. Transfera keeps the proven
two-pane workflow and wraps it in a clean, calm interface that gets out of your way:

- 🎨 **Designed, not just themed** — custom design system with Inter typography, Phosphor icons,
  rounded cards, generous spacing and carefully tuned **light and dark** palettes that follow your OS.
- 🔌 **Six protocols, one workflow** — SFTP, SCP, FTP, FTPS (explicit & implicit), WebDAV
  (Nextcloud, ownCloud, NAS…) and any S3-compatible store (AWS, MinIO, Backblaze B2, Wasabi,
  Cloudflare R2).
- ⚡ **Parallel transfer queue** — concurrent jobs, live progress, speed and ETA, pause/resume,
  cancel and recursive folder transfers.
- 🔁 **Never start over** — configurable automatic retries, transfers that **resume from where they
  stopped** after a network drop, and a queue that survives closing the app.
- 🗂️ **Organised sites** — groups you can create, rename, collapse and drag sites into; import and
  export your sites to move them to another computer.
- 🧲 **Runs in the background** — keep Transfera in the system tray while transfers finish, and open
  `sftp://`, `scp://`, `ftp://` links directly in it.
- 📐 **Adapts to any window size** — from a full-screen two-pane layout down to a compact single
  pane with an icon sidebar.
- 🖱️ **Drag & drop everywhere** — between panes, or straight from Explorer/Finder/your file manager.
- 🔐 **Secure by default** — passwords live in the OS keychain (never in config files), SSH host
  keys are verified trust-on-first-use, TLS everywhere through `rustls`.
- 🌍 **Italian & English UI** — detected automatically, switchable at runtime.
- 🦀 **Pure Rust, single binary** — no OpenSSL, no runtime, starts instantly.

<div align="center">

![Transfera — light theme](docs/screenshots/light.png)

</div>

## Install

Download the installer or the portable archive for your platform from the
[latest release](https://github.com/th3f3n1x87/transfera/releases/latest):

| Platform | Installer | Portable | Notes |
| --- | --- | --- | --- |
| Windows 10/11 (x64) | `transfera_X.Y.Z_x64-setup.exe` | `transfera-vX.Y.Z-x86_64-pc-windows-msvc.zip` | Installer: per-user, no administrator rights, Start-menu entry and uninstaller; registers `sftp://`, `scp://`, `ftp://`, `ftps://` links. SmartScreen may warn because the binary is not code-signed yet. |
| macOS (Apple Silicon) | `.dmg` (aarch64) | `transfera-vX.Y.Z-aarch64-apple-darwin.tar.gz` | First launch: right-click → *Open* (not notarised yet). |
| macOS (Intel) | `.dmg` (x64) | `transfera-vX.Y.Z-x86_64-apple-darwin.tar.gz` | Same as above. |
| Linux (x64, glibc ≥ 2.35) | `.deb`, `.AppImage` | `transfera-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz` | The `.deb` registers the link handlers; the tray icon needs a StatusNotifier host (KDE, or GNOME with the AppIndicator extension). |

Verify downloads with the `SHA256SUMS` file attached to each release.

## Build from source

Requirements: **Rust 1.95+** (`rustup` recommended). On Linux you also need the usual GUI
development packages:

```sh
# Debian/Ubuntu
sudo apt-get install -y libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libwayland-dev libgtk-3-dev libdbus-1-dev pkg-config
```

On Windows install the *Visual Studio C++ Build Tools* (MSVC linker).

```sh
git clone https://github.com/th3f3n1x87/transfera.git
cd transfera
cargo run --release -p transfera-app
```

### Try it without a server

The repository ships a tiny local FTP + WebDAV server with demo files:

```sh
cargo run -p transfera-core --example test_servers
# then in Transfera: ftp://127.0.0.1:2121  or  http://127.0.0.1:4918
```

## Quick tour

| Action | How |
| --- | --- |
| Connect quickly | Type `sftp://user@host:22/path` (or pick a protocol and fill the fields) in the top bar and press **Enter**. Links like `scp://user@host` clicked in other apps open in Transfera too. |
| Save a site | **New site** in the sidebar, or the 💾 button next to the connection chip after a quick connect. |
| Organise sites | Sidebar **⋯** → *New group*; drag sites onto groups or right-click → *Move to group*. Import/export from the same menu. |
| Resume | Interrupted transfers retry and continue by themselves; after a restart click **Resume** in the queue banner. |
| Transfer | Double-click a file, drag it to the other pane, use the **Upload/Download** button or the context menu. |
| Navigate | Double-click folders, click breadcrumbs, or click the pencil to type a path. |
| Filter | Type in the *Filter* box of each pane. |

Keyboard shortcuts (in the focused pane): **F5**/**Ctrl+R** refresh · **Enter** open/transfer ·
**Backspace** parent folder · **F2** rename · **Delete** delete · **Ctrl+A** select all ·
**Shift/Ctrl+click** multi-select.

See the full [User Guide](docs/USER_GUIDE.md).

## Updates

Transfera checks the [GitHub releases](https://github.com/th3f3n1x87/transfera/releases) at
startup and once a day (it can be turned off in *Settings → Updates*). On Windows an update is
downloaded, verified against `SHA256SUMS` and installed with one click, for both the installer
and the portable copy; on macOS and Linux Transfera links to the release page.

## Where is my data?

| What | Where |
| --- | --- |
| Saved sites | `sites.toml` in the config dir: `%APPDATA%\transfera` (Windows), `~/Library/Application Support/transfera` (macOS), `~/.config/transfera` (Linux) |
| Trusted SSH host keys | `known_hosts` in the same folder |
| Passwords / secret keys | OS keychain (Windows Credential Manager, macOS Keychain, Secret Service) — service name `transfera` |
| Unfinished transfer queue | `queue.toml` in the config dir (removed when the queue is empty) |
| Partial downloads | `<file>.transfera-part` (+ `.meta`) next to the destination until the download completes |
| UI preferences | eframe storage (`app.ron`) in the platform data dir |

**Portable copies** (the `.zip` / `.tar.gz` archives, recognised by the `portable.txt` file next
to the executable) keep all of the above in a `data` folder next to the program, created on
first launch, and store passwords in `data/secrets.vault`, encrypted with a master password
(Argon2id + XChaCha20-Poly1305) instead of the OS keychain. Copy the whole folder to move it to
another computer; delete `portable.txt` and `data` to use the per-user folders instead.

Set `TRANSFERA_CONFIG_DIR` to use a different configuration folder (handy for tests); the UI
preferences then go there too (`ui.ron`).

## Project layout

```
crates/transfera-core   protocol engine: RemoteFs trait, backends, transfer queue, sites, secrets
crates/transfera-app    egui desktop application (the `transfera` binary)
docs/                   architecture, user guide, release process, handoff notes
packaging/              icons, macOS Info.plist and Linux .desktop file used by the release workflow
```

Read [ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and
[HANDOFF.md](docs/HANDOFF.md) for the current state, known limitations and roadmap.

## Contributing

Issues and pull requests are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md).
Security issues: please follow [SECURITY.md](SECURITY.md).

## License

Transfera is free software: you can redistribute it and/or modify it under the terms of the
[GNU General Public License](LICENSE) as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version. It is distributed in the hope
that it will be useful, but WITHOUT ANY WARRANTY; see the license for details.

Releases up to and including v0.4.0 were published under MIT OR Apache-2.0; from v0.5.0 on
the project is licensed under GPL-3.0-or-later.
The bundled [Inter](https://rsms.me/inter/) font is licensed under the
[SIL Open Font License 1.1](assets/fonts/Inter-LICENSE.txt); Phosphor icons are MIT-licensed.
