## Summary

Validates the scorer against neat-core's new canonical compaction API (compaction migration stage 4G). The neat-core pin moves from v0.23.7 to v0.27.3 through `scripts/family-pins.sh`. `neat-core.expected-version` acknowledges the breaking releases 0.24.0–0.27.0, none of which touches a scoring path. Scoring stays pure: no production path calls compaction and the scorer implements no compaction rule. New tests, plus a full-corpus `compaction_bench`, compare each original creature with its compacted candidate: error, score, magnitude penalty and structural cost, with native and JSON-ABI (WASM export) candidates checked for parity. Closes #690.

## Spec

### Intent and Rationale

- Stage 5 of NEAT-AI-core#775 (retire the TypeScript compaction) needs evidence from this repository. That evidence is that core's compaction keeps a creature's score and that the scorer still accounts for the creature it is given. This PR provides it without adding any compaction code to the scorer.
- Compaction is called only from tests and the `compaction_bench` evidence binary, so the scorer can never compact silently before scoring.

### Essential Design Decisions

- `rust_scorer/src/compaction_parity.rs` is the single owner of the fixtures and of the comparison rule. That rule is `compare_pair`, plus `within_safe_tolerance` at `SAFE_COMPACTION_REL_ERROR_TOLERANCE` = 1e-6 relative with a 1e-9 floor. The test and the bench both call it, so the two cannot drift apart.
- `compare_pair` refuses a pair whose reported `hiddenNeurons` or `synapseCount` differ from the creature actually scored. It also refuses one whose two sides imply different growth costs. That is how "accounting is unchanged" is checked without exporting the private `GROWTH_COST`.
- WASM parity is split by what each repository can run:
  - **Scorer side:** the test drives `compact_creature_json`, the function the `#[wasm_bindgen]` `compact_creature` export wraps. Its candidates must equal the native ones and score bit-identically.
  - **Published wasm bytes:** core's own `wasm-bundle.yml` step "Check native / WASM compaction parity" grades them, and it passed for the pinned commit 1b74e7d in run 46631522510.
- Aggressive candidates are reported but not held to the Safe tolerance, because aggressive pruning moves error by design. The bench fails in aggressive mode only on an accounting inconsistency.

### Undiscoverable Facts

- Intent revalidation: clear — reviewed Develop@a164969ac4d9 — since 2026-11-26T07:33:04Z (issue opened) — 0 overlapping, 0 cited by an owner, 0 delivered by this issue. Classification: **actionable**.
- NEAT-AI-core#779 closed on 2026-12-01 (completed). v0.27.3 (tag commit 1b74e7d) is the newest release and contains `compact_creature`. Its wasm bundle is `wasm-bundle-1b74e7d…`.
- This container cannot run the published wasm bundle itself:
  - downloading release assets is refused by the egress proxy (`CONNECT tunnel failed, response 403`);
  - the toolchain has no wasm32 target.

  So the scorer-side check uses the JSON ABI, and the published-bytes check is the core CI run cited above.
- Production-scale Safe compaction costs about 3.2–4.5 s per creature natively on this host.

## Evidence

Backend/test-only change; no UI files touched.

```mermaid
flowchart LR
    O[original creature] --> N["neat_core::compact_creature"]
    O --> J["compact_creature_json<br/>(wrapped by WASM export)"]
    N --> K[candidate]
    J --> K2[ABI candidate]
    K -. equal + bit-identical score .- K2
    O --> S[scorer directory mode / CLI]
    K --> S
    S --> P["compare_pair: error, score,<br/>magnitude penalty, structural cost, accounting"]
```

Full-corpus run (`compaction_bench --shape production --bytes 200000000 --repeats 3 --variants 4`, Safe, neat-core 0.27.3, 19 904 records). The results are recorded in `docs/performance-baseline.md` under "Compaction migration score parity — 1 December 2026 (Issue #690)":

