## Summary

The three jobs that push commits to pull requests (`auto-format.yml`,
`family-sync.yml` and `version-increment.yml`) no longer use the shared,
long-lived `ACTIONS_PUSH` token. They push only with a GitHub App token that is
minted on each run, covers this repository alone and expires within an hour. If
it cannot be minted, the job fails and nothing is pushed.

- **Workflows:** `bot-push` is pinned to NEAT-AI-core v0.51.10, `push-pat` is
  gone, and `allow-github-token: "false"` turns off the `GITHUB_TOKEN` fallback.
  The `commit` jobs drop from `contents: write` to `contents: read`. Triggers,
  job names and conditions are unchanged.
- **Gate:** `scripts/check-bot-push-callers.sh` now parses the workflow YAML and
  refuses any return to a shared token, a fallback or a hidden failure.
- **Docs:** the README "Bot-push credential" section covers set-up, what each
  failure looks like, and how to carry on while the App is missing.

> [!WARNING]
> **The push App is not set up for this repository yet.** Until it is, a pull
> request that needs a formatting, pin or version commit shows a failed `commit`
> job. That job is not a required check, so it does not block the merge by
> itself.
>
> Owner step: install the push App on this repository with **Contents: Read and
> write**, and set the `ACTIONS_PUSH_APP_CLIENT_ID` and
> `ACTIONS_PUSH_APP_PRIVATE_KEY` Actions secrets. Until then, authors can put
> the change in their own push, as the README describes.

Closes #736

## Spec

### Intent and Rationale

