# Security Policy

## Supported versions

Only the latest released version receives security fixes.

## Reporting a vulnerability

Please **do not open a public issue** for security problems. Use GitHub's
[private vulnerability reporting](https://github.com/th3f3n1x87/transfera/security/advisories/new)
instead. You can expect an acknowledgement within a few days.

## How Transfera protects your data

- **Credentials** are stored only in the operating system keychain (service `transfera`, account =
  site id). `sites.toml` never contains passwords or secret keys.
- **SSH host keys** are verified on every connection. Unknown keys require explicit approval
  (SHA-256 fingerprint shown); a changed key aborts the connection.
- **TLS** (FTPS, WebDAV over HTTPS, S3) uses `rustls` with the Mozilla root store / platform
  verifier. Accepting invalid certificates is an explicit, per-site opt-in for self-hosted servers.
- Plain **FTP** and **HTTP WebDAV** are unencrypted by design; prefer SFTP, FTPS or HTTPS.