- 5/5 creatures changed, with a maximum relative error delta of 8.53e-9 against the 1e-6 tolerance, so `withinSafeTolerance` is true.
- Structural cost fell from 14 379.1 to between 13 800.5 and 13 902.5 for the variants, and from 14 371.7 to 13 877.4 for the base.
- `meanValuePenalty` moved, for example from 1.11e-6 to 2.56e-7.
- The directory-mode wall-time medians were 1345 ms for the originals and 1157 ms for the candidates. These timings are indicative only: they were taken on a shared, parallel host, the gap is within run-to-run noise, and no speed-up is claimed.
- Owner step: run a quiet-machine A/B of scoring wall time if the retirement gate needs a speed claim.

Aggressive mode on the small shape changed 9/9 creatures, with a maximum relative error delta of 1.19e-4. This is reported, not gated.

The issue numbers this diff adds as provenance:

- #690: Compaction migration 4G: validate scorer compatibility and score parity.
- NEAT-AI-core#779: Compaction migration 3: publish one native/WASM compaction API with parity gates.
- NEAT-AI-core#775: the parent compaction migration tracker.
- NEAT-AI-core#810: Cap constants at three bias-1 neurons per creature, IF roles included.

## Test Plan

Tests added. No existing test was edited.

- `rust_scorer/tests/compaction_score_parity.rs`:
  - `safe_candidates_keep_error_and_never_raise_structural_cost`: every rule fixture plus two `compactable_layered` creatures. The Safe error stays within tolerance. A changed candidate is strictly smaller, except the `simplifyLargeWeights` rescale, which keeps its structure and lowers the magnitude penalty.
  - `magnitude_penalty_is_accounted_on_both_sides`: the fixtures carry |v| > 1. The penalty changes for the `constantFold` and `simplifyLargeWeights` cases, and the complexity-penalty delta equals growth cost × the unit-penalty delta.
  - `noop_candidate_scores_bit_identically`.
  - `scoring_never_compacts_its_input`: the real CLI binary reports the original's counts. The fixture is discriminating: the candidate's counts differ.
  - `native_and_wasm_abi_candidates_are_identical_and_score_identically`: Safe and Aggressive modes, with at least one aggressive prune asserted.
  - `aggressive_candidates_are_scored_as_given`: fewer synapses, the error really moves, and the accounting matches.
- `rust_scorer/src/compaction_parity.rs` unit tests:
  - each small fixture triggers its intended core rule (`every_changed_small_case_really_changes_and_the_mlp_does_not`);
  - `compactable_layered` is deterministic;
  - `compare_pair` refuses mismatched counts or growth costs, naming the field;
  - the tolerance is relative with a floor.
- `rust_scorer/tests/compaction_bench_smoke.rs`:
  - `compaction_bench_reports_pairs_and_a_summary_within_tolerance`;
  - `emit_dir_refuses_a_non_empty_directory_and_accepts_a_fresh_one`: sentinel files survive a refused run, and the positive control writes the candidates.
  - `default_run_leaves_preexisting_temp_entries_untouched`: a launcher shell seeds `$TMPDIR/compaction_bench-<its own pid>` (stale corpus part, stale creature, symlink out of the root) and then `exec`s the real CLI, so the benchmark inherits that exact PID and the default path the old code would have used is deterministically occupied (no reliance on PID proximity). A default run (no `--emit-dir`) leaves the seeded entries and the symlink target unchanged, removes its own scratch directory, and a clean-`TMPDIR` control run succeeds and leaves it empty. Run against the previous predictable-path allocation it fails (`Failed parsing creature '.../compaction_bench-<pid>/originals/stale.json'`).
- `./quality.sh < /dev/null` on the final head passed: 682 tests passed and 0 failed across 54 `test result` groups, doctests included. The gate also ran `scripts/check-neat-core-version.sh` (0.27.3 against baseline 0.27.0), the binary-list and cross-reference doc checks, clippy `-D warnings`, rustdoc and the release build.

Security self-check: no new input surface. `--emit-dir` refuses a non-empty directory before writing, and the default run uses a fresh, exclusively created private directory (`tempfile::TempDir`, random name, held through scoring and cleanup) so it never reuses, writes through or deletes a pre-existing entry. `tempfile` (already in `Cargo.lock`) moves from `[dev-dependencies]` to `[dependencies]` for this. No secrets or hidden files are staged.

Not done or not checked:

- The scorer did not execute the published wasm bundle itself. That check is covered by the core CI run cited above.
- Wall-time comparisons were not taken on a quiet machine (see the Owner step above).
