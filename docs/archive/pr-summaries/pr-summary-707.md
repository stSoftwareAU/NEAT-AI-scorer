# PR Summary — Issue #707

## Summary

`EnsembleStats::add_record` (`rust_scorer/src/ensemble.rs`) used to build a
fresh `m`-element `Vec<f64>` of member outputs for every record. It now reuses
one private scratch row owned by the `EnsembleStats`. Each Rayon partition of
the statistics fold in `score_from_creature_dir_ensemble` already owns one
`EnsembleStats`, so a partition now allocates that row once. The public API,
the arithmetic order and the merge order are unchanged, and the results are
bit-identical.

The PR also adds:

- differential tests against a verbatim copy of the pre-change accumulator;
- the `ensemble_bench` release benchmark;
- an `ensemble_score_from_creature_dir` Criterion group;
- the recorded evidence in `docs/performance-baseline.md`;
- a CHANGELOG entry;
- an acknowledgement of the neat-core 0.46.12 pin in `neat-core.expected-version`
  (baseline 0.44.1 → 0.46.12), which the family-sync pin move required for the
  version gate to pass. No scorer code changed for it.

Closes #707.

## Spec

### Intent and Rationale

- Per-record `malloc`/`free` on 8 Rayon threads dominated the legacy fold: up
  to 124× slower than the reused row in isolation.
- A field on `EnsembleStats` gives each partition one scratch row with no
  signature change. An extra `&mut` scratch parameter would have changed the
  public `add_record` contract.

### Essential Design Decisions

- `legacy.rs` (`rust_scorer/src/bin/ensemble_bench/legacy.rs`) is the
  pre-change accumulator, kept verbatim as benchmark code. The differential
  tests include it via `#[path]` as their oracle. It must stay unoptimised.
- Inline storage (`smallvec`) was not adopted, and no dependency was added. The
  reused heap row already removes every per-record allocation, so inline
  storage could only save one allocation per partition per chunk. It would also
  bring a spill path above its inline capacity. This was argued, not measured.
- Reuse is per partition per chunk: each chunk still builds fresh partials, as
  before. Allocations scale with chunks × partitions, not with records.
- The repository's Performance Task Workflow asks for Criterion evidence at
  `BENCH_SCORING_BYTES=200000000`. The issue asks for a record-count sweep.
  This PR provides both.

### Undiscoverable Facts

- Intent revalidation: clear — reviewed Develop@e64aad47a1c8 — since 2026-12-17T23:21:18Z (issue opened) — 0 overlapping, 0 cited by an owner, 0 delivered by this issue. Classification: **actionable**.
- The "before" figures come from a temporary detached worktree of base
  `e64aad4`, built into a separate target directory. `ensemble_bench/` and the
  same `benches/scoring.rs` were copied in, and the `[[bin]]` stanza appended.
  The bench uses only pre-#707 APIs. The worktree was removed after the runs.
- In the first end-to-end run, 32 members × 1 000 / 10 000 records read
  0.55× / 0.67×. The base build ran after the head build. An interleaved
  re-check (3 rounds × 15 repeats) found the head level or faster in every cell.

## Evidence

Backend and performance change; no UI files. Full tables with 95 % intervals,
min–max and standard deviation are in `docs/performance-baseline.md` →
"Ensemble accumulation scratch reuse — 18 December 2026 (Issue #707)".

**Host:** Apple silicon guest, Linux 6.18.15 aarch64, 8 Rayon threads, 15 GiB
RAM. **Toolchain:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, release profile
with `lto = "fat"`, `codegen-units = 1` and `target-cpu=native`. The host was
shared with other jobs, so timings are **indicative only** and never a CI gate.

**Deterministic:** allocations per partition no longer scale with records.
`allocations_no_longer_scale_with_records_within_a_partition` asserts 0
allocations for the `add_record` calls themselves, and an equal whole-partition
count at 16 and 4 096 records. The legacy control allocates exactly once per
record.

**Accumulation in isolation** (`ensemble_bench --mode accumulation --repeats 7`):
legacy vs reused median ms in one binary, alternating.

