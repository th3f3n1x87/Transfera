# Contributing to Transfera

Thanks for helping! This document explains how to build, test and submit changes.

## Development setup

1. Install Rust with [rustup](https://rustup.rs) (stable, **1.95 or newer**).
2. Platform prerequisites:
   - **Windows**: Visual Studio C++ Build Tools (MSVC linker and Windows SDK).
   - **Linux**: `libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev
     libwayland-dev libgtk-3-dev libdbus-1-dev pkg-config`.
   - **macOS**: Xcode command line tools.
3. Run the app: `cargo run -p transfera-app`.
4. Optional local servers: `cargo run -p transfera-core --example test_servers`.

Useful environment variables:

| Variable | Effect |
| --- | --- |
| `TRANSFERA_CONFIG_DIR` | Use another folder for `sites.toml` / `known_hosts` (keeps your real config clean). |
| `TRANSFERA_DEBUG_UI=1` | Debug builds only: outline every interactive widget and show hover debug info. |
| `RUST_LOG=debug` | Verbose logging (`tracing`), e.g. `RUST_LOG=transfera_core=debug,suppaftp=debug`. |

## Before opening a pull request

Run exactly what CI runs:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

FTP, WebDAV and S3 tests use embedded servers and always run. SFTP needs a real OpenSSH server
and is skipped unless configured; you can also point the S3 suite at a real service:

```sh
docker run -d -p 2222:22 atmoz/sftp test:test:::upload
TRANSFERA_TEST_SFTP=test:test@127.0.0.1:2222/upload \
  cargo test -p transfera-core --test backends -- sftp

# SCP needs an account with a shell (atmoz/sftp is SFTP-only)
docker run -d -p 2223:2222 -e PASSWORD_ACCESS=true -e USER_NAME=test -e USER_PASSWORD=test \
  lscr.io/linuxserver/openssh-server:latest
TRANSFERA_TEST_SCP=test:test@127.0.0.1:2223 \
  cargo test -p transfera-core --test backends -- scp

# optional: real S3-compatible service (bucket must exist)
TRANSFERA_TEST_S3=ACCESS:SECRET@s3.example.com:443/my-bucket \
  cargo test -p transfera-core --test backends -- s3_external
```

## Guidelines

- **Commits** follow [Conventional Commits](https://www.conventionalcommits.org/)
  (`feat(core): …`, `fix(app): …`, `docs: …`, `ci: …`, `chore: …`).
- Keep `transfera-core` free of GUI dependencies; everything protocol-related belongs there and
  must be covered by tests (preferably through the shared conformance suite in
  `crates/transfera-core/tests/common/mod.rs`).
- New user-visible strings go through `t!()` and must be added to **both**
  `crates/transfera-app/locales/en.yml` and `it.yml`.
- UI colours, fonts and reusable widgets live in `crates/transfera-app/src/theme.rs` — use the
  `Palette` tokens instead of hard-coded colours.
- Update `CHANGELOG.md` under *Unreleased* for user-facing changes.

## Adding a protocol

1. Create `crates/transfera-core/src/backends/<name>.rs` implementing `RemoteFs`.
2. Add a `Protocol` variant (`site.rs`), a Cargo feature and a branch in `backends::connect`.
3. Run the conformance suite against it (embedded server if one exists in Rust, otherwise an
   env-gated test like SFTP/S3).
4. Expose protocol-specific fields in the site editor (`ui/dialogs.rs`).

## License of contributions

Transfera is licensed under the GNU General Public License v3.0 or later. By submitting a
contribution you agree that it is licensed under the same terms.
