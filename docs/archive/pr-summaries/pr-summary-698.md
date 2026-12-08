# PR Summary — Issue #698

## Summary

Replaced the yanked `pin-project-lite` 0.2.18 in `Cargo.lock` with 0.2.19,
using `cargo update -p pin-project-lite --precise 0.2.19`. In that targeted update only
that package's version and checksum lines change. `serde_json` stays at 1.0.157, as the issue
asks. A `### Security` entry in `CHANGELOG.md` records the bump. `cargo audit`
passed on the lockfile of the targeted fix (`ba189b2`); on the Develop lockfile
it flags `pin-project-lite 0.2.18` as yanked.

Two automated family-sync commits then landed on this branch, as the
repository's `family-sync` and auto-format jobs require on every PR. They are
separate from the targeted fix: `349aacd` moved the `neat-core` pin in
`rust_scorer/Cargo.toml` from tag `v0.31.8` to `v0.31.10`, which also adds a
`neat-compact-f32` 0.31.10 entry to `Cargo.lock` (a new dependency of
`neat-core`); `73ded27` applied rustfmt and re-synced the `neat-core` lock
entry; `efa5c12` auto-bumped the `rust_scorer` version to 1.1.117. Merging and the default-branch check
happen after this run. Part of #698.

## Spec

### Intent and Rationale

- crates.io yanked 0.2.18. Cargo's own `--precise` update is the smallest
  native fix: it moves one package and adds no new mechanism.

### Essential Design Decisions

- The bump is scoped to the one package (`-p`), not a bare `cargo update`, so
  no unrelated crate moves in the targeted fix. Feature flags are untouched.
The `neat-core` pin move is not part of that fix: `scripts/family-pins.sh`
moves it to core's newest release on every PR, and it is kept as required.

### Undiscoverable Facts

- Intent revalidation: clear — reviewed Develop@00734b0403a1 — since
  2026-12-08T20:06:25Z (issue opened) — 0 overlapping, 0 cited by an owner, 0
  delivered by this issue. Classification: **actionable**.
- crates.io API, checked 8 December 2026:
  - 0.2.19 is not yanked. It was published 2026-12-02T16:29:14Z, six days
    earlier, so it is past the 24-hour quarantine.
  - Its checksum is
    `f120c8d5021b34abd2f2ffd7ee96687cbcd6c54a3e68d86b6169f4a5cd480ffe`, which
    matches the lockfile.
  - 0.2.14 to 0.2.18 are all yanked.
- `pin-project-lite` comes in only through `futures-util` (`Cargo.lock`), so
  no other package needed a transitive change for the targeted fix.

## Evidence

The change is to dependencies and the lockfile only; no code, CLI or UI
changes. The targeted lockfile diff (`ba189b2`):

```diff
 name = "pin-project-lite"
-version = "0.2.18"
+version = "0.2.19"
-checksum = "c938015719552d665fd0553b90d96cd7ff58e83e4c061ca99e6bb78865a72752"
+checksum = "f120c8d5021b34abd2f2ffd7ee96687cbcd6c54a3e68d86b6169f4a5cd480ffe"
```

## Acceptance Criteria

<!-- vibe-spec-review inputs="diff+issue-body" -->

- **met** — Use native Cargo resolution to update only the affected
  dependencies and required transitive changes; no unrelated upgrades or new
  mechanisms — evidence: in the targeted fix (`ba189b2`) only the
  `pin-project-lite` entry of `Cargo.lock` changes, made with
  `cargo update -p pin-project-lite --precise 0.2.19`. The later family-sync
  commits (`349aacd`, `73ded27`) move the `neat-core` pin to v0.31.10 and add
  `neat-compact-f32` 0.31.10 to `Cargo.lock`; they are required routine
  maintenance, not part of the fix — reviewer: met
- **met** — Verify actual resolved lockfile(s), registry status and release
  age. Preserve existing feature flags, especially numerical/JSON features
  where applicable — evidence: `Cargo.lock` resolves 0.2.19. The crates.io API
  shows `yanked: false`, published 2026-12-02, and the same checksum as the
  lockfile. `cargo audit` on the targeted-fix lockfile (`ba189b2`) reports no
  yanked crate; it was not re-run on the post-sync graph (see Test Plan).
  The targeted fix leaves every `Cargo.toml` untouched; the sync and automated
  commits change only the `neat-core` tag and the `rust_scorer` `version`
  (1.1.116 to 1.1.117) in `rust_scorer/Cargo.toml`, so feature flags are
  unchanged, and `serde_json` stays at
  1.0.157 with its `float_roundtrip` feature — reviewer: met
