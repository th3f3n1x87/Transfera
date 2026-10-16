# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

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

[Unreleased]: https://github.com/th3f3n1x87/transfera/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/th3f3n1x87/transfera/releases/tag/v0.1.0
