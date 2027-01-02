# Changelog

All notable changes to **NEAT-AI-scorer** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

The `rust_scorer` package version in
[`rust_scorer/Cargo.toml`](./rust_scorer/Cargo.toml) is bumped automatically
on each pull request by the
[Version Increment](./.github/workflows/version-increment.yml) workflow, so
this changelog is the human-readable record of *what* changed between
versions. Add new entries under `## [Unreleased]`; on release, rename that
section to the released version with its date.

## [Unreleased]

### Security

- **The bot jobs push only with a repository-scoped App token (Issue #736).**
  Auto Format, Family Sync and Version Increment no longer pass the long-lived
  `ACTIONS_PUSH` token to `bot-push`, never fall back to `GITHUB_TOKEN`, and
  their `commit` jobs hold only `contents: read`. A run with a change to push
  and no usable App token fails and pushes nothing (a Dependabot run leaves the
  change out with a warning). The App must be installed on this repository and
  both of its secrets set before the bots can push again.
- **The secret scan now has rules, and is NEAT-AI-core's shared one
  (NEAT-AI-core#1116).** `.gitleaks.toml` held only an allow-list, which gives
  gitleaks no rules at all, so the check passed whatever a pull request held. It
  now takes gitleaks' own rules, and the repository's whole history passes them.
  gitleaks moves to the family's 8.30.1, and later versions arrive as Dependabot
  bumps of the action.
- **The Semgrep check now runs NEAT-AI-core's shared scan (NEAT-AI-core#1106).**
  Semgrep moves from 1.86.0 to the family's 1.175.0, and the scan covers the
  whole repository. Later versions arrive as Dependabot bumps of the action.
- **CodeQL scans PRs into milestone branches (NEAT-AI-Discovery#2651).**
  `codeql.yml` ran only on PRs into `Develop`, so a milestone's sub-issue PRs
  were first scanned at the rollup. Its filter now includes `milestone/*`.
- **A crashed Semgrep scan now fails its check (NEAT-AI#4425).** `semgrep ci`
  exits 0 by default when Semgrep itself fails, so the check could pass without a
  completed scan. `semgrep.yml` now passes `--no-suppress-errors`.
- **The bot jobs' scripts no longer run beside the push credential.** Auto
  Format, Family Sync and Version Increment run their scripts in a read-only
  job without secrets and hand a patch to a `commit` job, which pushes through
  the shared `push-with-app-token` action. The base64 form of the credential is
  masked, CI installs a hash-pinned codespell, `SEMGREP_APP_TOKEN` (which makes
  `semgrep ci` refuse `--config`) is gone, and crates.io versions the lock sync
  newly locks are held for 24 hours.

### Added

- **Scoring one creature from another Rust program (NEAT-AI#4472).**
  `one_creature::mean_error` gives one creature's error over a list of training
  files on the caller's thread, stops when told to, and can carry a recurrent
  creature's state from record to record. The new `cli` feature, on by default,
  holds what the programs need. With it off, the library leaves out clap, rayon
  and the GPU stack, so NEAT-AI's own library can hold the scorer. The programs
  are unchanged.
- **Weighted MSE — `--output-weights W1,W2,...`.** `--cost MSE` / `--cost RMSE`
  multiply each output's squared error by its weight (mean over outputs, so all
  weights `1` is plain MSE), for multi-horizon forecasts whose outputs sit on
  very different scales. The maths is neat-core's
  `weighted_mse_sum_batch_packed`. Every CPU scoring path honours the weights
  through the new `cost::Cost` value (a `CostKind` plus optional weights)
  threaded in place of `CostKind`; a wrong weight count, a non-positive or
  non-finite weight, another cost, `--gpu on` and `--ensemble` are refused,
  `--gpu auto` runs on the CPU and `--cohort` falls back to directory mode.
  Results echo `outputWeights`.
- **Compaction compatibility evidence and neat-core v0.27.3 pin (Issue #690).**
  The `neat-core` pin moves from v0.23.7 to v0.27.3, which publishes the one
  canonical `compact_creature` API and its JSON ABI;
  `neat-core.expected-version` acknowledges the 0.24.0–0.27.0 breaking releases
  (none touches a scoring path). The scorer stays pure and implements no
  compaction rule. New `rust_scorer/src/compaction_parity.rs` fixtures and
  `compare_pair`, `rust_scorer/tests/compaction_score_parity.rs` (Safe candidates
  keep their error within 1e-6 relative and never raise structural cost; native
  and JSON-ABI candidates score bit-identically; scoring never compacts its
  input) and the `compaction_bench` evidence binary, with results in
  `docs/performance-baseline.md`.
- **Perturbation-robustness mode — `--perturb-sigma σ [--perturb-seeds n]`
  (Issue #588).** Scores `n` copies of each creature with synapse weights
  perturbed by `N(0, σ²)` in one extra CPU sweep and adds a `perturbation` block
  (mean and standard deviation of error and score, per-seed values, weight RMS
  and median |w| for σ calibration). The unperturbed result is unchanged. Noise
  is a pure function of the seed and the synapse's `(from, to, role)`, so
  comparisons across creatures are paired.
- **Ensemble mode — `--ensemble mean [--ensemble-top-k N]` (Issue #589).**
  Scores a creatures directory in the ordinary single corpus pass (per-creature
  results bit-identical to plain directory mode) and adds an `"ensemble"` block
  for the uniform mean prediction: `meanMemberError`, `ensembleError`,
  `ambiguity` (= `meanMemberError − ensembleError`, the Krogh–Vedelsby
  identity), `bestMemberError` and `beatsBestMember`. Top-k membership is chosen
  after the pass from per-subset squared-error statistics. `MSE`, forward-only,
  CPU; measurement only.
- **Cohort (delta) scoring — `--cohort` (Issue #683).** Directory mode can now
  hash-cons every creature into one union network (squash, bias and the ordered
  `(source, weight, role)` inbound list, compared by bit pattern) and activate it
  once per record, so a near-clone pays only for its dirty cone. Each creature's
  result is bit-identical to scoring it alone in a directory; stdout and exit
  codes are unchanged, and an unhostable cohort (non-`MSE`/`RMSE` cost,
  recurrent creature, `HYPOT`/`HYPOTv2`/`MEAN`, > 65 536 union nodes) falls back
  to directory mode with one `[cohort] fallback to directory mode:` stderr line.
  On a production-scale synthetic creature at 200 MB the 64-graft cohort ran in
  a fraction of directory mode's wall time (see `docs/performance-baseline.md`).
  New `cohort_bench` binary and `cohort_fixture` module.
- **Opt-in cached-halving experiment (Issue #680).** A separate `halving_bench`
  worker and `scripts/bench-halving.py` driver compare full scoring, stride
  screening, nested uncached screening and cached cumulative 2%/5%/15%/100%
  scoring. Frozen manifests, authoritative rejection audits and paired JSONL
  observations support reproducible investigation. This is an experimental
  adaptation, with no representative-data benefit established and no default
  scorer change. See [`docs/experiments/halving.md`](docs/experiments/halving.md).
- **Near-clone stress profile for the cached-halving experiment (Issue #680).**
  `halving_bench --generate-fixture <root> --fixture-profile near-clone`
  (driver: `prepare --synthetic-root <dir> --synthetic-profile near-clone`)
  writes distinct one-mutation offspring of a shared parent, a near-tie
  population with no oracle. In its public run cached and nested screening kept
  every full-data winner and caching changed no promotion decision, while the
  stride control lost the winner in two of twelve case/seed pairs at the 2%
  rung (relative regret up to 1.2%). The default `tree-oracle` profile is
  unchanged. `--fixture-validation-base` (driver: `--synthetic-validation-base`)
  redraws only the near-clone validation cases from a new seed base; a
  predeclared fresh validation at base 300000, never observed before, lost no
  validation winner in any arm.
- **The family-sync guard accepts a push delegated to `push-with-app-token`
  (Issue #656).** `scripts/check-family-sync-workflow.sh` now passes a
  `family-sync.yml` whose push step `uses: ./.github/actions/push-with-app-token`:
  the rebase rule accepts `rebase: "true"` on that step, and the staging rule
  accepts its `paths:` input listing both `rust_scorer/Cargo.toml` and
  `Cargo.lock`. A workflow with no `git add` at all now fails the staging rule
  loudly instead of aborting the guard mid-run. Replacing the three workflows'
  copied mint-and-push steps with the action is a maintainer step (no
  `workflow` OAuth scope); the exact diff is in
  `docs/archive/pr-summaries/pr-summary-656.md`.
- **One home for the bot-push mint-and-push sequence (Issue #641).**
  `auto-format.yml`, `family-sync.yml` and `version-increment.yml` each carried
  an equivalent copy of the same security-sensitive block — mint a repo-scoped
  installation token, fall back through `ACTIONS_PUSH` / `GITHUB_TOKEN`, then
  commit and push with the hardened absolute-path `git` / `base64` invocation.
  Nothing tied the three copies together, so a hardening fix applied to one was
  easy to miss in the other two. The sequence now lives in a single composite
  action, `.github/actions/push-with-app-token`, with the branch, commit
  message, staged paths and rebase flag as inputs. `check-push-step-hardening.sh`
  and `check-bot-push-token.sh` follow the logic to its new home: both validate
  the action, and both accept a workflow that delegates to it — a delegating
  workflow still has to hand it the `secrets.ACTIONS_PUSH || secrets.GITHUB_TOKEN`
  fallback chain, and a workflow that neither hardens its own push step nor
  delegates still fails the gate. Wiring the three workflows to the action is a
  maintainer step: the automation worker holds no `workflow` OAuth scope, and
  the exact call shape is in the README. Coverage:
  `tests/scripts/push_step_hardening.bats`, `tests/scripts/bot_push_token.bats`.

### Changed

- **NEAT-AI-core is now 0.51.10, up from 0.51.1.** NEAT-AI's library holds every
  engine with one copy of the core, so the engines move together
  (stSoftwareAU/NEAT-AI-core#1166).
- **NEAT-AI-core is now 0.51.0, up from 0.50.25.** It is the version that the
  other engines take, so that NEAT-AI's library can hold them all with one copy
  of the core (stSoftwareAU/NEAT-AI#4653).
- **NEAT-AI-core is now 0.50.24, up from 0.50.21.** It is the version that the
  other engines take, so that NEAT-AI's library can hold them all with one copy
  of the core (stSoftwareAU/NEAT-AI#4502). Core now refuses a creature with a
  connection that leads to an input.
- **Bot commits go through core's `bot-push` action (NEAT-AI-core#1105).** Auto
  Format, Family Sync and Version Increment called this repository's own
  `.github/actions/push-with-app-token`; they now call the action the whole
  family shares, pinned to a core commit, and the local copy is gone.
  `scripts/check-bot-push-callers.sh` replaces `check-bot-push-token.sh` and
  `check-push-step-hardening.sh`: it holds every caller to a pinned action, the
  push secrets, a patch and the paths it may change, and refuses a workflow that
  pushes by itself.

- **`neat-core` pin v0.47.16 → v0.47.17: every cost and every aggregate scores
  on the record-interleaved kernel (NEAT-AI-core#1082).** Only `MSE`/`RMSE` on
  creatures without aggregates used that kernel before. Forward-only creatures
  with `MINIMUM`, `MAXIMUM` or `IF` neurons, the other costs and
  `--output-weights` now use it too. Scores are unchanged, except that
  `--output-weights` now rounds exactly as plain `MSE` does, which moves its
  score in the ninth significant digit. No scorer code changed.

- **Dependabot moves the Markdown lint pin to each core release
  (NEAT-AI-core#1081).** `.github/dependabot.yml` gains a `github-actions` entry
  that runs weekly, allowed only NEAT-AI-core, with no cooldown for
  `stSoftwareAU` modules (NEAT-AI-Backpropagation#261); the cargo entry is
  unchanged. The pin's trailing comment now names the core release the SHA is
  (`v0.47.15`), so Dependabot rewrites the SHA and the comment together instead
  of someone editing them by hand. `scripts/check-dependabot-config.sh` now also
  requires that entry, its NEAT-AI-core-only allow list, its cooldown and the
  `stSoftwareAU/*` exemption; coverage in
  `tests/scripts/dependabot_config.bats`.

- **Markdown Lint calls NEAT-AI-core's family action (NEAT-AI-core#1079).**
  `.github/workflows/markdown-lint.yml` keeps its `Markdown Lint` job, triggers,
  concurrency, permissions, timeout and draft gate, but its checkout, Node setup
  and pinned `markdownlint-cli2` install and run are now one step,
  `stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint`, pinned to a core
  commit SHA like every other action (the organisation requires SHA-pinned
  actions, so moving the family lint forward means moving that SHA), and Node
  moves from `lts/*` to core's exact patched pin. `.markdownlint-cli2.yaml`
  still decides what is linted. `scripts/check-markdown-lint-workflow.sh` now
  requires that step at a 40-character core commit SHA in place of the moved
  ones; `scripts/check-workflow-action-versions.sh` is unchanged.

- **Ensemble statistics fold allocates per partition, not per record (Issue
  #707).** `EnsembleStats::add_record` reuses one scratch row of member outputs
  instead of building an `m`-element `Vec<f64>` for every record, so each Rayon
  partition of the `--ensemble mean` fold allocates it once; results are
  bit-identical (differential tests against the pre-change accumulator). The new
  `ensemble_bench` binary and the `ensemble_score_from_creature_dir` Criterion
  group measure it; results in `docs/performance-baseline.md`.
- **`neat-core` pin v0.39.0 → v0.44.1.** Acknowledges the breaking minors
  0.40.0–0.44.0 in `neat-core.expected-version`. The only one that reaches
  scorer is the retirement of the `MEAN` squash (0.43.0 refuses it at
  `compile_creature`, 0.44.0 deletes `SquashType::Mean`); the tests that used
  `MEAN` as their unhosted-aggregate example now pin core's refusal instead.
  The README and AGENTS.md state that `MEAN` (and the earlier-retired `HYPOT` /
  `HYPOTv2`) creatures are refused at compile time and not scored, rather than
  falling back to the CPU. No production scoring code changed.
- **`neat-core` v0.38.2 pin and `Default`-based export literals (NEAT-AI-core#964,
  phase 2).** The `neat-core` pin moves from v0.31.10 to v0.38.2, which derives
  `Default` on `NeuronExport` and `SynapseExport` (NEAT-AI-core#969); all 18
  scorer struct literals (including doctest examples) now end with
  `..Default::default()` so they keep compiling when the `frozen` field lands.
  `neat-core.expected-version` acknowledges the 0.32.0–0.38.0 breaking minors
  (none removes a scorer-called API). The GPU unsupported-squash test now
  exercises MEAN (37) only because core rejects retired HYPOT codes 35/36 at
  load.

### Removed

- **Perturbation-robustness mode (Issue #588).** `--perturb-sigma`,
  `--perturb-seeds`, `--perturb-seed-base`, `rust_scorer/src/perturb.rs` and the
  optional `perturbation` block on results are gone. The issue was closed as not
  planned: the σ calibration and fleet-accepts measurement it needed never ran,
  and nothing calls the flag. The directory CPU sweep goes back to its single
  ragged worker split.
- **Cached-halving experiment (Issue #680).** The `halving_bench` binary, the
  `halving` / `halving_experiment` modules, the `scripts/bench-halving.py`
  driver and its Python tests, `docs/experiments/halving.md` and its
  `docs/evidence/issue-680-*` observations are gone. Its recorded verdict was
  inconclusive on synthetic data only, it never touched the scorer path, and
  nothing runs it; `quality.sh` no longer runs the experiment-driver tests.

### Security

- **`serde`, `serde_core`, `serde_derive` 1.0.229 → 1.0.230 (Issue #704).**
  1.0.229 of all three was yanked from crates.io (`cargo audit` reported them
  as yanked with no vulnerability). The lockfile now resolves 1.0.230, which is
  not yanked and was published on 8 December 2026, past the 24-hour
  quarantine. The change came from `cargo update -p serde --precise 1.0.230`;
  no other package moved, and `rust_scorer/Cargo.toml`'s `serde = "1"`
  requirement is unchanged.
- **`pin-project-lite` 0.2.18 → 0.2.19 (Issue #698).** 0.2.18 was yanked from
  crates.io. The lockfile now resolves 0.2.19, which is not yanked and was
  published on 2 December 2026, well past the 24-hour quarantine. The change came
  from `cargo update -p pin-project-lite --precise 0.2.19`; that targeted update
  moved no other package (the separate family-sync `neat-core` pin move to
  v0.31.10 is recorded in its own commits).
- **`rustix` 1.1.4 → 1.1.6 (RUSTSEC-2026-0486).** The xattr functions could mark
  unwritten bytes initialised for a zero-length buffer (unsound). The scorer
  does not call them; the bump clears the `cargo audit` warning.
- **Dependency bumps get their own trigger (Issue #658).** Nothing opened a
  bump PR on its own. `bump-deps.sh` only ran alongside unrelated worker PRs
  (#105 removed its schedule), and `cargo-audit.yml` only detects advisories.
  So a published fix for a vulnerable crate waited for someone to notice it.
  The new `.github/dependabot.yml` adds a weekly `cargo` version-update channel
  for the workspace root. It carries a seven-day `cooldown` (Semgrep's
  `dependabot-missing-cooldown` floor). Dependabot security updates bypass that cooldown.
  `neat-core` is ignored because `scripts/family-pins.sh` owns its pin.
  `scripts/check-dependabot-config.sh` (wired into `quality.sh`) fails the gate
  if any of those rules is lost. Coverage: `tests/scripts/dependabot_config.bats`.
- **The Semgrep container pin carries its release tag again (Issue #640).**
  `.github/workflows/semgrep.yml` pinned the scanner as a bare
  `semgrep/semgrep@sha256:a9ea2d56…`. The digest is immutable, so the image
  could not be swapped — but it was also untrackable: Renovate's
  `github-actions` manager and Dependabot's `docker` ecosystem resolve a bump
  from the **tag** and then rewrite the digest beside it, so a tagless pin can
  never be flagged as behind. The pin is now
  `semgrep/semgrep:1.86.0@sha256:a9ea2d56…` — the same bytes (the tag was
  confirmed against the upstream registry to resolve to that exact digest),
  now bumpable. Coverage: `tests/scripts/semgrep_workflow.bats`
  (`real repository semgrep workflow carries a release tag beside the digest`).
- **The CI install of `markdownlint-cli2` is pinned to an exact version
  (Issue #639).** `.github/workflows/markdown-lint.yml` ran
  `npm install -g markdownlint-cli2` with no version, so the job executed
  whatever the registry served at that moment — a hijacked release would have
  run on the runner with the workflow's `GITHUB_TOKEN` in scope, the instant it
  was published and with no embargo. `uses:` SHA-pinning does not reach inside
  a `run:` block, so nothing else covered this. The step now installs
  `markdownlint-cli2@0.23.3`, and
  `scripts/check-markdown-lint-workflow.sh` gained a rule that fails the gate
  on a bare name, a dist-tag (`@latest`) or any range (`@^1.2.3`, `@1.2`) while
  accepting an exact pre-release such as `@0.24.0-rc.1`. Coverage:
  `tests/scripts/markdown_lint_workflow.bats`.

### Changed

- Reclaim owned Cargo build output on success, failure and interruption while
  preserving active builds, shared targets and reusable data.

- Pin shared core to released v0.30.2 and acknowledge its compaction migration
  baseline. Production scoring remains pure; no local graph rewrites are added.

- **One constant per `NEAT_SCORER_*` tuning env var (Issue #650).**
  `NEAT_SCORER_READ_BYTES`, `NEAT_SCORER_GPU_SCRATCH_BYTES`,
  `NEAT_SCORER_ACTIVATION_THREADS` and `NEAT_SCORER_FILE_THREADS` are now
  `pub const`s in `rust_scorer::env_tuning`, referenced by every resolver
  (`read_tuning`, `stream_score`, `forward_mse_batched`), by `--host-report`
  and by `gpu_pipeline_alloc_bench`. A knob's `env_var` and the variable its
  resolver reads can no longer drift apart. The variable names are unchanged.
  Coverage: `env_tuning` and `host_report` unit tests.

- **One median helper for the bench binaries (Issue #649).** `cost_scan_bench`,
  `float_scan_bench` and `if_tree_batch_bench` each carried their own median
  helper, and two of them sorted with `partial_cmp(..).unwrap()`, which panics
  on a `NaN` timing. All three now call `rust_scorer::bench_support::median_ms`,
  which sorts with `f64::total_cmp` and fails with a clear message on an empty
  run list. Coverage: the `bench_support` unit tests.

- **One PR-time `cargo audit`, not two (Issue #603).**
  `.github/workflows/cargo-audit.yml` no longer triggers on `pull_request`: it
  keeps the weekly cron (`0 6 * * 1`) and `workflow_dispatch`, which is its
  non-redundant value — advisories published after the last merge. PR-time
  auditing is owned solely by `ci.yml` → `security.yml`'s
  `rustsec/audit-check` step, which read the same `Cargo.lock` against the same
  advisory database on the same event, so every PR into `Develop` /
  `milestone/**` was paying for two runs that could only agree.
  `scripts/check-cargo-audit-workflow.sh` now enforces the invariant the way
  `check-shellcheck-dedup.sh` does for ShellCheck (Issue #157) — exactly one
  PR-time `cargo audit` across `.github/workflows`, counting an audit reached
  indirectly through a reusable workflow — and fails the gate on a duplicate
  *or* on a total absence of PR-time coverage. Its `pull_request` trigger rule
  is now conditional (the milestone branch-filter rule of Issue #391 applies
  only when a `pull_request` trigger is present). Coverage:
  `tests/scripts/cargo_audit_workflow.bats`.
- **`neat-core` is pinned to a NEAT-AI-core release tag, and the pin moves on
  every PR (Issue #630).** `rust_scorer/Cargo.toml` replaces the unpinned
  `path = "../../NEAT-AI-core/neat-core"` sibling dependency with
  `{ git = "https://github.com/stSoftwareAU/NEAT-AI-core", tag = "v0.22.5" }`,
  so `cargo build --release -p rust_scorer` succeeds with no sibling checkout
  and every host on the same scorer version compiles the same core commit
  (`Cargo.lock` records it). The canonical `scripts/family-pins.sh` — copied
  byte-for-byte from NEAT-AI-core `Develop` by `scripts/family-sync.sh`, which
  now syncs both family scripts — resolves core's newest released `v*` tag,
  rewrites the pin and runs `cargo update --package neat-core`; the
  `family-sync` job runs it before pushing, so a behind pin is moved on every
  PR and the resulting `Cargo.lock` change drives the patch bump. The
  `setup-neat-core` composite action and its six call sites are retired with
  the path dependency (`scripts/check-neat-core-composite-action.sh` now guards
  the retirement, and the redundant `scripts/check-workflow-paths.sh` goes with
  it), `scripts/check-neat-core-version.sh` reads the pinned tag from
  `Cargo.lock` instead of a sibling manifest, and `deny.toml` allows that one
  git source while every other stays denied. Coverage:
  `tests/scripts/family_pins.bats`, `tests/scripts/family_sync.bats`,
  `tests/scripts/family_sync_workflow.bats`,
  `tests/scripts/neat_core_composite_action.bats`,
  `tests/scripts/neat_core_version_gate.bats`.

### Added

- **`scripts/runlib.sh` installs `~/.cargo/bin/rust_scorer` only on a version
  change (Issue #629).** The fleet worker started calling this script and every
  scoring host died because Develop had no file. The script stamps
  `.rust_scorer.version`, prints the bin path on stdout, skips `cargo build`
  when already installed, builds `--bin rust_scorer` (not the bench bins), and
  removes `target/` after a successful install. Hermetic coverage:
  `scripts/test-runlib.sh` and `tests/scripts/runlib.bats`.

- **`scripts/runlib.sh` is now the canonical NEAT-AI-core copy, kept fresh by a
  `family-sync` CI job (Issue #629, core#680).** The repo-local script is
  replaced byte-for-byte by `scripts/runlib.sh` from NEAT-AI-core `Develop` —
  the one home for the family — and is never edited here.
  `scripts/family-sync.sh` fetches that copy and refreshes the local one when
  they differ, failing non-zero on a fetch error or on a fetched file that is
  not a `runlib.sh` rather than installing it over a working script. The
  `family-sync` job in `.github/workflows/family-sync.yml` runs it on every pull
  request and commits the refresh back onto the PR branch with
  `version-increment.yml`'s push identity; `scripts/check-family-sync-workflow.sh`
  guards the job's shape and the workflow joins the push-hardening,
  bot-push-token and persist-credentials guard lists. Coverage:
  `tests/scripts/family_sync.bats` and `tests/scripts/family_sync_workflow.bats`.

- **Acknowledges neat-core 0.16.0 and 0.17.0 (Issue #252).** Both minors are
  pruning-surface breaks rust_scorer does not name (`PruneResult` fields,
  `prune_neuron` `IF` rewrite). `neat-core.expected-version` moves to 0.17.0
  so the breaking-bump gate can pass and this install script can land.

### Fixed

- **The `one_creature` parity test no longer depends on the host's CPU count
  (Issue #738).** The command line splits a forward-only creature's batches
  between workers, which can move a few records from the SIMD kernels to the
  single-record ones, so the test now pins the worker count. No scores change.

- **`--sample-phase` is bounded to `[0, 2^32-1]` (Issue #685).** A larger phase
  used to make the `f64` stride keep a skewed subset (from 2^53), no records
  (from 2^54) or overflow the index addition; it is now rejected with a non-zero
  exit naming `--sample-phase`, both on the CLI and in `SampleSpec::new`.

- **Acknowledges neat-core 0.18.0 – 0.22.5 — a synapse into an unlisted neuron
  is now refused instead of silently dropped (neat-core #682 / #685).**
  `neat-core.expected-version` recorded `0.17.0` while the sibling clone CI
  checks out had moved to `0.22.5`, so the Issue #252 breaking-bump gate failed
  `Project Validation` on **every** PR and nothing could merge. Four of the five
  minors are pruning, tooling or internal refactoring rust_scorer does not name;
  0.19.0 is the one that reaches a scorer path. `compile_creature` read its
  grouped synapses back per *listed* neuron, so a `toUUID` naming none of them
  was never looked up: the edge was dropped and `Ok` returned for a network one
  synapse smaller than the creature declared — the scorer reported a loss for a
  creature nobody wrote. `CreatureError::UnknownTargetUuid` refuses it, and
  scorer needs no code change: its only `CreatureError` use is a non-exhaustive
  `matches!`, and the CLI already surfaces a compile error as a non-zero exit.
  New `rust_scorer/tests/dangling_target_refusal.rs` pins the refusal on the
  compile and CLI paths, including a destination naming an input, and that a
  fully resolved creature still compiles with every declared synapse.

- **Handles the neat-core 0.14.0 breaking bump — the declared observation width
  is now bounded before it is walked (neat-core #622 / #640, Issue #609).**
  `Develop` recorded `0.13.0` in `neat-core.expected-version` while the sibling
  clone every host builds against had moved to `0.14.x`, so the Issue #252
  breaking-bump gate failed `Project Validation` on **every** PR and nothing
  could merge. The bump is a behavioural narrowing, not a signature change:
  `validate_creature_width` refuses a declared `input` above `MAX_NODE_COUNT`
  with `CreatureError::TooManyNodes`, so a sub-100-byte creature can no longer
  cost one owned UUID per declared input. No scorer-reachable creature is
  affected — `compile_creature` has refused a *total* node count above the same
  ceiling since neat-core #177, and the total is never below `input`, so the
  refusal only moves earlier. New `rust_scorer/tests/declared_width_ceiling.rs`
  pins the typed refusal on the parse, compile and CLI paths, that the ceiling
  is inclusive, and that the widest creature which has ever compiled still
  compiles. `neat-core.expected-version` acknowledges 0.14.1.

- **Builds against neat-core 0.13.0 — `CompiledNetwork`'s fields went private
  (neat-core #625 / #633).** neat-core 0.12.0 made every `CompiledNetwork`
  field private behind borrow-only accessors and 0.13.0 followed the same day.
  Every production host builds `rust_scorer` from the sibling neat-core at
  head, so the build failed fleet-wide with 11 × `E0616` at
  `gpu/forward_mse_batched.rs` within minutes and, with no fallback engine,
  the fleet stopped scoring. The GPU upload path and the fixtures/tests now
  read `num_inputs()` / `num_neurons()` / `neurons()` / `synapses()` through
  the accessors; the tests that used to write into a compiled fixture rebuild
  it through `CompiledNetwork::from_parts`, the above-the-cap case is a real
  257-neuron creature, and the now-unconstructible "absurd neuron count" test
  is replaced by a pin that neat-core's `MAX_NODE_COUNT` sits below
  `MAX_NEURONS_ABSOLUTE`. `neat-core.expected-version` acknowledges 0.13.0.

- **External termination names itself instead of dying silently (Issue #591).**
  A production sampler run hit its 3-hour per-task wall-clock cap mid-batch; the
  fleet supervisor signalled the process group, `rust_scorer` died on the
  **default** disposition of `SIGUSR1`, and the NEAT-AI batch bridge saw only
  `exitCode=158` (`128 + 30`, macOS `SIGUSR1`) and an unrelated `[gpu] auto
  fallback` note — an environmental kill indistinguishable from a scoring
  defect. New `rust_scorer/src/signal_exit.rs` arms an async-signal-safe handler
  for every catchable termination signal (`SIGHUP`, `SIGINT`, `SIGQUIT`,
  `SIGTERM`, `SIGUSR1`, `SIGUSR2`) at the top of `cli::main`: it writes one
  grep-able `[signal] rust_scorer terminated by SIGUSR1 (signal 30) — external
  termination, not a scoring failure; no result JSON was produced; exiting 158`
  line to stderr with `write(2)` and exits `128 + signo` via `_exit(2)`,
  preserving the status the caller already observed. The unflushed stdout is
  dropped deliberately so no half-written result map escapes; `SIGKILL` stays
  silent because no process can catch it, and a handler that fails to install is
  reported rather than swallowed. `rust_scorer/tests/signal_termination.rs`
  parks the compiled binary mid-sweep under `--race-stdio` and delivers a real
  signal, so the contract is asserted against the shipped process.

### Added

- **`--race-stdio`: the Issue #308 early-exit hook, reachable from a
  subprocess caller (NEAT-AI#3928).** `score_from_creature_dir_with_early_exit`
  is a library entrypoint, so the callback that decides which creatures to
  abandon has to be Rust linked into this crate — every NEAT-AI deployment
  drives `rust_scorer` as a **subprocess** and therefore could never register
  one. The hook shipped and nothing called it. `--race-stdio` closes that gap
  with a line-delimited protocol on the directory path: after each scored chunk
  the scorer writes
  `{"racing":"chunk","chunk":N,"partials":[{"index","key","partialError","recordsScored"}]}`
  to stdout and blocks for exactly one verdict line on stdin —
  `{"verdict":"continue"}`, `{"verdict":"abort","creatures":[i,…]}` or
  `{"verdict":"abortAll"}` — then prints the usual result map. Answering
  `continue` every time reproduces the non-racing directory scores
  **bit-identically** (`rust_scorer/tests/racing_stdio_cli.rs`). A closed
  stdin, an empty line, a malformed verdict or an unknown verdict name aborts
  the sweep and exits non-zero rather than silently completing a full-corpus
  sweep the caller never asked for; `--gpu on` and a single-creature file
  target are refused for the same reason (the hook is CPU directory mode only).
  New `rust_scorer/src/racing_stdio.rs` (protocol driver, generic over the
  streams so it is unit-testable without a subprocess) and
  `multi_score::score_from_creature_dir_sampled_with_early_exit`, which composes
  the hook with the Issue #310 sampler.

- **Parity guard for `(from, to, type)`-keyed synapses (Issue #581).**
  `neat-core` 0.10.6 (NEAT-AI-core#577) relaxed the duplicate-synapse rule so one
  source may feed an `IF` neuron through more than one role — the contribution
  that must apply whichever way the node branches no longer needs an `IDENTITY`
  relay purely to be a second distinct source. This engine already scored that
  shape correctly, and the behaviour is now **pinned rather than assumed**. New
  `rust_scorer/src/dual_role_fixture.rs` builds the relay-free creature (one
  constant carrying all three roles, one input column carrying both branches),
  the pre-#577 relay workaround describing the same function, the creature a
  `(from, to)`-keyed loader is left holding, and the two shapes that must still
  be refused (a repeated pair into a point-wise target; an exact repeated
  triple). New `rust_scorer/tests/dual_role_parity.rs` asserts the synapse count
  is identical in the raw JSON, the parsed export and the compiled network — the
  Rust-side spelling of the `jsonSynapses === loadedSynapses` assertion
  `NEAT-AI-Forests`' `ts_parity.rs` makes against `Creature.scoreDir` — that the
  relaxed and relay forms activate bit-identically and score equal through
  the real directory pipeline (see the Issue #585 entry below for the exact
  bound each comparison carries), that the dropped-edge creature scores
  *differently* (so the guard cannot pass vacuously), and that both GPU kernels
  agree with CPU within the `1e-3` cross-backend tolerance. Also new:
  `fixture_json::constant_neuron_json`, which omits the `"squash"` key that
  NEAT-AI's TypeScript loader refuses on a constant, so a fixture stays loadable
  by both engines. No production scorer code changed — nothing in the scoring
  path keys synapses by `(from, to)`. Fixture comments in `if_tree_fixture.rs`
  and `shallow_fixture.rs` that stated the `(from, to)` rule as fact now record
  it as the TypeScript loader's key (NEAT-AI#3873 is still open), with the
  three-separate-constants split kept as a deliberate both-engines choice rather
  than a requirement.

- **Directory mode scores `forwardOnly: false` (recurrent) creatures
  (Issue #579).** The load-time guard in
  `rust_scorer/src/multi_score.rs` that rejected any creature directory
  containing a recurrent creature is gone. The per-chunk worker pool now carries
  a `worker_forward_only` vector alongside `worker_creature_idx`, so each worker
  passes **its own creature's** flag to `cost::accumulate_cost_sum` instead of a
  hard-coded `true`; with `forward_only = false` the upstream kernel clears the
  network state before every record, which keeps records independent and
  therefore keeps the Rayon record partition valid. A directory may mix
  forward-only and recurrent creatures, each entry's `forwardOnly` JSON field
  now reports the creature's own flag, and `rust_scorer <dir>` reports the same
  `error` as `rust_scorer <file>` for the same recurrent creature. The GPU path
  needed no shader change — both kernels already zero every non-input activation
  per `(creature, record)` thread. Recurrent creatures lose the upstream SIMD
  batch kernels (gated on `forward_only`) and fall to the scalar per-record
  scan; forward-only creatures in the same batch are unaffected. New coverage:
  `rust_scorer/tests/recurrent_directory_tdd.rs` (reset semantics, single-creature
  parity, mixed batch) plus two `rust_scorer/tests/cost_parity.rs` tests
  (chunk-vs-per-record dispatch bit-identical for all eight costs; the
  `forward_only` flag is load-bearing on a back edge). The pre-#579
  `directory_mode_rejects_forward_only_false` test is replaced by
  `directory_mode_accepts_forward_only_false` — a deliberate behaviour change.
- **Binary-level regression gate for creatures carrying a `memetic` block
  (stSoftwareAU/NEAT-AI#3813).** `rust_scorer/tests/memetic_creature_parse.rs`
  feeds two committed fixtures — `rust_scorer/tests/fixtures/memetic_creature.json`
  and `memetic_creature_empty_weights.json`, trimmed evolved exports carrying a
  populated `memetic` block — to the **compiled** `rust_scorer` binary, so the
  `fs::read_to_string` → `parse_creature_json` path the CLI actually uses is the
  one under test. They cover the array-form `memetic.weights`, the empty
  `"weights": []` that every creature evolved without a memetic pass exports, and
  array-form `weights` one snapshot deeper in `memetic.ancestry[]`. Against a
  map-only neat-core the binary died with
  `Creature JSON error: invalid type: sequence, expected a map` before doing any
  work and NEAT-AI evolve fell back to WASM scoring on every call; the tests now
  fail loud on that exact string and assert the run reaches real work instead.
  The neat-core baseline stays **0.10.0** — the release that carries the tolerant
  deserialiser — with the reasoning recorded in `neat-core.expected-version`.
- **CPU/GPU parity contract for `IF` decision-tree creatures (Issue #574).**
  `rust_scorer/src/if_tree_fixture.rs` builds the canonical tree fixtures
  `NEAT-AI-Forests` will generate — depth-1 stump, nested tree, mixed
  point-wise + `IF` creature, large creature with an appended `IF` correction
  graft, and a branch-boundary corpus pinning every split on, one ULP below and
  one ULP above its threshold — each paired with an independent reference
  evaluator. `rust_scorer/tests/if_tree_parity.rs` asserts CPU activations
  **bit-exactly** against that reference (including `condition == 0` taking the
  negative branch), that a prediction is always a leaf constant so `IF` is never
  reinterpreted as a point-wise squash, that an unhosted aggregate still fails
  closed to CPU, and — when an adapter is present — that both GPU kernels agree
  with CPU within `1e-3` relative error and rank a candidate batch identically.
  Synapse-role upload/decoding (`Condition` / `Negative` / `Positive`) is
  covered by `build_batched_network_data_preserves_if_tree_synapse_roles`. New
  `if_tree_batch_bench` binary reports candidates/second and records/second for
  an `IF`-heavy batch; the first baseline is in `docs/performance-baseline.md`.
  No behaviour or CLI contract changed.

- **`rust_scorer` version downgrades are refused (Issue #567).**
  `scripts/version-increment.sh` now compares the branch version with the base
  ref numerically instead of treating any `current != base` as "already
  bumped": a version strictly below the base exits **3** with a
  `version downgrade refused` message from both `--already-bumped` and
  `--run`, so a merge conflict that restores Develop's older version fails CI
  instead of shipping a downgrade to a downstream `rust_scorer` pin. Equal
  versions still auto-patch-bump; ahead versions are accepted without a bump;
  `0.10.0` is correctly ahead of `0.9.9` and a pre-release suffix sorts below
  the bare release of the same triple. Covered by
  `tests/scripts/version_increment.bats` (behind → fail, equal/ahead → pass)
  and documented in the CONTRIBUTING PR-workflow section.

- **Single `input`/`output` ≥ 1 guard on every scoring path, with regression
  tests (Issue #571).** `rust_scorer/src/creature_width.rs` is now the one
  place the observation-width rule is worded
  (`Must have at least one input neurons was: N` /
  `Must have at least one output neurons was: N`, mirroring the TypeScript
  reference and the `neat-core` errors NEAT-AI-core#550 adds). The single-
  creature, `--creature-stdin`, directory (CPU and GPU pre-flight), fused
  streaming (`stream_score`), cost-dispatch (`accumulate_cost_sum`),
  complexity-scoring (`compute_score_components`), production-fixture and
  `cost_scan_bench` paths all reject `input < 1` / `output < 1` through it,
  before any training file is opened — no fallback, no re-derivation from
  `neurons`. `tests/input_output_width_guard.rs` pins both zeroed counts on
  every entry path and confirms a valid creature still scores with a
  `input + output` record width. The local guard stays after core#550 ships
  (it is the scorer's boundary regardless of the core version).

- **README branding banner, hot-linked from the hub (Issue #565).** One image
  line under the H1 points at the hub's canonical per-repo preview
  (`stSoftwareAU/NEAT-AI` `docs/brand/social-previews/neat-ai-scorer.png`,
  1280×640), so a hub re-render propagates automatically and no image file is
  committed here. `scripts/check-readme-banner.sh` (in `quality.sh`, and in CI
  via `tests/scripts/readme_banner.bats`) fails the gate when the banner goes
  missing, drifts away from the H1, points at a repo-local or wrong-repo
  image, or loses alt text naming the project.
- **`docs/self-tuning.md` — the self-tuning policy, tier tables and #544
  roll-up (Issue #550).** One document now carries the full detection → tier →
  knob mapping (worker ceiling, record-size tier, read-chunk RAM ceiling,
  aggregate read budget, GPU scratch budget), the fallback behaviour when a
  probe is unavailable, the fleet tier table with the knob values each machine
  family resolves, and the per-knob outcome of every #544 sub-issue including
  the two `negative-result` retunes. The `NEAT_SCORER_*` variables are
  documented — in `README.md` and `docs/performance-baseline.md` as well — as
  **emergency escape hatches, not per-host configuration**.
  `scripts/check-self-tuning-docs.sh` (in `quality.sh`, and therefore CI) fails
  the gate on a tier row that disagrees with the shipped constants, on a
  `NEAT_SCORER_*` environment read with no entry in the escape-hatch table, and
  on either document losing the emergency-only wording; the fleet tier table
  itself is pinned by
  `host_resources::tests::every_fleet_tier_resolves_the_documented_knobs`.

### Changed

- **Build profiles: fast dev, fully optimised release (Issue #568).**
  Workspace root `Cargo.toml` now sets
  `[profile.dev] debug = "line-tables-only"` (keeps panic file:line, drops
  full DWARF) and workspace-wide `[profile.release]`
  `opt-level = 3` / `lto = "fat"` / `codegen-units = 1` (no longer scoped only
  to the `rust_scorer` package). Same-host fleet builds pick up
  `-C target-cpu=native` from `.cargo/config.toml` for non-`wasm32` targets;
  an exported `RUSTFLAGS` still replaces those config rustflags, so
  `./quality.sh` / CI stay portable. PGO remains a separate opt-in.

- **Read-chunk defaults are reader-count aware, and the dead 256 MiB read
  ceiling is gone (Issue #549).** `read_tuning` now picks the chunk from three
  bounds — the record-size tier, the host-RAM tier, and each reader's share of a
  named `aggregate_read_budget_bytes` (64 MiB, 256 MiB on a ≥ 64 GiB host, never
  more than RAM / 16). The aggregate total was already bounded since Issue #529,
  but by dividing `max_read_bytes` — the *override clamp* — inside
  `stream_score`, so the chunk `read_tuning` chose was silently overridden and
  `--host-report` printed a figure up to 6× wider than any reader actually held.
  **Every fleet tier keeps a byte-identical resident buffer** (pinned per tier in
  `stream_score::tests::shipped_per_reader_buffer_is_unchanged_by_the_reader_aware_default`):
  this moves the arithmetic, not the answer. `host_resources::max_read_bytes` is
  now a flat 64 MiB on every host — its `≥ 64 GiB → 256 MiB` tier was selectable
  by no built-in default, and the 256 MiB figure it actually supplied is now the
  large-RAM aggregate budget. `--host-report` gains `file_read_workers` and
  `aggregate_read_budget_bytes` (schema `neat-scorer-host-report/3`). The
  small-record 2 MiB path, the `NEAT_SCORER_READ_BYTES` override, its clamp and
  whole-record alignment are unchanged. No tier's chunk was retuned: this host
  could not produce usable sweep numbers (five *identical* configurations varied
  2× in median under production load), recorded in
  `docs/performance-baseline.md`.

### Fixed

- **`dual_role_parity` no longer demands bit-exact equality from a reduction
  that is free to re-associate (Issue #585).**
  `directory_scoring_agrees_between_the_forms_and_separates_the_dropped_one`
  asserted `==` between the relay-free creature's directory-pipeline score and
  its relay workaround's, and failed by 2 ULP
  (`1.3229378675896557` vs `…73`). The cause is not the architecture it was
  reported on and not the extra `IDENTITY` relay: directory scoring folds each
  creature's chunk from as many `f64` partial sums as that creature was allotted
  workers, and `workers_per_creature_split` allots a **ragged** count when
  `activation_threads` is not a multiple of the population (3 creatures on 8
  threads → `[3, 3, 2]`, Issue #537). Two creatures then reduce the identical
  per-record errors in a different association order. The reported failure
  reproduces bit-for-bit under `NEAT_SCORER_ACTIVATION_THREADS=8` on aarch64 and
  disappears at `6`, `7` or `12`. The parity contract now states a bound per
  comparison: **bit-exact** for every per-record activation and for the
  whole-corpus loss reduced in one partition (new
  `the_whole_corpus_loss_is_bit_identical_between_the_forms`, which calls
  `mse_sum_batch_packed` over all 2,048 records), **`1e-12` relative** for the
  directory-pipeline score, and the unchanged **`1e-3` relative** cross-backend
  tolerance. Measured drift across thread counts `1..=16` is ≤ `6.1e-15`; a
  dropped branch edge still moves the loss by `9.0e-3`, so the guard separates a
  real divergence by ten orders of magnitude. New
  `multi_score::tests::a_ragged_worker_allotment_partitions_the_same_chunk_differently`
  pins the mechanism, and the README
  "Synapses are keyed by `(from, to, type)`" section carries the bound table.
  No production scoring code changed.

- **A `wgpu` device lost mid-run falls back to CPU instead of panicking
  (Issue #583).** `wgpu` reports a lost device *fatally* — `Device::poll` calls
  `handle_error_fatal`, which `panic!`s — so no `Result` the GPU runner returns
  could report it. On a headless Linux host (no session, no `XDG_RUNTIME_DIR`)
  the panic exited **101**, the NEAT-AI batch bridge turned that into a
  `ScorerStrictError`, and a 1075-second evolve stage died with no result. New
  `rust_scorer/src/gpu/device_loss.rs` catches the unwind at the run boundary
  and classifies it: under `--gpu auto` a lost device logs **one** grep-able
  `[gpu] auto fallback to CPU directory mode: …` line and the CPU pipeline
  finishes the batch — valid JSON, `gpuBackend: "cpu-fallback"`, exit 0, exactly
  where a missing adapter already lands. Under `--gpu on` the run still fails,
  but with a diagnostic and exit 1 rather than a panic and exit 101. Any other
  GPU abort is caught too, reported as its own variant so the log does not blame
  the environment for a bug, and the Issue #273 `map_async` readback errors keep
  their existing behaviour. The default panic dump is suppressed **only** for a
  device-loss panic inside the guard, so a genuine bug is never silenced. Also
  fixed alongside it: `BatchedRunner::score_chunk` discarded the `Device::poll`
  result, so a poll timeout let the readback map a buffer of undefined contents
  and report it as a score — it is now a recoverable `Err`.

- **`RMSE` docs no longer read as a redundant alias of `MSE` (Issue #556).**
  The README cost-table row and the paragraph beneath it said `RMSE` "ranks
  identically to MSE", which invited the question of why it exists at all.
  Both now state the two facts separately: `sqrt` is monotonic, so creature
  *ordering* matches `MSE`, while the *reported score* genuinely differs — it
  is in the target's own units. New `scripts/check-rmse-docs.sh` (wired into
  `quality.sh`, covered by `tests/scripts/rmse_docs.bats`) keeps the old
  wording from returning to the row, the paragraph, or the `CostKind` rustdoc.
  Documentation only — `--cost RMSE` and its computation are unchanged.

- **PR auto-format syncs `Cargo.lock` to latest neat-core (Issue #542).** The
  auto-format job now runs `cargo update -p neat-core` after `cargo fmt`, so
  every PR refreshes the path-dependency lock entry against the checked-out
  NEAT-AI-core `Develop`. That stops workers reprinting
  `Updating neat-core vX -> vY` after every `model_fetch` hard-reset of a
  stale lock. The Issue #252 `neat-core.expected-version` gate is unchanged
  (still deliberate). This PR also acknowledges neat-core `0.9.0` in the
  baseline and commits the matching lock sync.

### Added

- **GPU capability sensing and scratch-budget clamps (Issue #548).**
  `HostResources` now carries `gpu: Option<GpuCapability>` — backend label,
  whether adapter memory is unified with system RAM or discrete VRAM,
  `max_storage_buffer_binding_size` and `max_compute_workgroups_per_dimension`.
  It is cached once per process by `gpu::select_adapter` from the adapter that
  call already creates, so sensing **never** initialises a `wgpu` device of its
  own: `--gpu off` and the GPU-less x86 Linux hosts sense nothing and keep the
  pre-#548 RAM-only tiering exactly. With an adapter sensed the
  `forward_mse_scratch` budget is **tightened** against what that adapter
  reports — **hard-capped at its `max_storage_buffer_binding_size`**,
  additionally capped at one sixteenth of RAM on unified-memory hosts and at a
  quarter of the binding limit on discrete cards, then floored to a power of two
  so the runner's allocation cannot round back above the limit. The scratch grid
  is also clamped to the device's `max_compute_workgroups_per_dimension`.
  Sensing never *raises* a budget: the retune half of #548 is a
  **negative result** — doubling the budget measured 7.9 % slower on an M4 Pro
  (4 of 4 interleaved pairs), recorded in
  [`docs/performance-baseline.md`](./docs/performance-baseline.md) — so every
  fleet tier keeps its shipped value. `HostResources::with_gpu` pins a synthetic
  adapter for deterministic policy tests; `NEAT_SCORER_GPU_SCRATCH_BYTES` still
  overrides. The RAM-only mid-host special case in
  `gpu/forward_mse_batched.rs` is retired — it re-stated the tier the host
  policy already returned.
- **Performance-core probe (Issue #546).** `HostResources` now carries
  `performance_cpus` beside `cpus`: `hw.perflevel0.physicalcpu` (falling back to
  `hw.physicalcpu`) on macOS, the highest-`cpu_capacity` tier on heterogeneous
  ARM Linux, and the logical CPU count everywhere else — x86, Intel Macs, any
  probe failure. The probe never reports **fewer** cores than it can prove, so
  a host it cannot classify keeps every historical default.
  `HostResources::synthetic_with_performance_cpus` lets policy tests pin a fleet
  tier's P/E split, and `--host-report` reports the count under the new
  `neat-scorer-host-report/2` schema. `default_worker_count` is **unchanged** —
  it still keys off the logical count, because the worker retune needs
  before/after evidence the contended fleet host could not produce; the
  inconclusive A/B is recorded in
  [`docs/performance-baseline.md`](./docs/performance-baseline.md) and the
  retune is tracked in Issue #553.
- **Host knob report and knob sweep harness (Issue #545).** `rust_scorer
  --host-report` prints the detected host (logical CPUs, physical RAM) and every
  resolved knob — `default_worker_count`, `max_worker_count`, `max_read_bytes`,
  `default_training_read_bytes`, `gpu_scratch_bytes` — as one JSON object, each
  tagged `default` or `env` so a fleet operator can see which values an override
  actually moved. It scores nothing, creates no `wgpu` adapter, and so returns
  the same JSON on a GPU-less host and under `--gpu off`.
  `--record-bytes <BYTES>` picks the record width the record-size-adaptive read
  knob is resolved for (default: the 9848 B production width).
  [`scripts/bench-knob-sweep.sh`](./scripts/bench-knob-sweep.sh) sweeps one
  `NEAT_SCORER_*` knob across a caller-supplied value list on the production
  scoring path and reports the median wall-clock per value, prefixed by that
  host's report; it skips cleanly without local inputs (Issue #448) and is
  fail-loud once they are supplied. Measurement only — **no shipped default
  changed**. Fleet baseline for the Apple mid tier recorded in
  [`docs/performance-baseline.md`](./docs/performance-baseline.md).

- **Parallel training-data file reads (Issue #529).** The forward-only fused
  path now streams a multi-file corpus through several concurrent `.bin`
  readers instead of one, removing the serial `f32` unpack and the per-chunk
  fork/join barrier from the critical path. One reader per CPU by default
  (capped at the file count); `NEAT_SCORER_FILE_THREADS=1` restores the single
  sequential reader. Each reader gets its share of the activation budget and of
  one shared read-buffer budget, so neither threads nor memory grow with the
  file count. Measured on an Apple M4 over a 200 MB corpus in 26 files:
  **−56.8 %** wall-clock at 40 B/record and **−45.3 %** at the production
  9848 B record width (`fused_multi_file` Criterion group,
  `docs/performance-baseline.md`). Scores are unchanged — the kept record set is
  identical at every reader count, including under `--sample-rate`. New
  `fileReadWorkers` JSON field reports the resolved reader count when `> 1`.

### Changed

- **RMSE docs separate ordering from the reported score (Issue #556).** The
  README cost table and its prose said `RMSE` "ranks identically to MSE", which
  reads as though `RMSE` is redundant. Both now state the narrower truth —
  `sqrt` is monotonic, so the creature *ordering* matches `MSE`, while the
  *reported score* differs, being in the target's own units — and the
  `CostKind::Rmse` rustdoc says the same. New `scripts/check-rmse-docs.sh`
  (in `quality.sh`, covered by `tests/scripts/rmse_docs.bats`) keeps the
  distinction from collapsing again. Documentation only: `--cost RMSE` and its
  computation are unchanged.

- **One emitter for the creature JSON wire format (Issue #513).** The envelope
  (`input`/`output`/`forwardOnly`/`semanticVersion`) plus the per-neuron and
  per-synapse literal shapes were hand-encoded with `format!` across benches,
  binaries, integration tests and both `src/` fixture modules, so a schema
  change upstream meant the same edit fifteen times. New
  `rust_scorer::fixture_json` owns the emission — `neuron_json`,
  `synapse_json`, `typed_synapse_json`, `creature_envelope`, and the
  `dense_mlp_creature_json` builder that collapses the byte-identical
  `synthetic_creature_json` triplet in the GPU parity tests. Callers keep their
  own loops, shapes and weight formulas, which differ between fixtures on
  purpose.

- **The docs private-repo guard covers the whole archive (Issue #510).** Four
  archived PR summaries — the ones added by the private-repo-reference audit
  itself — still named the private production-data and cluster-data
  repositories, and `scripts/check-docs-private-repo-refs.sh` carved three of
  them out of `in_scope()` on the rationale that they must quote what they
  removed. They need not: all four are now worded at concept level, the
  carve-out is gone, and the match is case-insensitive with `_`/`-` treated as
  word boundaries so lower-case identifier spellings are caught too.

- **One documented home for the workspace binary list (Issue #509).**
  `rust_scorer/Cargo.toml` declares four `[[bin]]` targets, but `CONTRIBUTING.md`
  named three (omitting `gpu_pipeline_alloc_bench`) and `AGENTS.md` named two —
  each doc kept its own copy of a list the manifest owns, so every new binary
  re-opened the drift. Both now cite the README **Binaries** section (given its
  own heading so the citation resolves) instead of restating the list. New
  `scripts/check-binary-list-docs.sh` (run from `quality.sh`, covered by
  `tests/scripts/binary_list_docs.bats`) fails the gate when the README omits a
  manifest binary, or when `CONTRIBUTING.md` / `AGENTS.md` name one.

- **One documented home for the PR-summary archive (Issue #508).** The archive
  — the project's durable cross-machine memory — was split between
  `docs/pr-summary-*.md` (40 summaries, PRs 1–105) and
  `docs/archive/pr-summaries/` (110 summaries, PRs 117+) with no documented
  convention, so an agent mining prior learnings could sweep one location and
  silently miss the other. The 40 root summaries moved into
  `docs/archive/pr-summaries/`, the `.codespellrc` `skip` entry now names the
  archive path so the Issue #21 typo-fixture exemption follows the files, and
  the convention ("summaries live under `docs/archive/pr-summaries/`, one file
  per PR") is recorded in a new `docs/archive/pr-summaries/README.md` and in
  the `CONTRIBUTING.md` pull-request workflow. New
  `scripts/check-pr-summary-archive.sh` (run from `quality.sh`, covered by
  `tests/scripts/pr_summary_archive.bats`) fails the gate on a summary outside
  the archive, an uncovered codespell skip list, or a missing convention doc.

- **README "Output" section describes the shipped `gpuBackend` semantics
  (Issue #507).** The section still said the field reported which `wgpu`
  backend the scorer "would run on" (`"cpu-fallback"` "until GPU kernels
  land"), contradicting the README's own "GPU mode" section and telling
  readers GPU support had not shipped — kernels landed in Issues #82/#83/#182
  and `--gpu auto` has been the default since #83. The paragraph now states
  that the field reports the backend that **actually ran** the scoring kernel
  and names every shipped label. New `scripts/check-gpu-backend-docs.sh` (run
  from `quality.sh`, covered by `tests/scripts/gpu_backend_docs.bats`) derives
  the labels from `GpuBackendLabel::as_str` and fails the gate if the section
  loses the runtime semantics, omits a label, drops the cross-link to the GPU
  mode section, or revives the stale wording.
- **Dead `AGENTS.md` citations now point at a real home (Issue #505).** Four
  places cited `AGENTS.md` sections that never existed — a "Performance Task
  Workflow" and a "Human Escalation" section — so an agent following the
  citation found nothing. Both rules are now written down once, in
  `CONTRIBUTING.md`: the Performance Task Workflow (before/after Criterion
  evidence at the documented corpus size; a change that misses its acceptance
  bar raises no PR — post the numbers, label `negative-result`, close
  `not planned`) and Human escalation (the automation worker holds no
  `workflow` OAuth scope, so `.github/workflows/` changes need a maintainer,
  and `needs-human` always travels with an explanation comment). `README.md`,
  `docs/gpu-scoring-design.md`, `docs/performance-baseline.md` and `AGENTS.md`
  now link those anchors. New `scripts/check-docs-cross-references.sh` (run
  from `quality.sh`, covered by `tests/scripts/docs_cross_references.bats`)
  fails the gate on a dead anchor, a missing canonical section, or a document
  that re-attributes either rule to `AGENTS.md`.
- **Read-chunk docs now describe the shipped adaptive default (Issue #504).**
  The README "Large-record hosts" section still told readers the
  `NEAT_SCORER_READ_BYTES` default was a fixed 2 MiB and that production hosts
  should `export NEAT_SCORER_READ_BYTES=33554432`, contradicting both
  `AGENTS.md` and `rust_scorer/src/read_tuning.rs`, where records ≥ 8000 B
  default to 32 MiB reads. The section now documents the record-size adaptive
  default (with a Mermaid flowchart), keeps the #307 sweep as its supporting
  evidence, and states the 64 MiB `MAX_READ_BYTES` clamp.
  `docs/performance-baseline.md` keeps its dated #307 decision text unedited
  and carries an appended supersession banner. New
  `scripts/check-read-bytes-docs.sh` (run from `quality.sh`, covered by
  `tests/scripts/read_bytes_docs.bats`) reads the constants from
  `read_tuning.rs` and fails the gate if either document drifts again.

- **Acknowledged the neat-core 0.5.0 → 0.8.1 breaking bumps (Issue #252 gate).**
  neat-core removed three dead WASM/SIMD surfaces —
  `apply_derivative_simd_4way` / `derivative_batch_4way` (0.6.0),
  `apply_calculate_error_batch_4way` / `calculate_error_batch_4way` (0.7.0) and
  the unbound `get_training_state_num_*` exports (0.8.0). `rust_scorer`
  referenced none of them, so no scorer code change was required;
  `neat-core.expected-version` is bumped to `0.8.1` with the per-version
  rationale recorded inline.

### Security

- **PAT-bearing push steps hardened against in-job poisoning (Issue #497).**
  `auto-format.yml` and `version-increment.yml` run a script checked out from
  the PR head branch before the step that holds the org-level `ACTIONS_PUSH`
  PAT. That earlier step could append a `PATH` override to `$GITHUB_ENV` or
  plant `.git/hooks/pre-commit`, either of which would execute with `$GH_PAT`
  in scope. Both push steps now pin `git` and `base64` to absolute paths, pass
  `-c core.hooksPath=/dev/null` on every git invocation, and run no repository
  script (the auto-format commit message moved to a step output). Enforced by
  `scripts/check-push-step-hardening.sh` from `quality.sh` and CI. Defence in
  depth only — scoping the credential itself needs an org admin (Issue #498).

### Changed

- **The `rust_scorer` binary now links the library instead of recompiling it
  (Issue #475).** `src/main.rs` declared its own `mod` tree, so the bin target
  built a second, independent copy of every module — the shipped binary could
  drift from the code benches and tests exercise, and the crate needed 17
  `#[allow(dead_code)]` attributes to silence the unused bin-side copy. CLI
  logic moved to `src/cli.rs`; `main.rs` is a thin shim over
  `rust_scorer::cli::main`. All 17 suppressions are gone and ten `pub` items
  that existed only to dodge `dead_code` are now `pub(crate)`, so the lint is
  armed crate-wide. No behaviour or CLI-contract change.

- **neat-core baseline acknowledged at 0.5.0 (Issue #252 gate).** neat-core has
  presented three pre-1.0 breaking bumps since the recorded 0.2.5 baseline, each
  removing API `rust_scorer` does not consume: the deprecated `score_records` /
  `score_records_parallel` wrappers and `RecordBatch::PerRecord` (0.3.0),
  `PredictiveCodingEngine` (0.4.0), and the `wasm_dataset` training-data offload
  (0.5.0). scorer's migration to the flat scoring entry points had already
  landed, so no scorer code change was outstanding; verified by a clean build
  and the full test suite against neat-core 0.5.0.

### Fixed

- **Misaligned training files no longer splice records silently (Issue #476).**
  The native scorer streams every `.bin` file as one
  continuous byte stream, so the `pending` buffer carries a short tail from file
  N straight into file N+1. Any single file whose length is not a whole multiple
  of `record_bytes` therefore produced a bogus spliced record at the boundary and
  shifted every record after it — the run only complained at the very end, with
  `Trailing N bytes (incomplete record) after reading all training files`, naming
  no file, and said nothing at all when two misalignments cancelled out across the
  corpus. The WASM scorer frames records per file and asserts, so hosts that fell
  back to WASM scored a different record set from hosts on native — a small,
  systematic, one-direction score offset across the fleet. New
  `rust_scorer/src/corpus_guard.rs::assert_records_aligned` runs immediately after
  every `find_bin_files(...)` site, before any streaming, and fails loudly naming
  the offending file, its size and the remainder bytes. Zero `record_bytes` is
  rejected rather than dividing by zero, and an unreadable file is an error rather
  than a silent skip. The end-of-stream trailing-bytes checks stay as a backstop.
  No `neat-core` change.

### Removed

- **Scorer-local dead-code audit (Issue #470).** Re-ran the superseded
  `neat-core` API check across `rust_scorer/{src,tests,benches}` — **0 hits**
  for `score_records` / `score_records_parallel`; scoring still goes through
  the fused packed path (`neat_core::loss::mse_sum_batch_packed` and its
  `mae_`/`mape_` siblings). Verified every `#[allow(dead_code)]` site against
  the consumer its comment names and cleared what no longer held: the
  `env_tuning` / `read_tuning` module copies in
  `rust_scorer/src/bin/cost_scan_bench.rs` were declared but never referenced
  and have been deleted, and the now-reachable `GpuContext` and
  `score_from_creature_dir_gpu_sampled` lost their vestigial attributes (21 →
  17 sites). Also dropped the never-read `creature: &CreatureExport` parameter
  from `stream_score::accumulate_cost_sum_forward_only_fused` and its
  `_sampled` variant — `TrainingDataConfig` already carries the input/output
  widths the fused reader needs. No behaviour change.

### Changed

- **`--gpu auto` routes shallow scratch pools to GPU (Issue #467).** Issue #317
  kept every `ScratchOnly` directory pool on CPU based on the **deep**
  production shape (~1666 hidden). A creature with thousands of inputs but only
  a handful of hidden neurons — the 2461-input / 19-hidden Enceladus shape — is
  scratch-routed only because inputs count towards `num_neurons`, and it is
  **45–50 % faster on GPU** at N=50–63 on an Apple M4 Pro (`--gpu on` 2.95 s vs
  `--gpu off` 5.44 s at N=50; 3.52 s vs 7.08 s at N=63), well clear of the ≥ 3 %
  win gate. `auto` now keeps GPU for a scratch-only pool whose creatures all
  have ≤ 256 **non-input** neurons (`MAX_SHALLOW_NON_INPUT_NEURONS` /
  `directory_pool_is_shallow`) and prints no topology fallback note for them;
  deep scratch-only and mixed pools are unchanged. `auto` also now runs the
  creature-loading topology probe **once** (shared between the routing decision
  and the fallback note) instead of twice. New harness
  [`scripts/bench-shallow-gpu.sh`](./scripts/bench-shallow-gpu.sh) reproduces
  the A/B; numbers and the threshold validation sweep are in
  [`docs/performance-baseline.md`](./docs/performance-baseline.md).

### Added

- **`RMSE` cost function — `--cost RMSE` (Issue #337).** Adds Root Mean Squared
  Error to the `--cost` selector. `RMSE` reuses the existing MSE squared-error
  accumulation unchanged on **both** the CPU and GPU paths (the
  `forward_mse_batched` kernel is shared — **no new kernel**) and differs only by
  a single host-side `sqrt` applied at finalisation via the shared
  `CostKind::finalise_mean` helper. It therefore ranks creatures identically to
  `MSE` while reporting interpretable, same-unit magnitudes, and carries **no
  performance difference versus `MSE`** on either backend. The resolved name is
  echoed back as the `costName` JSON field, and `--gpu on` accepts `RMSE` (it is
  GPU-supported, not a hard error). Documented in the README "Cost function
  selector" section.

- **Record-level `--sample-rate` sub-sampling in the forward-only streaming
  reader (Issue #310, multi-fidelity fitness).** New `--sample-rate <f>`
  (`(0, 1]`, default `1`) and `--sample-phase <u64>` (default `0`) flags make the
  reader deterministically keep a stratified subsample of the corpus — record
  `i` is kept iff `floor((i+1)·rate) > floor(i·rate)` — in a single pass with **no
  second corpus on disk**. The stride matches the TypeScript consumer
  (NEAT-AI#3257) so both agree on which records survive, and a stateful sampler
  threads the global record index through `run_io_loop` so the kept set is
  independent of chunk boundaries. Sampling applies uniformly to the fused
  single-creature, multi-creature CPU, GPU directory, and recurrent paths. When
  sub-sampling runs, `error`/`score` are over the kept subset, `recordCount` is
  the sampled count, and a new `sampleRate` JSON field echoes the effective rate
  (absent for a full-corpus run, so the default JSON is unchanged). Out-of-range
  rates fail loud with a non-zero exit. Synthetic CPU benchmark (1.5 M records,
  4→128→2 forward-only creature): `0.5`→1.76×, `0.25`→3.15×, `0.1`→5.67×
  wall-clock speed-up. Lighting this up on the production corpus is gated on
  production data + a human (rank-correlation gate on NEAT-AI#3256 / #3257); the
  scorer does not auto-release.
- **Expand GPU squash coverage to every point-wise activation (Issue #305).**
  The `forward_mse_batched` / `forward_mse_scratch` WGSL kernels now inline all
  32 point-wise squashes (`SquashType` 0..=31 — SELU, GELU, SINE, ABSOLUTE,
  BENT_IDENTITY, Cube, HARD_TANH, …), matching the CPU `apply_squash` +
  `apply_limit_range` pipeline, instead of only IDENTITY/RELU/LOGISTIC/TANH. A
  production creature mixing the wider set is now GPU-hostable rather than
  falling back to CPU on ~95.8 % of its neurons (Scorer#299). The six aggregate
  squashes (32..=37: MINIMUM/MAXIMUM/IF/HYPOT/HYPOTv2/MEAN) combine the
  individual weighted inputs rather than their sum, so they stay CPU-only.
  Constant neurons are also rejected by the pre-flight
  (`GpuPrepareError::ConstantNeuron`) — the CPU returns a clamped bias and
  ignores their synapses, which the kernel cannot reproduce, so a creature
  carrying one (the production creature has 3) falls back to CPU rather than being
  silently mis-scored. CPU↔GPU parity across all 32 point-wise squashes is asserted on Apple M4 /
  Metal by `cpu_vs_gpu_pointwise_squash_coverage`. The CPU path and the
  `auto_should_use_gpu` per-path default are unchanged; a new optional
  `BENCH_SCORING_HIDDEN_SQUASH` bench env var drives the GPU-vs-CPU A/B on the
  production squash mix.

### Changed

- **Reword private-repo mentions in the changelog and archived PR summaries to
  concept level (Issue #453).** Historical documentation named a private
  `stSoftwareAU` repository; a public repo must be self-contained, so those
  incidental mentions now describe the production creature, corpus and hosts by
  their properties instead. A new guard
  (`scripts/check-docs-private-repo-refs.sh`, wired into `quality.sh`, with BATS
  coverage in `tests/scripts/docs_private_repo_refs.bats`) keeps `CHANGELOG.md`
  and everything under `docs/` clean, completing the README (#450), source
  (#452) and automation (#451) guards. Documentation only — no code change.

- **Drop the push-to-`Develop` trigger from the CI checker workflow (Issue
  #370).** `ci.yml` runs the heavy test/lint/scan gate; as a *checker* it should
  gate the pull request, not re-run post-merge. The `push:` trigger targeting the
  default branch `Develop` duplicated the run that already gated the PR — wasting
  CI minutes and risking a red tick on `Develop` for a check that already passed.
  The workflow now fires on `pull_request` and `workflow_dispatch` only.
  Deploy/publish/release workflows are unaffected (they must keep firing on
  push). A new guard (`scripts/check-ci-push-trigger.sh`, wired into
  `quality.sh`, with BATS coverage in `tests/scripts/ci_push_trigger.bats`)
  rejects any re-added push-to-`Develop` trigger while leaving the legitimate
  `pull_request` filter on `Develop` untouched.

- **Extract the NEAT-AI-core checkout + symlink block into a local composite
  action (Issue #401).** The "checkout `stSoftwareAU/NEAT-AI-core` + symlink the
  sibling path Cargo expects" pair was copy-pasted across seven call sites in
  five workflows (`ci.yml`, `auto-format.yml`, `cargo-quality.yml`, `sbom.yml`,
  `security.yml`) and had already drifted. It now lives once in
  `.github/actions/setup-neat-core/action.yml`; every consumer calls
  `uses: ./.github/actions/setup-neat-core`, so the next path-strategy change is
  a one-file diff. The composite sets `persist-credentials: false` (least
  privilege) and opens its symlink script with `set -euo pipefail`. A new guard
  (`scripts/check-neat-core-composite-action.sh`) rejects any re-inlined copy,
  and the path-strategy, run-block-safety, and action-version-pinning guards now
  also scan `.github/actions` so the extracted block stays covered.
- **Drop the redundant `cargo check` step from the CI `quality` job (Issue
  #403).** `cargo clippy` (Run linter) drives the same rustc front-end over the
  identical `--all-targets --all-features` scope with `-D warnings`, so it is
  the strict type-check gate — the separate `Check types` step could only pass
  once clippy already had and did not reuse clippy's artefacts, adding wall-clock
  to the heaviest job for no coverage. The README "matches CI" block, its
  alignment guard (`scripts/check-readme-ci-alignment.sh`), and `AGENTS.md` are
  updated to match; the guard now rejects a re-introduced standalone
  `cargo check`.
- **Document the recommended `NEAT_SCORER_READ_BYTES` for large-record production
  hosts (Issue #307).** Swept `NEAT_SCORER_READ_BYTES` ∈ {2, 8, 16, 32, 64} MiB
  on the #296 production fixture (9848-byte records). Larger aligned reads
  recover ~20–24 % on the single-creature and multi-creature production groups
  (sweet spot 16–32 MiB) by giving the Rayon worker pool bigger per-chunk
  batches — a chunk-count amortisation effect that only helps large records.
  The global default stays **2 MiB** (the gain is record-size specific and the
  sweep host was contended, not the quiet host the merge gate requires); the
  README now documents exporting `NEAT_SCORER_READ_BYTES=33554432` (32 MiB) on
  production hosts, and `docs/performance-baseline.md` records the sweep table. No code
  or default change.
- **Acknowledge the neat-core 0.1 -> 0.2 breaking bump in the version-baseline
  gate (Issue #252).** `neat-core.expected-version` recorded `0.1.46` while the
  sibling neat-core had advanced to the 0.2 line, so `check-neat-core-version.sh`
  (CI `validation` job) and the `neat_core_version_gate.bats` real-repository
  test both failed the breaking-bump gate. The only breaking boundary crossed is
  neat-core #177 (`SynapseData::from_index` u32 -> u16), whose scorer handling
  already landed in milestone #257; a clean `cargo build -p rust_scorer` and the
  full scorer test suite pass against the sibling. Bumped the recorded baseline
  to `0.2.5` to record that handling; patch drift within the 0.2 line is
  non-breaking.

### Added

- **Crate-level rustc lint hardening (Issue #274).** The workspace previously
  configured only Clippy lints, leaving rustc's own (`rust`) lint groups
  unenforced at the source-tree level. The root `Cargo.toml` now declares a
  `[workspace.lints.rust]` table denying `unsafe_op_in_unsafe_fn` and `unused`
  (inherited by `rust_scorer` via `[lints] workspace = true`), and
  `rust_scorer/src/lib.rs` adds `#![warn(missing_docs)]` scoped to the library
  surface (the binary targets are doc-noisy). Per-lint denies are used instead
  of a blanket `#![deny(warnings)]` so a future compiler warning does not break
  the build unexpectedly. The posture is validated by
  `scripts/check-rust-lints.sh` (run locally via `./quality.sh`) and covered
  end-to-end by `tests/scripts/rust_lints.bats`. Documented in the README.

- **CI gate against an unhandled breaking neat-core bump (Issue #252).** The
  `neat-core` dependency stays an unpinned `path` dependency that tracks head
  (kept by design), so a new version-baseline gate now guards against silently
  consuming a breaking change. Scorer records the last-handled neat-core
  version in the checked-in `neat-core.expected-version` file;
  `scripts/check-neat-core-version.sh` (run in the CI `validation` job and
  locally via `./quality.sh`) reads the sibling
  `../NEAT-AI-core/Cargo.toml` `[workspace.package] version` and **fails**
  when neat-core's breaking component (major for `>= 1.0`, minor for pre-1.0)
  exceeds the baseline — forcing a deliberate upgrade. Documented in the
  README and CONTRIBUTING; covered by `tests/scripts/neat_core_version_gate.bats`.

- **stderr note when a non-MSE `--cost` forces CPU fallback in directory
  mode (Issue #205).** Under the default `--gpu auto`, selecting a non-MSE
  `--cost` makes `auto_should_use_gpu` return false, so the directory path
  runs on CPU. The fallback was otherwise silent — only the
  `gpuBackend: "cpu-fallback"` JSON field hinted at it. The scorer now prints
  one informational `[gpu] auto fallback to CPU directory mode: cost <NAME>
  is not GPU-supported ...` line to stderr, mirroring the existing
  `--gpu on` / GPU-runner fallback messages and naming the cost as the reason.
  MSE / GPU-supported costs and explicit `--gpu on|off` are unaffected
  (no extra output). New `gpu::auto_cost_fallback_note` helper, unit-tested
  in `gpu/mod.rs` and end-to-end in `tests/directory_mode_tdd.rs`.
- **CI lint gate for GitHub Actions (Issue #195).** New
  `.github/workflows/actionlint.yml` runs [actionlint](https://github.com/rhysd/actionlint)
  on every pull request and on pushes to the default branches, so workflow
  regressions (invalid `runs-on` labels, broken `${{ }}` expressions, unknown
  `uses:` inputs, shellcheck findings in `run:` scripts) fail the build. The
  actionlint binary is downloaded from a version-pinned upstream release — no
  third-party wrapper action enters the supply chain. The workflow is validated
  by `scripts/check-actionlint-workflow.sh` (invoked from `quality.sh`) and
  covered end-to-end by `tests/scripts/actionlint_workflow.bats`.
- **Large creatures now run on the GPU (Issue #182).** New
  `forward_mse_scratch` WGSL kernel holds each thread's activations in a
  runtime-sized `storage` buffer instead of the 256-element `private` array of
  `forward_mse_batched`, lifting the 256-neuron cap. The host routes creatures
  above 256 neurons to the new kernel and bounds the activation scratch with a
  memory budget (`NEAT_SCORER_GPU_SCRATCH_BYTES`, capped to the device's max
  storage-buffer binding size) plus a grid-stride loop over records. CPU↔GPU
  parity is verified up to 4010-neuron creatures.
- `CONTRIBUTING.md` — contributor guide summarising the local gate
  (`./quality.sh`), prerequisites, coding standards, and the pull request
  workflow
- `CHANGELOG.md` — this file, following Keep a Changelog, to record changes
  alongside the automated `rust_scorer` version bumps.

### Changed

- **`./quality.sh`'s `cargo upgrade` step is now opt-in (Issue #210).** The
  default gate is read-only against `Cargo.lock` / `Cargo.toml` — running
  `./quality.sh` to validate an unrelated change no longer bumps dependency
  versions in the working tree. The upgrade behaviour is preserved behind an
  explicit opt-in: `./quality.sh --upgrade` or `QUALITY_UPGRADE=1 ./quality.sh`.
  The step now lives in `scripts/cargo-upgrade.sh`, covered end-to-end by
  `tests/scripts/cargo_upgrade.bats`. Routine, quarantine-gated bumps continue
  to go through `./bump-deps.sh` (Issue #105).
- **Input-reachable `assert!`/serialise `expect` panics are now structured
  errors (Issue #201).** `scoring::value_penalty`, `compute_score_components`,
  `complexity_penalty` and `calculate_score` return `Result<_, String>` and
  emit a clear message for negative/non-finite weights, biases or average
  errors instead of aborting the process via a release-build panic. The
  `main` serialisation step routes `serde_json` failures through the standard
  `eprintln!("Error: ...")` + `exit(1)` path rather than `expect`. Pure
  internal-math invariants (penalty/score bounds) stay as `debug_assert!`.
- The GPU pre-flight (`multi_score::gpu_directory_compatible`) and
  `build_batched_network_data` no longer reject creatures above 256 neurons —
  they route to `forward_mse_scratch`. Only an unsupported squash, a shape
  mismatch, or an absurd neuron count (> `MAX_NEURONS_ABSOLUTE`) now forces a
  CPU fallback (Issue #182). The shared WGSL `squash` clamps its input so large
  pre-activations cannot overflow Metal's `tanh`/`exp` to `NaN`.
- CI now enforces the documentation floor: `CONTRIBUTING.md` and
  `CHANGELOG.md` are listed in the `validation` job's required-files check
  (`.github/workflows/ci.yml`), guarded by `tests/scripts/docs_floor.bats`.
- `SECURITY.md` now documents an emergency dependency-bump procedure that
  points a responder at `bump-deps.sh --quarantine-hours 0` for an out-of-band
  supply-chain fix. `scripts/check-security-policy.sh` enforces the new section
  as a sixth rule (Issue #171).