- A leaked `ACTIONS_PUSH` reaches the whole organisation and does not expire.
- `GITHUB_TOKEN` is no substitute: GitHub starts no checks on what it pushes, or
  holds them for approval (Issue #435). An App's push starts them.

### Essential Design Decisions

- The released `bot-push` v0.51.10 already fails closed with these inputs, so
  this does not wait for stSoftwareAU/NEAT-AI-core#1170, which is still open and
  removes the fallback inputs. Once that ships, the `allow-github-token` line
  can go, with the gate's rule for it.
- The gate parses YAML with PyYAML, a new local prerequisite, because line
  matching misses quoted, wrapped and flow-style forms. Without PyYAML it fails.
- `check-bot-push-callers.sh` is the one owner of the credential and "no write
  scope" rules. The two per-workflow checks keep only their top-level
  `contents: read` rule.
- The version goes to 1.1.148 here, because the bot cannot push the bump until
  the App exists.

### Undiscoverable Facts

- Intent revalidation: clear — reviewed Develop@1141b26b0826 — since
  2027-01-01T07:26:37Z (issue opened) — 0 overlapping, 0 cited by an owner, 0
  delivered by this issue. Classification: **actionable**.
- The organisation shares only `ACTIONS_PUSH`, `CODECOV_TOKEN` and
  `GITLEAKS_LICENSE` with this repository, and it has no secrets of its own
  (names listed through the API on 2 January 2027; no value was read).
- The live `Develop` ruleset requires 12 checks, and no `commit` job is one.
- Runs that Dependabot starts get no Actions secrets, so `bot-push` leaves the
  change out with a warning and the job passes. Before, they could fall back to
  `GITHUB_TOKEN`.

## Evidence

CI configuration and shell checks only: no visual surface, so no screenshot.

```mermaid
flowchart LR
    A[Script job, read-only, no secret] -->|patch| B{App secrets set?}
    B -->|no| F[Job fails, nothing pushed]
    B -->|yes| C{App grants a token?}
    C -->|no| F
    C -->|yes| D[bot-push commits and pushes]
    D --> E[synchronize event, normal checks run]
```

- **Fails closed:** the push step from `bot-push` v0.51.10 was run against a
  temporary repository with no push token and with `GITHUB_TOKEN` and `GH_TOKEN`
  set in the environment. It printed `No push credential`, exited 1 and left the
  branch unchanged. As `dependabot[bot]` it warned, exited 0 and also left the
  branch unchanged.
- **The gate on the old workflows:** 12 findings, four in each of the three
  files (shared token, write scope, `push-pat`, no `allow-github-token`) and
  none in the other 12 workflows. On this branch: no findings.
- **Quality gate: `./quality.sh` exits 101 in this aarch64 container**, on one
  Rust test:
  `rust_scorer/tests/one_creature_parity.rs::it_reports_the_error_the_command_line_does`.
  It fails with the same two numbers on an untouched `Develop` checkout
  (1141b26). This PR changes no Rust source. Filed as #738.
- The stages after that test were run on their own and passed: library-only
  clippy and tests, `cargo doc` and the release build. With `--no-fail-fast`,
  that test was the only Rust failure.
- Issues cited: `#736: Migrate routine CI/CD writers to repository-scoped
  short-lived credentials`; `#738: one_creature_parity fails on aarch64: MSE
  differs by 4e-11, tolerance is 1e-12`.

## Acceptance Criteria

<!-- vibe-spec-review inputs="diff+issue-body" -->

- **met** — Automated tests/static workflow validation demonstrate preserved routine trigger and downstream check semantics — evidence: `tests/scripts/bot_push_callers.bats::a checking workflow that drops synchronize fails` and `::a caller not started by pull_request fails` — reviewer: met
- **met** — minimum job rights — evidence: `tests/scripts/bot_push_callers.bats::a commit job with contents: write fails` and `::contents: write on the script job of auto-format fails` — reviewer: met
- **met** — successful scoped credential handling — evidence: `tests/scripts/bot_push_callers.bats::the shipped workflows pass, and all three bot pushes are inspected` and `::an App key with a fallback token fails` — reviewer: met
- **met** — a visible failure without ambient fallback when credentials are unavailable — evidence: `tests/scripts/bot_push_callers.bats::a caller that drops allow-github-token fails` and the fail-closed run above — reviewer: partial — reason: the reviewer noted that Dependabot-started runs warn instead of failing; that is the canonical action's contract, it uses no fallback, and a failure there would turn Dependabot pull requests red for a secret GitHub never gives them
- **met** — The default-branch workflow definitions no longer depend on shared-credential paths for routine operation; obsolete legacy wiring is removed — evidence: `.github/workflows/auto-format.yml`, `.github/workflows/family-sync.yml`, `.github/workflows/version-increment.yml` — reviewer: met
- **met** — Normal checks continue to run automatically. Add focused documentation if necessary — evidence: `README.md` "Bot-push credential" section — reviewer: partial — reason: the reviewer could not confirm the unset secrets or the ruleset from the diff; both were read from the GitHub API in this run
- **unrequested** — version 1.1.147 to 1.1.148 — reviewer: unrequested — reason: each PR carries a bump, and the bot cannot push it until the App is set up
- **unrequested** — `tests/scripts/auto_format.bats` fixtures rebuilt on one valid fixture — reviewer: unrequested — reason: most carried the retired write scope, and now each breaks one rule and asserts that rule's message
- **unrequested** — PyYAML as a local prerequisite — reviewer: unrequested — reason: the gate has to read workflow structure, not single lines

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

- **violation** — Writing a gate over text: line-based write-scope rule missed quoted and flow forms — evidence: `scripts/check-auto-format-workflow.sh:64` — reason: fixed in this diff
- **violation** — Writing a gate over text: `if ! git push; then` and `(git push)` were not caught — evidence: `scripts/check-bot-push-callers.sh:69` — reason: fixed in this diff
- **violation** — Every outcome of a branch needs a test: the parser-failed branch had none — evidence: `scripts/check-bot-push-callers.sh:288` — reason: fixed in this diff
- **violation** — A code change owes a docs change: stale `contents: write` comment — evidence: `scripts/check-workflow-action-versions.sh:9` — reason: fixed in this diff
- **violation** — Test header claimed a guard that never failed — evidence: `tests/scripts/bot_push_callers.bats:5` — reason: fixed in this diff
- **violation** — Test relied on GNU `sed` newlines — evidence: `tests/scripts/auto_format.bats:186` — reason: fixed in this diff
- **clean** — Australian English, no dummy or "how" tests, named tests exist, tests use their own temporary directories, no secret printed or widened, failures are loud, look-alikes are tested

The worst finding on the Spec side was the Dependabot case; on the Standards
side, the write-scope rule that could be evaded.

## Test Plan

`bats tests/scripts`: 719 of 719 passed on the final code. `actionlint` on the
three workflows and `shellcheck` on the changed scripts also passed.

- `tests/scripts/bot_push_callers.bats`: new cases for the shared token in
  dotted, bracketed, lower-case, wrapped, bare `if:` and `workflow_call` forms;
  every-secret reads; `secrets: inherit`; the App secrets outside `bot-push`; a
  missing or `"true"` `allow-github-token`; write scopes on any job; ignored or
  skipped failures; an environment; a stored checkout credential; skip-CI
  markers; lost triggers; pushes of its own; an unparsable workflow; and a
  missing or crashing parser. Look-alikes that must pass: comments, an unquoted
  `false`, `git config push.default` and a `closed`-only workflow. The cases for
  the new rules failed against the old script.
- `tests/scripts/auto_format.bats`: also checks that the generated commit
  message has no skip-CI marker.

**Existing expectations changed, and what covers them now:**

- Two `bot_push_callers.bats` tests required `push-pat` from `ACTIONS_PUSH`. The
  issue retires that token, so they now require its absence.
- `auto_format.bats` "fails when ACTIONS_PUSH push token is missing" is now
  "fails when the push does not go through bot-push". The credential half is
  covered by `bot_push_callers.bats`.
- `family_sync_workflow.bats` "a workflow whose pushing job cannot write fails"
  is removed: the pushing job must now be read-only. Write scopes on any job are
  refused in `bot_push_callers.bats`.
- The other rewritten `auto_format.bats` tests keep their rule and now assert
  its exact message.

**Not checked:** a real App push and the checks it starts, because the App is not
set up here. Commit messages built from an expression, as in `auto-format.yml`,
cannot be read by the gate; the `auto_format.bats` test covers that script's
output instead. The shell tests were not run on macOS.
