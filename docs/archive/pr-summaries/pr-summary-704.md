# PR Summary — Issue #704

## Summary

Replaced the yanked `serde`, `serde_core` and `serde_derive` 1.0.229 in
`Cargo.lock` with 1.0.230. The change came from
`cargo update -p serde --precise 1.0.230`, and only the version and checksum
lines of those three packages changed. `rust_scorer/Cargo.toml` is unchanged:
`serde = "1"` already allows 1.0.230. A `### Security` entry in `CHANGELOG.md`
records the bump. Closes #704.

The branch also carries the family-sync move of the `neat-core` pin from
`v0.39.0` to `v0.44.1` (and the matching `rust_scorer` 1.1.121 → 1.1.122
version bump). That pin move crossed five breaking `neat-core` minors, which
failed CI (the neat-core breaking-bump gate and the bats gate test), so this
PR also acknowledges them: `neat-core.expected-version` is now `0.44.1`, and
`neat-core` 0.43.0's refusal of the retired `MEAN` squash is handled in four
tests (see Test Plan). The README and AGENTS.md now say plainly that `MEAN`
(and the earlier-retired `HYPOT` / `HYPOTv2`) creatures are refused by
`neat-core` at compile time and are no longer scored — a compile error, not a
GPU or cohort hostability fallback.

Governing issue: #704, whose body now quotes the upstream `MEAN` retirement
requirement (stSoftwareAU/NEAT-AI-core#977) verbatim.

## Spec

### Intent and Rationale

- crates.io yanked serde 1.0.229. A non-yanked compatible release exists, so
  the issue's first option applies: replace the version rather than qualify
  it for retention. Cargo's own `--precise` update is the smallest native fix.
  PR #699 used the same approach for `pin-project-lite` (Issue #698).

### Essential Design Decisions

- The bump is scoped to one package (`-p serde`), not a bare `cargo update`.
  `serde_core` and `serde_derive` followed because serde requires them at the
  same version. No other crate moved.
- `deny.toml` is unchanged. Making cargo-deny reject yanked crates was not
  asked for, and it would turn any future upstream yank into an unrelated red
  gate.

### Undiscoverable Facts

- Governing requirement for the `MEAN` test changes, quoted verbatim in the
  body of #704 and sourced from stSoftwareAU/NEAT-AI-core#977 ("Reject the MEAN squash on load (phase 2 of
  #975)"): "Stop recognising the name `MEAN` in `parse_squash_name` (it becomes
  `CreatureError::UnknownSquash`, as HYPOT did in #830), and reject squash code
  37 when a compiled network is built (as #831 did for 35 and 36)."

- Intent revalidation: review — reviewed Develop@5a7e1b72c1d0 — since
  2026-12-14T21:35:57Z (issue opened) — 4 overlapping, 0 cited by an owner, 0
  delivered by this issue. Classification: **actionable**. The four commits
  (`738458d`, `0bbd10a`, `009fc83`, `2af6516` / #701) moved the `neat-core`
  pin and wgpu. Develop's `Cargo.lock` still resolved serde 1.0.229 at
  `5a7e1b7`, so none of them delivers this change.
- crates.io index and API, checked 15 December 2026:
  - serde, serde_core and serde_derive 1.0.229 are each `yanked: true`, with
    no yank message. 1.0.230 of each is `yanked: false`.
  - 1.0.230 was published 2026-12-08T22:29Z, past the 24-hour quarantine
    (`bump-deps.sh`, `VIBE_BUMP_QUARANTINE_HOURS`).
  - The index checksums of 1.0.230 match the new lockfile:
    - serde `8437a8b4…f7a9`
    - serde_core `10d1b8f4…9d28`
    - serde_derive `b0ae7ca7…fb85e`
- The `cargo audit` CI job the issue links reported no vulnerability for the
  three crates, only that they were yanked.

## Evidence

The change is to dependencies and the lockfile only. There are no code, CLI
or UI changes.

- **Yank scan.** A throwaway script checked every registry package in
  `Cargo.lock` (189 entries) against the crates.io sparse index:
  - On the `origin/Develop` lockfile it found three yanked versions, all
    `1.0.229`: `serde`, `serde_core` and `serde_derive`.
  - On this branch it found none.
- **cargo-deny.** `cargo deny check` reports
  `advisories ok, bans ok, licenses ok, sources ok`.

```mermaid
flowchart LR
    A["serde / serde_core / serde_derive 1.0.229 (yanked)"] -->|"cargo update -p serde --precise 1.0.230"| B["1.0.230 (not yanked, 2026-12-08)"]
```

## Test Plan

- `cargo test --workspace --no-fail-fast` against `neat-core` v0.44.1 passed
  with 0 failed. Before the test edits below it had 3 unit failures and 3
  integration-test failures, all from `MEAN` being refused by core.
- `neat-core` 0.43.0 refuses the `MEAN` squash (by name at `compile_creature`,
  by code 37 at network build) and 0.44.0 deletes `SquashType::Mean`. Six tests
  used `MEAN` as their "unhosted aggregate" example. Per CODING-STANDARDS TDD
  rule 3:
  - **Obsolete base behaviour:** a `MEAN` creature compiled and was then
    rejected by the GPU pre-flight (`UnsupportedSquash`) or the cohort planner.
  - **Remaining behaviour:** core refuses `MEAN` at `compile_creature`, so it
    never reaches either path; the GPU pre-flight treats a compile failure as
    "not a hostability question" and defers to the scoring path. The typed
    `GpuPrepareError::UnsupportedSquash` rejection is unchanged for any code
    above 34.
  - **Covering tests:**
    - `rust_scorer/src/gpu/forward_mse_batched.rs::tests::build_batched_network_data_rejects_unsupported_squash`,
      `::build_batched_network_data_rejects_remaining_aggregate_squashes` and
      `::build_batched_network_data_accepts_constant_neuron` now use code 38
      (the first unassigned code) instead of 37.
    - `rust_scorer/tests/gpu_preflight_tdd.rs::preflight_defers_a_retired_squash_to_the_scoring_path`
      replaces `preflight_returns_typed_error_for_unsupported_squash`.
    - `rust_scorer/tests/if_tree_parity.rs::retired_aggregate_is_refused_at_compile_not_scored`
      replaces `unsupported_aggregate_fails_closed_to_cpu`.
    - `rust_scorer/tests/cohort_parity.rs::unhostable_cohorts_are_refused_before_scoring`
      now asserts core refuses the `MEAN` member instead of the cohort planner.
- Docs: `README.md` (GPU aggregate coverage, IF parity contract and its
  diagram, cohort hostability) and `AGENTS.md` (GPU plumbing, cohort scoring)
  now distinguish retired names refused at compile time from real hostability
  fallbacks (`squash_supported` above code 34, the cohort planner's remaining
  rules).
- `./scripts/check-neat-core-version.sh` passes against the `0.44.1` baseline,
  and `bats tests/scripts` reports 0 failures.
- `cargo fmt --check` passes. The serde bump itself still adds no tests: the
  lockfile is the change.

Not done or not checked:

- `cargo audit` is not installed in this container, so it was not run here.
  The sparse-index scan above stands in for its yanked check, and CI's
  `cargo audit` job runs on the PR.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
