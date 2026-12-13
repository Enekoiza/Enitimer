# EniTimer

Countdown and alarm app for Windows and macOS, written in Rust with eframe/egui.

## Commands

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo build --release   # target/release/enitimer(.exe), portable
```

## Conventions

- The user interface is in Spanish (Spain). Code, comments, commits and docs are
  in English.

## Platforms

Everything that depends on the operating system is in `src/platform/`:
`windows/` (registry, toasts, session lock, `PlaySound`) and `unix/` (macOS: lock
file and socket, launch agent, `afplay`, `osascript`). `platform.rs` exposes the
one being built under the same names, so the rest of the code never uses `cfg`.
Windows-only dependencies are under `[target.'cfg(windows)'.dependencies]`. A
change to one system's module cannot be compiled on the other, so CI runs on
both.

## Releases

The maintainer chooses the version. Do not change `version` in `Cargo.toml`
unless asked to.

1. In the pull request, raise `version` in `Cargo.toml` and run `cargo build`
   so that `Cargo.lock` follows. The pull request runs
   `.github/workflows/ci.yml` (fmt, clippy, tests), which must pass before
   merging.
2. Merge it into `master`.
3. `.github/workflows/release.yml` tests and builds on each system, and
   publishes release `vX.Y.Z` with `EniTimer.exe`, `EniTimer-macos-arm64` and
   `EniTimer-macos-x64` attached. It is a draft until all three are there.

A merge that leaves the version unchanged publishes nothing.

- The version is `major.minor.patch` and must be higher than the last release;
  the release workflow fails otherwise.
- Do not create tags or releases by hand.

## In-app updates

"Buscar actualizaciones" in the settings panel reads the latest GitHub release.
It installs it only if its version is higher, the asset is the one named for the running system (see `ASSET` in `src/update.rs`) and the download matches the size and SHA-256 GitHub reports.
Installed copies depend on the asset name and the repository path, so changing
either strands them. Development builds cannot update themselves.

Releases are not signed: whoever can publish a release can run code on every
copy that updates.
