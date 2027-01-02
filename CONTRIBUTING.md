# Contributing to NEAT-AI-scorer

Thanks for your interest in improving **NEAT-AI-scorer** — the native MSE
scorer CLI for NEAT-AI creatures. This guide summarises how to build, test,
and submit changes. It mirrors the local gate documented in
[`AGENTS.md`](./AGENTS.md) and the CI workflow in
[`.github/workflows/ci.yml`](./.github/workflows/ci.yml).

## Repository layout

This is a multi-binary Rust workspace. The sole workspace member is
**`rust_scorer`**. Its `[[bin]]` targets are owned by
[`rust_scorer/Cargo.toml`](./rust_scorer/Cargo.toml) and documented in the
README [Binaries](./README.md#binaries) section — this guide deliberately keeps
no copy of that list (Issue #509). The shared scoring logic lives in
**`neat-core`**, pinned to a **release tag** of
[NEAT-AI-core](https://github.com/stSoftwareAU/NEAT-AI-core) in
[`rust_scorer/Cargo.toml`](./rust_scorer/Cargo.toml).

Clone this repository anywhere and build — Cargo fetches the pinned tag, so no
sibling NEAT-AI-core checkout is needed (Issue #630). The pin moves only
through this repository's own PR: the `family-sync` job runs
[`scripts/family-pins.sh`](./scripts/family-pins.sh), which rewrites the tag to
core's newest release and updates `Cargo.lock` with it. See the README
[neat-core release pin](./README.md#neat-core-release-pin-issue-630) section.

Because the pin moves automatically, a **breaking** neat-core change could
reach scorer without anyone deciding to. CI guards against this with the
**neat-core breaking-bump gate** (`scripts/check-neat-core-version.sh`): it
fails when the pinned release's breaking component (major for `>= 1.0`, minor
for pre-1.0) climbs above the version recorded in
[`neat-core.expected-version`](./neat-core.expected-version). When the gate
fails, update `rust_scorer` for the breaking change and bump that baseline
file in the same PR. See the README
[neat-core breaking-bump gate](./README.md#neat-core-breaking-bump-gate-issues-252-630)
section for the full rationale.

## Prerequisites

The local gate and CI expect the following tools on your `PATH`:

- **Rust** — `cargo`, `rustc`, `clippy`, `rustfmt`. The exact compiler is pinned in [`rust-toolchain.toml`](./rust-toolchain.toml) and auto-installed by `rustup`, so local and CI builds use the same version (see the "Pinned Rust toolchain" section in the README for the bump cadence).
- **shellcheck** — lints the bash helper scripts.
- **python3** with **PyYAML** — parses workflow YAML for [`scripts/check-bot-push-callers.sh`](./scripts/check-bot-push-callers.sh).
- **cargo-deny** — licence and dependency audit (`cargo install cargo-deny --locked`).
- **codespell** — spell check (`pip install --user codespell`), driven by [`scripts/spell-check.sh`](./scripts/spell-check.sh).
- **bats** *(optional)* — runs the shell helper tests under `tests/scripts`.
- **cargo-edit** *(optional)* — enables the **opt-in** dependency upgrade step in `./quality.sh` (run `./quality.sh --upgrade`).

## Local gate

Run the full local quality gate before every commit or pull request:

```bash
./quality.sh < /dev/null
```

`./quality.sh` mirrors CI and runs, in order:

1. **shellcheck** — bash syntax and lint across all `*.sh` scripts.
2. **Workflow validators** — the `scripts/check-*.sh` guards over `.github/workflows`.
3. **codespell** — via `scripts/spell-check.sh`.
4. **bats** — shell helper tests under `tests/scripts` (when `bats` is installed).
5. **cargo-deny** — licence and advisory checks.
6. **`cargo fmt --all`** — formatting (CI runs `fmt --check`).
7. **`cargo clippy`** — lint with `-D warnings` plus `filter_next` and `collapsible_if`.
8. **`cargo check`**, **`cargo build`**, **`cargo test`** — type checks, debug build, and the test suite.
9. **`cargo doc`** — rustdoc with `RUSTDOCFLAGS=-D warnings`.
10. **Release build** — `cargo build --workspace --release`.

The default gate is **read-only** against `Cargo.lock` / `Cargo.toml` — it
never bumps dependency versions in your working tree. To bump library
dependencies during the gate, opt in with `./quality.sh --upgrade` (or
`QUALITY_UPGRADE=1 ./quality.sh`); this requires **cargo-edit**. Routine,
quarantine-gated bumps go through [`./bump-deps.sh`](./bump-deps.sh) instead.

Keep re-running `./quality.sh < /dev/null` until it passes cleanly.

### Guard-script harness

Every `scripts/check-*.sh` validator shares one CLI contract, and that contract
lives in a single place: [`scripts/lib/check-harness.sh`](./scripts/lib/check-harness.sh)
(Issue #512). The harness owns the `--FLAG PATH` / `-h` argument loop,
default-target resolution relative to the repo root, the "file not found" guard
(`exit 2`), and the accumulate-and-report protocol — an `OK` line on stdout, a
`FAIL` line on stderr, `EXIT_CODE=1` without aborting so a run lists every
violation. Only
the per-script rule checks live in the individual validators.

```mermaid
flowchart LR
    A["scripts/check-*.sh"] -->|source| H["scripts/lib/check-harness.sh"]
    H --> P["parse_check_args<br/>--FLAG / -h / exit 2"]
    H --> G["check_require_file<br/>check_require_dir"]
    H --> R["ok / fail / EXIT_CODE"]
    A --> C["per-script rule checks"]
    C --> R
```

Writing a new validator:

```bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/check-harness.sh
source "$SCRIPT_DIR/lib/check-harness.sh"

usage() { cat <<'EOF'
Usage: check-thing.sh [--workflow PATH]
EOF
}

parse_check_args --workflow ".github/workflows/thing.yml" "$@"
WORKFLOW="$CHECK_TARGET"
check_require_file "$WORKFLOW"
check_subject "$WORKFLOW"   # prefixes every OK/FAIL line with the file

# ... per-script rule checks calling ok "…" / fail "…" ...

exit "$EXIT_CODE"
```

`shellcheck` must be run with `-x` so it follows the `# shellcheck source=`
directive; `quality.sh` already does. The matching BATS contract assertions
(`assert_missing_target_rejected`, `assert_unknown_flag_rejected`) live in
[`tests/scripts/test_helper.bash`](./tests/scripts/test_helper.bash) — `load
'test_helper'` rather than restating them per suite.

## Coding standards

- **Australian English** throughout code, comments, and documentation
  (e.g. *colour*, *behaviour*, *organisation*, *favour*, *centre*).
- Keep the **positional** CLI contract (`<creature.json> <data_dir>`) stable.
- Add tests that exercise real behaviour — call functions with test data and
  assert on results, exit codes, or side effects.
- When a domain term trips codespell, add it with a short justification to
  [`.codespellrc`](./.codespellrc) rather than silencing a whole file.
- A precondition that guards an `unsafe` block must be an always-on `assert!`,
  never a `debug_assert!` (Issue #103) — release builds elide the latter, which
  turned a length check in `unpack_f32s_le` into an out-of-bounds read. Pure
  internal-maths invariants with no memory-safety consequence may stay
  `debug_assert!` (Issue #201).
- Draw diagrams in the living docs with **Mermaid**, not box-drawing ASCII
  (Issue #48); `tests/scripts/diagrams_mermaid.bats` enforces this.
- Never hand-encode the creature JSON wire format in a test, bench, or fixture
  (Issue #513). Emit it through
  [`rust_scorer::fixture_json`](./rust_scorer/src/fixture_json.rs) —
  `neuron_json`, `synapse_json`, `typed_synapse_json`, `creature_envelope`, and
  the `dense_mlp_creature_json` builder — so a schema change upstream is one
  edit, not fifteen. Keep your own loops, shapes, and weight formulas local:
  those differ between fixtures on purpose.

## Pull request workflow

1. Branch from `Develop`.
2. Make your change with accompanying tests.
3. Run `./quality.sh < /dev/null` until it passes.
4. Update [`CHANGELOG.md`](./CHANGELOG.md) under the `## [Unreleased]`
   section, and update the README or other docs if behaviour changes.
5. Write the PR summary to
   [`docs/archive/pr-summaries/`](./docs/archive/pr-summaries/README.md) —
   **PR summaries live there, one file per PR** (`pr-summary-<issue>.md`), and
   nowhere else (Issue #508).
6. Open a pull request targeting `Develop`.

On each PR the **Version Increment** workflow
([`.github/workflows/version-increment.yml`](./.github/workflows/version-increment.yml))
automatically bumps the patch component of `rust_scorer`'s version in
`rust_scorer/Cargo.toml` once, if it has not already been bumped on the
branch. Because the version is bumped automatically, the `CHANGELOG.md` is
the human-readable record of *what* changed — please keep it current. While the
push App is not set up, include the bump in your own push (see the README
[Bot-push credential](./README.md#bot-push-credential--repo-scoped-installation-token-issue-498)
section).

**Version downgrades are refused (Issue #567).** Downstream consumers pin and
rebuild `rust_scorer` by version, so a branch version *below* the base ref must
never ship. [`scripts/version-increment.sh`](./scripts/version-increment.sh)
compares the branch version with the base numerically (`0.10.0` is ahead of
`0.9.9`; a pre-release suffix sorts below the bare release of the same
triple) and both `--already-bumped` and `--run` exit **3** with a
`version downgrade refused` message when the branch is behind — a downgrade
is never mistaken for "already bumped", and CI goes red rather than pushing
it. Equal versions still auto-patch-bump, and an ahead version is accepted
without forcing a second bump. If a merge conflict restores Develop's older
version, set `[package].version` in
[`rust_scorer/Cargo.toml`](./rust_scorer/Cargo.toml) to at least the base
version and push again.

## Performance Task Workflow

This section is the **single home** for the project's performance-change rules.
The README ["How to bench"](./README.md#how-to-bench) section,
[`docs/performance-baseline.md`](./docs/performance-baseline.md), and
[`docs/gpu-scoring-design.md`](./docs/gpu-scoring-design.md) point here rather
than restating them.

1. **Benchmark first.** Record the baseline with
   [`./scripts/run-benches.sh`](./scripts/run-benches.sh) *before* changing any
   code. Acceptance evidence is captured at the documented corpus size —
   `BENCH_SCORING_BYTES=200000000` (200 MB) — on the same host class as the
   baseline recorded in
   [`docs/performance-baseline.md`](./docs/performance-baseline.md).
2. **Implement the change.**
3. **Re-run the same benches** and record the after numbers: the median plus the
   95 % confidence interval for every affected bench group.
4. **Compare against the acceptance bar.** Only raise a PR when the change
   demonstrably improves the measured metric against the bar its issue sets (the
   per-bench bars for the GPU work are tabulated in
   [`docs/gpu-scoring-design.md`](./docs/gpu-scoring-design.md)). The PR summary
   MUST carry the before/after table. **Performance PRs without before/after
   Criterion evidence are rejected.**
5. **A miss is a negative result, not a failure.** A change that fails to clear
   its bar raises **no PR**. Instead: post the before/after numbers on the
   issue, explain what was tried and why it did not help, add the
   `negative-result` label, and close the issue as `not planned`. Negative
   results are first-class learnings — recording one stops the same experiment
   being re-run.

```mermaid
flowchart LR
    base[Record baseline<br/>run-benches.sh] --> impl[Implement change]
    impl --> after[Re-run same benches]
    after --> bar{Clears the<br/>acceptance bar?}
    bar -- yes --> pr[PR with before/after table]
    bar -- no --> neg[Post numbers on issue<br/>label negative-result<br/>close not planned]
```

## Human escalation

Some changes cannot be finished by the automation worker and must be handed to a
maintainer. This section is the **single home** for that contract.

**Workflow YAML needs a maintainer.** The automation worker's credentials carry
no `workflow` OAuth scope, so it cannot create or modify anything under
[`.github/workflows/`](./.github/workflows). When a task needs new or changed
workflow YAML:

1. Land everything that does *not* need the workflow change — scripts, docs,
   tests — in the normal PR.
2. Spell out the wiring a maintainer must add (file, trigger, and the exact
   command to run) in both the PR summary and the issue.
3. Label the issue `needs-human` **and** post a comment saying why the label was
   applied and what the maintainer must do next. The label and its explanation
   always travel together — never one without the other.
4. Stop. Do not retry the push.

The same escalation applies to anything else only a human can do: credentials
the worker does not hold, repository settings (branch protection, rulesets), or
a product decision that is not ours to make.

## Licence

By contributing, you agree that your contributions are licensed under the
[Apache-2.0](./LICENSE) licence that covers this project.
