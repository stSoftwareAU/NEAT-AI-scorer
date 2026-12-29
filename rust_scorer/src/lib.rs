//! Library surface for `rust_scorer` so external targets (Criterion benches,
//! integration tests) can call the same hot paths the CLI uses.
//!
//! Since Issue #475 the CLI binary is a thin shim over [`cli::main`]: `src/main.rs`
//! links this library rather than declaring its own `mod ...;` tree. One copy
//! of every module means the shipped binary cannot drift from the code benches
//! and integration tests exercise, and `dead_code` is armed crate-wide instead
//! of being blanket-suppressed for a duplicate bin-side compilation.
//!
//! Issue #36 — Criterion benchmark infrastructure.

// Crate-level rustc lint hardening (Issue #274). `missing_docs` is scoped to
// the library surface here rather than in `[workspace.lints.rust]` so the
// doc-noisy binary targets are not forced to document every internal item.
// Enforces doc discipline on the public API this crate exposes to benches and
// integration tests.
#![warn(missing_docs)]

#[cfg(feature = "cli")]
pub mod bench_support;
#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "cli")]
pub mod cohort;
#[cfg(feature = "cli")]
pub mod cohort_fixture;
#[cfg(feature = "cli")]
pub mod compaction_parity;
pub mod corpus_guard;
pub mod cost;
pub mod creature_width;
#[cfg(feature = "cli")]
pub mod dual_role_fixture;
#[cfg(feature = "cli")]
pub mod ensemble;
#[cfg(feature = "cli")]
pub mod env_tuning;
#[cfg(feature = "cli")]
pub mod fixture_json;
#[cfg(feature = "cli")]
pub mod gpu;
#[cfg(feature = "cli")]
pub mod host_report;
#[cfg(feature = "cli")]
pub mod host_resources;
#[cfg(feature = "cli")]
pub mod if_tree_fixture;
#[cfg(feature = "cli")]
pub mod multi_score;
pub mod one_creature;
#[cfg(feature = "cli")]
pub mod prod_fixture;
#[cfg(feature = "cli")]
pub mod racing_stdio;
#[cfg(feature = "cli")]
pub mod read_tuning;
pub mod sampling;
#[cfg(feature = "cli")]
pub mod scoring;
#[cfg(feature = "cli")]
pub mod shallow_fixture;
#[cfg(feature = "cli")]
pub mod signal_exit;
pub mod stream_io;
#[cfg(feature = "cli")]
pub mod stream_score;
