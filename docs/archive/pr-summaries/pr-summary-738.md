## Summary

`one_creature_parity` failed on hosts with enough CPUs, not on aarch64 as such.
The command line splits a forward-only creature's records between workers, and
the records left over at the end of each share are scored by different kernels.
That moves the mean by `f32` rounding, which is expected and not a defect in
either path.

- The test now pins the worker count instead of taking the host's. With one
  worker both paths group the records alike, and the `1e-12` tolerance stays.
- With two workers the command line really splits the records, and the test
  allows `1e-9`. It asserts that a split happened, so the wider tolerance can't
  be used anywhere else.
- The README says where the two can differ. No production code changes.

Closes #738

## Spec

### Intent and Rationale

- `neat-core` scores records in SIMD groups of four or more, with a lane-parallel
  sum and an approximate squash. The last `n % 4` records of a slice use the
  single-record sum and the exact squash.
- With three files, 4 CPUs give each reader one worker, so nothing is split.
  From 6 CPUs each reader has two, and the 1500-record file becomes two shares
  of 750, each with 2 records left over.

### Essential Design Decisions

- The worker and reader counts are pinned on the child process, and
  `NEAT_SCORER_READ_BYTES` is removed from it. A single wide tolerance on the
  host's own counts would hide the strict case, and would still be too tight on
  a host with many CPUs: 64 workers moved this small corpus by up to 7.3e-9.
- `1e-9` is set from the measured drift with two workers, at most 1.8e-10 on
  aarch64 and 2.7e-10 on x86-64. Losing one of the 2,201 records would move the
  mean by around 4.5e-4.
- The scorer's split is left alone. Cutting shares on multiples of four would
  change reported scores, which the issue doesn't ask for.

### Undiscoverable Facts

- Intent revalidation: clear — reviewed Develop@5b4097524977 — since 2027-01-02T02:42:52Z (issue opened) — 0 overlapping, 0 cited by an owner, 0 delivered by this issue.
  Classification: **actionable**.
- The failing host has 7 CPUs.
- The version bump is in this push because the push App is not set up
  (`CONTRIBUTING.md`).

## Evidence

Backend test change only, so there is no screenshot.

The unchanged `Develop` test, by `NEAT_SCORER_ACTIVATION_THREADS`. The x86-64
build ran under `qemu-x86_64` user-mode emulation:

| Host    | Threads          | Result                                                          |
| ------- | ---------------- | --------------------------------------------------------------- |
| aarch64 | 7 (host default) | fails: `0.22211888130939764 against 0.22211888129962062`        |
| x86-64  | 7                | fails: `0.22211888130939764 against 0.2221188813010306`         |
| x86-64  | 4                | passes                                                          |

Relative change in the MSE of the test's forward-only creature on the test's
corpus, against one reader with one worker, measured by running the command line
at this head. Debug and release builds gave the same aarch64 and x86-64 glibc
figures. The x86-64 failure quoted above is the value a musl build gives, and a
glibc build differs slightly, so both are shown. The emulated CPU has AVX2:

| Threads / readers | Largest share of the 1500 records | aarch64 | x86-64 musl | x86-64 glibc |
| ----------------- | --------------------------------- | ------- | ----------- | ------------ |
| 4 / 3             | 1500, nothing left over           | 0       | 0           | 0            |
| 7 / 3             | 750, 2 left over                  | 4.4e-11 | 3.8e-11     | 3.9e-11      |
| 5 / 1             | 300, nothing left over            | 1.1e-15 | 1.1e-15     | 1.1e-15      |
| 4 / 1             | 375, 3 left over                  | 3.1e-10 | 3.0e-10     | 3.0e-10      |

The 5 / 1 row splits the records but leaves none over, and only `f64` addition
order is left. So the drift comes from the left-over records, not from adding
partial sums.

Largest relative change over all the costs with one reader and two workers, as
in the test. It is `MSLE` in every case:

| Build                      | Largest change |
| -------------------------- | -------------- |
| aarch64                    | 1.751e-10      |
| x86-64 glibc               | 1.728e-10      |
| x86-64 glibc, without AVX2 | 2.101e-10      |
| x86-64 musl                | 2.316e-10      |
| x86-64 musl, without AVX2  | 2.689e-10      |

- `./quality.sh` passed on aarch64.
- The updated test passed on aarch64, and on x86-64 under the same emulation.
- #736: Migrate routine CI/CD writers to repository-scoped short-lived credentials
  is where the issue was found; this change doesn't touch it.

## Acceptance Criteria

<!-- vibe-spec-review inputs="diff+issue-body" -->

- **met** — The cause of the larger difference on aarch64 is identified: an expected rounding difference between the two record groupings, or a defect in one path. — evidence: `rust_scorer/tests/one_creature_parity.rs` (header) and the tables above: an expected rounding difference — reviewer: met
- **met** — The test passes on aarch64 and x86-64 without hiding a real difference: a wider tolerance is justified by that cause. — evidence: `rust_scorer/tests/one_creature_parity.rs::it_reports_the_error_the_command_line_does`, run on both — reviewer: met

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

- **violation** — the README named worker splits as the only reason the two differ, leaving out the read size and the multiple-of-four condition — evidence: `README.md:1320` — reason: fixed in this diff
- **clean** — no dummy or "how" tests; edited expectations still fail without the behaviour they guard; expected values come from a separate path; no test-only production members; temporary files in a test-owned directory; no timing; doc comment placement; no `unsafe`; Australian English; no secrets, workflow or dependency changes. Two optional points were also taken: the tolerance comment now rests on the measurement, and the child no longer inherits `NEAT_SCORER_READ_BYTES`

Both reviews ran before those fixes, the measured drift figures and the version
bump were added. The worst Spec issue is none; the worst Standards issue is the
README sentence, now fixed.

## Test Plan

- Changed `rust_scorer/tests/one_creature_parity.rs::it_reports_the_error_the_command_line_does`:
  - **Kept:** every cost, forward-only or not, the positive-error check, and
    `1e-12` with one worker and for creatures that are not forward-only.
  - **Changed:** the `1e-12` check no longer runs at the host's own worker
    count. The two-worker case at `1e-9` replaces it, because the kernels differ
    there by design.
  - **Added:** a check that batches are split exactly when the creature is
    forward-only and there are two workers.
- Red then green: the base test fails on this host and the updated one passes.
- Not checked: native x86-64 hardware, which the pull request's CI covers.
