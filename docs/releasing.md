# Releasing intervalues

This crate is published to crates.io as `intervalues`. Releases are prepared
from `main`; the current CI workflow builds and tests pushes and pull requests,
but does not publish releases.

## Prepare a release

1. Choose the next version according to Semantic Versioning. The planned next
   release is `0.4.0`; it includes breaking collection API changes, so do not
   release those changes as a patch version.
2. Update the version in `Cargo.toml`. Run Cargo commands that resolve the
   package and review the resulting `Cargo.lock` change.
3. Move the relevant entries from `[Unreleased]` in `CHANGELOG.md` to a
   versioned heading such as `## [0.4.0] - YYYY-MM-DD`, then leave a fresh
   `[Unreleased]` section at the top.
4. Ensure the release commit is on `main` and review the complete diff,
   including package metadata and changelog.

## Validate the release candidate

Run these checks from the repository root:

```sh
cargo fmt --all -- --check
cargo test --all-targets --locked
cargo test --doc --locked
cargo clippy --all-targets -- -D warnings
cargo package --list
cargo publish --dry-run --locked
```

For dependency maintenance, update within the declared MSRV where possible:

```sh
cargo update --config 'resolver.incompatible-rust-versions="fallback"'
```

Then run the tests on both the MSRV and stable toolchains. Review dependency
changes rather than accepting unrelated major-version migrations.

The crate's MSRV is Rust 1.71.0, recorded as `rust-version = "1.71"` in
`Cargo.toml`. CI tests the MSRV and stable toolchains. If performance results
are relevant to the release, also run the reproducible benchmark documented in
the repository roadmap:

```sh
cargo run --release --example benchmark_combine
cargo run --release --example benchmark_lookup
```

Review the packaged file list and dry-run output. Confirm that the README,
changelog, license files, source, and examples are present and that the package
builds without relying on untracked files. These commands validate packaging;
they do not publish the crate.

## Publish and verify

After review and release approval, create and push a matching `vX.Y.Z` Git tag
(for example, `v0.4.0`) on the validated release commit. Publish from that
tagged commit:

```sh
cargo publish --locked
```

Create a GitHub release for the tag with the corresponding changelog notes.
Then verify that the version is available on crates.io and that docs.rs has
built its documentation. Keep publishing separate from routine CI and do not
publish from an unreviewed working tree.

If the Python wrapper adopts the new crate release, update its Rust dependency
only after the published version is available, then run its Rust-enabled,
fallback, and release-wheel parity checks.
