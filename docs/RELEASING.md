# Releasing Transfera

Releases are fully automated by `.github/workflows/release.yml` and triggered by pushing a
`vX.Y.Z` tag.

## Checklist

1. Make sure `main` is green in CI.
2. Bump the version in the root `Cargo.toml` (`[workspace.package] version`) and run
   `cargo check` so `Cargo.lock` is updated.
3. In `CHANGELOG.md`, move the *Unreleased* entries into a new `## [X.Y.Z] - YYYY-MM-DD` section
   and update the comparison links at the bottom. **The release notes are extracted from this
   section; the workflow fails if it is missing.**
4. Commit: `git commit -am "chore(release): vX.Y.Z"`.
5. Tag and push:

   ```sh
   git tag -a vX.Y.Z -m "Transfera X.Y.Z"
   git push origin main --follow-tags
   ```

6. Watch the run: `gh run watch` (or the *Actions* tab). It:
   - verifies the tag matches the Cargo version,
   - builds release binaries for `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`
     (Ubuntu 22.04 → glibc 2.35), `aarch64-apple-darwin` and `x86_64-apple-darwin`,
   - packages `.zip` (Windows) / `.tar.gz` (Linux, macOS `Transfera.app`),
   - computes `SHA256SUMS`,
   - creates the GitHub Release with the changelog section as body.
7. Check the result: `gh release view vX.Y.Z`.

## Re-running a release

If a build fails after the tag was pushed, fix the problem on `main`, then either move the tag
(`git tag -f vX.Y.Z && git push -f origin vX.Y.Z`) or start the workflow manually from the
*Actions* tab with the `tag` input (it checks out that tag).

## Versioning

[Semantic Versioning](https://semver.org/): while in `0.x`, minor bumps may contain breaking
changes to configuration formats; such changes must be called out in the changelog.