- **met** — Run existing pre-merge quality checks, cargo audit, locked
  builds/tests and relevant numerical/serialization regression tests. No new
  deployment gates or scanner bypasses — evidence: on the final dependency
  graph (head `73ded27`, `neat-core` 0.31.10) `cargo build --locked
  --workspace` passed and `cargo test --locked --workspace` passed 682,
  failed 0, including `cost_parity`, `cohort_parity`, `compaction_score_parity`
  and `memetic_creature_parse`; `./quality.sh` and `cargo audit` (exit 0, no
  warnings) were run on the targeted-fix commit `ba189b2` and not re-run on
  the post-sync graph; no gate or scanner config changed (see Test Plan) —
  reviewer: met
- **missing** — Merge the focused fix when green; close only when the default
  branch resolves eligible fixed versions — reviewer: missing — reason: this
  run may not merge or close; the worker arms auto-merge, and #698 stays open
  until Develop's `Cargo.lock` resolves `pin-project-lite` 0.2.19 or later

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

The repository has no `CODING-STANDARDS.md`; the reviewer judged the diff
against `CONTRIBUTING.md`, where the project rules live.

- **violation** — CONTRIBUTING.md "Coding standards" asks for Australian
  English in documentation — evidence:
  an earlier draft of this summary ("serialization" in its own prose) — reason: fixed in this diff ("serialisation"; the
  criterion quotes keep the issue's spelling).
- **violation** — CONTRIBUTING.md "Pull request workflow" step 4 requires a
  `CHANGELOG.md` entry under `## [Unreleased]` — evidence: `Cargo.lock:898` —
  reason: fixed in this diff (`CHANGELOG.md:106-111`, `### Security` entry).
- **violation** — CONTRIBUTING.md step 5 requires a PR summary at
  `docs/archive/pr-summaries/pr-summary-<issue>.md` — evidence:
  `Cargo.lock:898` — reason: fixed in this diff (this file).
- **clean** — Checks the reviewer found compliant:
  - changelog placement and wording;
  - one PR summary at the right path;
  - dependency policy: native `cargo update -p … --precise`, registry source
    only, feature flags untouched, 24-hour quarantine respected; the
    `neat-core` pin move comes from the required family sync, not the fix;
  - no `.github/workflows/` change;
  - Performance Task Workflow not applicable, no tests needed, no diagrams;
  - codespell clean, markdownlint `MD013` off.

## Test Plan

No tests were added or modified. A lockfile bump adds no behaviour that needs
a new test, and the existing suites cover the dependency graph.

- `./quality.sh < /dev/null` on commit `ba189b2` (the targeted lockfile
  change, `neat-core` still 0.31.8) passed with `✅ All quality checks passed!`.
  It was not re-run on the post-sync graph.
- `CHANGELOG.md` (`9986fda`) was checked with markdownlint (0 issues) and
  codespell (clean).
- Final dependency graph: head `73ded27` (`neat-core` 0.31.10, plus
  `neat-compact-f32` 0.31.10; later commits on this branch change only
  documentation). Run in this response:
  - `cargo build --locked --workspace` passed.
  - `cargo test --locked --workspace < /dev/null`: 682 passed, 0 failed
    (sum of every `test result` line). This covers the library tests and every integration test. The numerical and
  serialisation regression suites in it include `cost_parity`,
  `cohort_parity`, `cohort_parity_workers`, `compaction_score_parity`,
  `gpu_multi_score_parity`, `if_tree_parity`, `memetic_creature_parse`,
  `memetic_wire_forms_scoring` and `scorer_smoke`.
- `cargo audit` (cargo-audit 0.23.0, installed earlier under `/tmp`,
  RustSec advisory-db commit `35cac1c50`, 1629 advisories), run on the
  targeted-fix lockfile only; cargo-audit is not installed for the response
  run, so the post-sync graph was not re-audited:
  - Lockfile at `ba189b2`: exit 0 with no warnings across 185 crates.
  - Develop `Cargo.lock`, for comparison: `Crate: pin-project-lite`,
    `Version: 0.2.18`, `Warning: yanked`.