| Members | Records | Legacy | Reused | Speed-up | Allocs legacy / reused |
|---:|---:|---:|---:|---:|---|
| 1 | 1 000 000 | 190.41 | 1.53 | 124× | 1 000 028 / 37 |
| 4 | 1 000 000 | 175.38 | 3.22 | 54.5× | 1 000 028 / 37 |
| 32 | 1 000 | 0.284 | 0.160 | 1.78× | 1 028 / 37 |
| 32 | 1 000 000 | 234.15 | 32.73 | 7.15× | 1 000 028 / 37 |
| 4 | 10 000 000 | 1 720.0 | 29.15 | 59.0× | 10 000 028 / 37 |

**End-to-end** (`score_from_creature_dir_ensemble`, activation included, base
vs head build): `ensemble_error` bit patterns match in all 21 rows. Process
peak RSS for the whole sweep was 131 148 kB before and 131 896 kB after.
Example medians:

- 4 members × 10 M records: 2 693.8 → 1 316.4 ms.
- 8 members × 1 M records: 547.7 → 227.0 ms.
- 32 members × 1 M records: 722.4 → 656.6 ms.

**Criterion** (`BENCH_SCORING_BYTES=200000000 cargo bench -p rust_scorer --bench scoring -- ensemble_score_from_creature_dir`):

| Members | Before [low estimate high] | After [low estimate high] | Before / after |
|---:|---|---|---:|
| 1 | [102.55 ms 104.05 ms 105.77 ms] | [75.638 ms 75.875 ms 76.366 ms] | 1.37× |
| 4 | [243.21 ms 249.65 ms 259.56 ms] | [142.27 ms 144.69 ms 150.63 ms] | 1.73× |
| 32 | [1.5146 s 1.5510 s 1.5926 s] | [888.01 ms 907.06 ms 933.67 ms] | 1.71× |

Owner step: a quiet-machine re-run of
`./target/release/ensemble_bench --mode all` and the Criterion group above.
The figures here come from a shared host.

```mermaid
flowchart LR
    chunk[Corpus chunk] --> parts[Rayon partitions]
    parts --> p1["EnsembleStats::new<br/>(allocates scratch once)"]
    p1 --> loop["add_record × records<br/>(writes scratch, no allocation)"]
    loop --> merge[merge in partition order]
    merge --> report[EnsembleReport]
```

## Acceptance Criteria

<!-- vibe-spec-review inputs="diff+issue-body" -->

- **met** — Add deterministic Rust differential tests against the pre-change implementation kept in test or benchmark code. Check every accumulator, Gram matrix, cross term, loss, member ordering and ensemble report. Exercise one and many members, multiple outputs, uneven partitions, consecutive batches with different values, top-k ties and fixed thread counts. Verify allocation count no longer scales with records within a partition. Compare complete ordered results and errors exactly, including floating-point bit patterns wherever applicable. Use fixed seeds and identical inputs, worker counts and backend. Run the existing suite. — evidence: `rust_scorer/src/ensemble/scratch_differential.rs::reused_scratch_matches_the_pre_change_accumulator_bit_for_bit`, `::top_k_ties_rank_by_key_identically`, `::allocations_no_longer_scale_with_records_within_a_partition`, oracle `rust_scorer/src/bin/ensemble_bench/legacy.rs`; `./quality.sh` passed — reviewer: partial — reason: the reviewer's gaps are covered here. (1) Every loss the report carries (`ensemble_error`, `mean_member_error`, `best_member_error`, `ambiguity`) is compared bit for bit for every `top_k`. (2) The per-creature loss path (`outputs_and_mse_sum`) is untouched by this diff. `rust_scorer/tests/ensemble_mode.rs` still pins it bit-identical to directory mode. (3) The test folds mirror the production partition (`min(threads, records)` ranges, `div_ceil`, ordered merge) on fixed-size Rayon pools. The real `score_from_creature_dir_ensemble` gave identical `ensemble_error` bits on the base and head builds in all 21 end-to-end bench rows. (4) The existing suite ran in `./quality.sh`.
- **met** — Add a reproducible release-mode Rust benchmark using synthetic fixtures. Sweep 1, 4, 8, 16 and 32 members over 1K to 1M records, plus a practical 10M small-ensemble run. Isolate accumulation from activation and report end-to-end ensemble throughput. Report the command, hardware, toolchain, repeated before/after timings with variability, allocations and peak memory. Measure the affected operation and its enclosing workload separately. Keep wall-clock thresholds out of CI. — evidence: `rust_scorer/src/bin/ensemble_bench/main.rs` (`--mode accumulation` / `end-to-end`), README "Ensemble accumulation bench (Issue #707)", `docs/performance-baseline.md` Issue #707 section — reviewer: met
- **met** — Include the evidence in the PR. Only retain changes with a reproducible benefit and no material regression on representative workloads. If the experiment loses, record the result and keep existing behaviour. Keep the change in Rust and preserve existing public contracts. — evidence: this summary's Evidence section; `docs/performance-baseline.md` (accumulation, end-to-end, interleaved re-check with 95 % intervals, Criterion before/after) — reviewer: partial — reason: the reviewer could not see the PR body and had medians-only re-check data. Both are addressed: the evidence is in this summary, and the re-check table now carries the 95 % interval of each 15-repeat median. The change is Rust-only and public signatures are unchanged.

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

