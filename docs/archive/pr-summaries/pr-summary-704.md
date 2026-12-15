# PR Summary — Issue #704

## Summary

Replaced the yanked `serde`, `serde_core` and `serde_derive` 1.0.229 in
`Cargo.lock` with 1.0.230. The change came from
`cargo update -p serde --precise 1.0.230`, and only the version and checksum
lines of those three packages changed. `rust_scorer/Cargo.toml` is unchanged:
`serde = "1"` already allows 1.0.230. A `### Security` entry in `CHANGELOG.md`
records the bump. Closes #704.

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

- No test was added or edited. The lockfile is the change, and the existing
  workspace build and tests exercise every serde derive and serde_json path
  against 1.0.230.
- `cargo build --workspace --locked` and `cargo test --workspace --locked`
  passed with 0 failed.
- `./quality.sh < /dev/null` passed on commit `62fa62d`, ending
  `✅ All quality checks passed!`. The gate runs fmt, clippy, the tests, the
  docs, cargo-deny and the release build.

Not done or not checked:

- `cargo audit` is not installed in this container, so it was not run here.
  The sparse-index scan above stands in for its yanked check, and CI's
  `cargo audit` job runs on the PR.
- No other risk remains.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
