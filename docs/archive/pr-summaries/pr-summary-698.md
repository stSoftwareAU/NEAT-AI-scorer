# PR Summary — Issue #698

## Summary

Replaced the yanked `pin-project-lite` 0.2.18 in `Cargo.lock` with 0.2.19,
using `cargo update -p pin-project-lite --precise 0.2.19`. Only that package's
version and checksum lines change. `serde_json` stays at 1.0.157, as the issue
asks. A `### Security` entry in `CHANGELOG.md` records the bump. `cargo audit`
now passes on the branch lockfile; on the Develop lockfile it flags
`pin-project-lite 0.2.18` as yanked. Merging and the default-branch check
happen after this run. Part of #698.

## Spec

### Intent and Rationale

- crates.io yanked 0.2.18. Cargo's own `--precise` update is the smallest
  native fix: it moves one package and adds no new mechanism.

### Essential Design Decisions

- The bump is scoped to the one package (`-p`), not a bare `cargo update`, so
  no unrelated crate moves. `Cargo.toml` and its feature flags are untouched.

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
  no other package needed a transitive change.

## Evidence

The change is to dependencies and the lockfile only; no code, CLI or UI
changes. The lockfile diff:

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
  mechanisms — evidence: `Cargo.lock` (only the `pin-project-lite` entry
  changes, made with `cargo update -p pin-project-lite --precise 0.2.19`) —
  reviewer: met
- **met** — Verify actual resolved lockfile(s), registry status and release
  age. Preserve existing feature flags, especially numerical/JSON features
  where applicable — evidence: `Cargo.lock` resolves 0.2.19. The crates.io API
  shows `yanked: false`, published 2026-12-02, and the same checksum as the
  lockfile. `cargo audit` on the branch reports no yanked crate. `Cargo.toml`
  is untouched, so feature flags are unchanged, and `serde_json` stays at
  1.0.157 — reviewer: met
- **met** — Run existing pre-merge quality checks, cargo audit, locked
  builds/tests and relevant numerical/serialization regression tests. No new
  deployment gates or scanner bypasses — evidence: `./quality.sh` passed;
  `cargo build --locked --workspace` passed; `cargo test --locked --workspace`
  passed 682, failed 0, including `cost_parity`, `cohort_parity`,
  `compaction_score_parity` and `memetic_creature_parse`; `cargo audit` exits
  0 with no warnings on the branch and flags yanked 0.2.18 on Develop; no gate
  or scanner config changed (see Test Plan) — reviewer: met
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
  `docs/archive/pr-summaries/pr-summary-698.md:122` ("serialization" in the
  summary's own prose) — reason: fixed in this diff ("serialisation"; the
  criterion quotes keep the issue's spelling).
- **violation** — CONTRIBUTING.md "Pull request workflow" step 4 requires a
  `CHANGELOG.md` entry under `## [Unreleased]` — evidence: `Cargo.lock:893` —
  reason: fixed in this diff (`CHANGELOG.md:106-109`, `### Security` entry).
- **violation** — CONTRIBUTING.md step 5 requires a PR summary at
  `docs/archive/pr-summaries/pr-summary-<issue>.md` — evidence:
  `Cargo.lock:893` — reason: fixed in this diff (this file).
- **clean** — Checks the reviewer found compliant:
  - changelog placement and wording;
  - one PR summary at the right path;
  - dependency policy: native `cargo update -p … --precise`, registry source
    only, `Cargo.toml`, `neat-core` pin and feature flags untouched, 24-hour
    quarantine respected;
  - no `.github/workflows/` change;
  - Performance Task Workflow not applicable, no tests needed, no diagrams;
  - codespell clean, markdownlint `MD013` off.

## Test Plan

No tests were added or modified. A lockfile bump adds no behaviour that needs
a new test, and the existing suites cover the dependency graph.

- `./quality.sh < /dev/null` on commit `ba189b2` (the lockfile change) passed
  with `✅ All quality checks passed!`.
- The only later commit changes `CHANGELOG.md`. On that change, markdownlint
  reported 0 issues and codespell was clean.
- `cargo build --locked --workspace` passed.
- `cargo test --locked --workspace < /dev/null`: 682 passed, 0 failed. This
  covers the library tests and every integration test. The numerical and
  serialisation regression suites in it include `cost_parity`,
  `cohort_parity`, `cohort_parity_workers`, `compaction_score_parity`,
  `gpu_multi_score_parity`, `if_tree_parity`, `memetic_creature_parse`,
  `memetic_wire_forms_scoring` and `scorer_smoke`.
- `cargo audit` (cargo-audit 0.23.0, installed for this run under `/tmp`,
  RustSec advisory-db commit `35cac1c50`, 1629 advisories):
  - Branch `Cargo.lock`: exit 0 with no warnings across 185 crates.
  - Develop `Cargo.lock`, for comparison: `Crate: pin-project-lite`,
    `Version: 0.2.18`, `Warning: yanked`.
