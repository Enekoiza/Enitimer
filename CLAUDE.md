# EniTimer

Countdown and alarm app for Windows, written in Rust with eframe/egui.

## Commands

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo build --release   # target/release/enitimer.exe, portable
```

## Conventions

- The user interface is in Spanish (Spain). Code, comments, commits and docs are
  in English.

## Releases

The maintainer chooses the version. Do not change `version` in `Cargo.toml`
unless asked to.

1. In the pull request, raise `version` in `Cargo.toml` and run `cargo build`
   so that `Cargo.lock` follows. The pull request runs
   `.github/workflows/ci.yml` (fmt, clippy, tests), which must pass before
   merging.
2. Merge it into `master`.
3. `.github/workflows/release.yml` tests, builds and publishes release
   `vX.Y.Z` with `EniTimer.exe` attached.

A merge that leaves the version unchanged publishes nothing.

- The version is `major.minor.patch` and must be higher than the last release;
  the release workflow fails otherwise.
- Do not create tags or releases by hand.

## In-app updates

"Buscar actualizaciones" in the settings panel reads the latest GitHub release.
It installs it only if its version is higher, the asset is named
`EniTimer.exe` and the download matches the size and SHA-256 GitHub reports.
Installed copies depend on the asset name and the repository path, so changing
either strands them. Development builds cannot update themselves.

Releases are not signed: whoever can publish a release can run code on every
copy that updates.
