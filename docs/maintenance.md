# Repository maintenance

GitHub (`debruijn/intervalues_rust`, local remote `origin`) is the CI host.
Submit changes through topic branches and pull requests to `main`.
The GitHub sync workflow mirrors pushed refs and deletions to GitLab using
`TARGET_TOKEN`. After work on another device, compare both hosts before
syncing; reconcile unique commits rather than forcing one host over the other.

## Toolchains and dependencies

`Cargo.toml` declares Rust 1.83 as the MSRV. CI tests Rust 1.83.0 and stable,
and stable runs formatting and Clippy. These toolchains are explicitly
selected in CI rather than depending on the runner's preinstalled Rust.
No Python interpreter or Python environment is required for this crate.

Commit `Cargo.lock` and use `--locked` for build, test, and release validation.
For intentional dependency updates, use the MSRV-aware Cargo update command
in [releasing](releasing.md), review the lockfile changes, and validate both
toolchains. Review any future MSRV increase as a supported-version change.

`defaultmap` 0.7 requires `derive_more` 2, whose earliest stable release
requires Rust 1.75; the locked version requires 1.81. Cargo's MSRV-aware
resolver may still select an incompatible version when no compatible version
satisfies a requirement, so verify builds with the MSRV rather than relying
on resolver output alone.
The lockfile is resolved with Rust 1.83-aware fallback; the current update
also selects older WASI dependencies compatible with that minimum. Locked
packages for optional or other-target dependencies may not be built by the
standard host test suite.
The demonstration uses `rand` 0.9: its seeded inputs differ from rand 0.8,
so compare workloads within the same dependency version. Rand 0.10 requires
Rust 1.85 and is not compatible with this repository's current MSRV.

## GitHub Actions

Linux jobs use `ubuntu-24.04`. External actions are pinned to verified full
commit SHAs with version comments. Use the same Rust setup action as the
Python wrapper; it manages toolchain installation and dependency caching.
Routine CI and mirror jobs have read-only repository permissions.

Review hosted CI after action or runner changes; local checks do not verify
runner behavior, mirror credentials, or hosting settings.

## Releases

Keep the existing `vMAJOR.MINOR.PATCH` tag convention and the reviewed manual
crates.io publication process in [releasing](releasing.md). The Python wrapper
uses numeric tags without `v`; this is a documented historical exception,
not a reason to rewrite tags. Routine CI must not publish crates.
