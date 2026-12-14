# NEAT-AI-core #964 phase 2: `Default`-based export literals

## Summary

Phase 2 of the three-phase flow for the `frozen` field (NEAT-AI-core issue
`#964`). Advanced the `neat-core` pin from v0.31.10 to v0.38.2, which derives
`Default` on `NeuronExport` and `SynapseExport` (NEAT-AI-core #969), and
migrated all 18 `NeuronExport` / `SynapseExport` struct literals to end with
`..Default::default()` so they keep compiling when the `frozen` field lands.

## Changes

- `scripts/family-pins.sh` moved the `neat-core` git-tag pin in
  `rust_scorer/Cargo.toml` to v0.38.2 and updated `Cargo.lock`.
- All 18 struct literals across `rust_scorer/src/scoring.rs`,
  `rust_scorer/src/cost.rs`, `rust_scorer/src/perturb.rs`,
  `rust_scorer/src/creature_width.rs` and
  `rust_scorer/tests/input_output_width_guard.rs` (including doctest examples)
  gained `..Default::default()`. Each enclosing function carries
  `#[allow(clippy::needless_update)]` because the update is a no-op until the
  `frozen` field exists.
- `neat-core.expected-version` acknowledges the 0.31.1 → 0.38.2 pin jump. None
  of the intervening breaking minors removes a scorer-called API.
- Pin-advance fallout: the GPU unsupported-squash test now exercises only MEAN
  (code 37), because core 0.33.0 rejects the retired HYPOT/HYPOTv2 codes 35/36
  at load.

## Validation

- `cargo check --workspace --all-targets`: clean.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings
  -D clippy::filter_next -D clippy::collapsible_if`: clean.
- `cargo test --workspace --all-features -- --test-threads=2`: 682 passed.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`: clean.
- `./scripts/check-neat-core-version.sh`: OK (0.38.2 matches baseline).
- `./quality.sh < /dev/null`: recorded in the PR.