- **violation** — CONTRIBUTING.md PR workflow step 4: update `CHANGELOG.md` under `## [Unreleased]` — evidence: `CHANGELOG.md` — reason: fixed in this diff (entry under `### Changed`)
- **violation** — CONTRIBUTING.md PR workflow step 5 / Performance step 4: the PR summary at `docs/archive/pr-summaries/pr-summary-<issue>.md` must carry the before/after table — evidence: `docs/archive/pr-summaries/pr-summary-707.md` — reason: fixed in this diff (this file, with before/after tables)
- **violation** — Performance Task Workflow steps 1 and 4: before/after Criterion evidence at `BENCH_SCORING_BYTES=200000000` — evidence: `rust_scorer/benches/scoring.rs` — reason: fixed in this diff (`ensemble_score_from_creature_dir` group, run on base and head, recorded in `docs/performance-baseline.md`)
- **violation** — Performance Task Workflow step 3: median plus 95 % confidence interval for every affected bench group — evidence: `docs/performance-baseline.md` — reason: fixed in this diff (every table now carries the 95 % interval)
- **clean** — The repository has no `CODING-STANDARDS.md`; the reviewer used `CONTRIBUTING.md` and `AGENTS.md`. Compliant areas: binary list (Issue #509), docs cross-references, `unsafe` preconditions in the counting allocators, creature JSON via `cohort_fixture`, tests that exercise real behaviour, the positional CLI contract, Australian English, and `add_record` arithmetic and merge order. No review-only rules exist in those documents. No existing test was edited.

## Test Plan

- Added `rust_scorer/src/ensemble/scratch_differential.rs`, a `#[cfg(test)]` child of `ensemble`:
  - `reused_scratch_matches_the_pre_change_accumulator_bit_for_bit` runs members 1/2/5/17, outputs 1/3 and fixed pools of 1/3/8 threads. Uneven chunks `[1, 7, 64, 3, 129, 50]` with distinct seeds are folded consecutively. It checks `target_sq`, `cross`, `gram` and `records` by bits after every chunk, and reports for `None`, `Some(0..=m+1)` by bits and error text.
  - `top_k_ties_rank_by_key_identically` checks a hand-built tie fixture with literal expected key orders.
  - `allocations_no_longer_scale_with_records_within_a_partition` uses a per-thread counting global allocator (test binary only). The legacy accumulator is the positive control.
- Red/green: `add_record` was temporarily reverted to the per-record `vec!` while the field was kept live. The allocation test then failed with `records=16: reused-scratch add_record allocated 16 times` (left 16, right 0). It passed with the change restored. The two parity tests are expected green on base: they guard bit-identity, not the allocation.
- Added the `ensemble_score_from_creature_dir` group to `rust_scorer/benches/scoring.rs`. It is not run by CI, consistent with the other Criterion groups.
- `./scripts/check-neat-core-version.sh` and `bats tests/scripts` (including
  `real repository baseline acknowledges the pinned neat-core release`) pass
  with the 0.46.12 baseline. Core 0.45.0 (`ScoreError::InvalidObservationWidth`
  payload) and 0.46.0 (`NeuronExport::tags`) are the breaking minors; scorer
  names neither and its `NeuronExport` literals use `..Default::default()`.
- No existing test was edited. `rust_scorer/tests/ensemble_mode.rs` and the `ensemble::tests` unit tests pass unchanged.
- `./quality.sh < /dev/null` passed on the final head (all checks, including the full `cargo test` suite, clippy, rustdoc and the docs gates).

Deno regression avoided: not applicable (Rust-only repository).
