# PR Summary — Issue #698

## Summary

Replaced the yanked `pin-project-lite` 0.2.18 in `Cargo.lock` with 0.2.19,
using `cargo update -p pin-project-lite --precise 0.2.19`. Only that package's
version and checksum lines change. `serde_json` stays at 1.0.157, as the issue
asks. A `### Security` entry in `CHANGELOG.md` records the bump. `cargo audit`
and the post-merge default-branch check have not run yet; they run on this PR
and at merge. Part of #698.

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
  lockfile. `Cargo.toml` is untouched, so feature flags are unchanged, and
  `serde_json` stays at 1.0.157 — reviewer: partial — reason: the reviewer
  could not see the registry and age check from the diff. That check was run
  here (see Undiscoverable Facts).
- **partial** — Run existing pre-merge quality checks, cargo audit, locked
  builds/tests and relevant numerical/serialization regression tests. No new
  deployment gates or scanner bypasses — evidence:
  - `./quality.sh` passed in full, including the cargo-deny check
    (`advisories ok, bans ok, licenses ok, sources ok`), the workspace tests
    and the release build.
  - `cargo build --locked --workspace` passed.
  - `cargo test --locked --workspace --lib` passed: 402 passed, 0 failed.
  - No gate or scanner config changed.

  reviewer: partial — reason: CI not yet verified — remaining:
  merge-verification-only. `cargo-audit` is not installed on this host. The
  PR-time `.github/workflows/cargo-audit.yml` job runs it.
- **partial** — Merge the focused fix when green; close only when the default
  branch resolves eligible fixed versions — evidence: the change is focused, a
  two-line lockfile change plus a changelog entry — reviewer: partial —
  reason: awaiting code review — remaining: merge-verification-only. Merging
  is the worker's or the owner's call, not this run's. The reviewer said this
  criterion is not assessable from the diff.

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

- **violation** — CONTRIBUTING.md "Pull request workflow" step 4 requires a
  `CHANGELOG.md` entry under `## [Unreleased]` — evidence: `Cargo.lock:893` —
  reason: fixed in this diff (`CHANGELOG.md` `### Security` entry).
- **violation** — CONTRIBUTING.md step 5 requires a PR summary at
  `docs/archive/pr-summaries/pr-summary-<issue>.md` — evidence:
  `Cargo.lock:893` — reason: fixed in this diff (this file).
- **clean** — Checks the reviewer found compliant:
  - registry source allowed by `deny.toml` `[sources]`, with no new git source
    or advisory ignore;
  - `Cargo.toml` and the `neat-core` pin untouched;
  - no `.github/workflows/` change;
  - no test files changed;
  - review-enforced rules checked: Australian English, the positional CLI
    contract, real-behaviour tests, the `.codespellrc` rule and Mermaid-only
    diagrams.

## Test Plan

No tests were added or modified. A lockfile bump has no new behaviour to pin,
and the existing suites cover the dependency graph.

- `./quality.sh < /dev/null` on commit `ba189b2` (the lockfile change): passed
  with `✅ All quality checks passed!`.
- The only later commit changes `CHANGELOG.md`. On that change, markdownlint
  reported 0 issues and codespell was clean.
- `cargo test --locked --workspace --lib`: 402 passed, 0 failed.
- `cargo audit` was not run locally because the binary is not installed on
  this host; CI's `cargo-audit.yml` runs it on the PR.
