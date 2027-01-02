#!/usr/bin/env bats
# Tests for scripts/auto-format.sh and scripts/check-auto-format-workflow.sh
# (Issue #19 — auto-format PR job).
#
# The helper script is invoked from the workflow to (a) detect whether a
# `cargo fmt --all` produced any changes in the working tree and (b) emit
# a deterministic commit message. Running cargo itself is the workflow's
# job — the script takes the resulting working tree as-is and reports on it,
# which keeps these tests hermetic (no Rust toolchain required).

load 'test_helper'

setup() {
  AUTO_FORMAT="${BATS_TEST_DIRNAME}/../../scripts/auto-format.sh"
  WF_CHECK="${BATS_TEST_DIRNAME}/../../scripts/check-auto-format-workflow.sh"
  [ -x "$AUTO_FORMAT" ] || chmod +x "$AUTO_FORMAT"
  [ -x "$WF_CHECK" ] || chmod +x "$WF_CHECK"

  TMP_REPO="$(mktemp -d)"
  (
    cd "$TMP_REPO"
    git init -q
    git config user.email "test@example.com"
    git config user.name "Test"
    echo "hello" >file.txt
    git add file.txt
    git commit -q -m "initial"
  )
  export TMP_REPO

  TMP_WF="$(mktemp -d)"
  export TMP_WF
}

teardown() {
  rm -rf "$TMP_REPO" "$TMP_WF"
}

# --- auto-format.sh --------------------------------------------------------

@test "commit-message prints a deterministic message mentioning rustfmt, lock sync, and issues" {
  run "$AUTO_FORMAT" --commit-message
  [ "$status" -eq 0 ]
  first="$output"

  run "$AUTO_FORMAT" --commit-message
  [ "$status" -eq 0 ]
  # Deterministic across invocations.
  [ "$output" = "$first" ]
  [[ "$output" == *"rustfmt"* ]]
  [[ "$output" == *"neat-core"* ]]
  [[ "$output" == *"#19"* ]]
  [[ "$output" == *"#542"* ]]
  # A skip marker would leave the bot commit unchecked (Issue #736).
  run grep -iE '\[(skip ci|ci skip|no ci|skip actions|actions skip)\]|skip-checks: *true' <<<"$first"
  [ "$status" -eq 1 ]
}

@test "check-changes exits 1 on a clean working tree" {
  run "$AUTO_FORMAT" --check-changes --repo "$TMP_REPO"
  [ "$status" -eq 1 ]
  [[ "$output" == *"clean"* ]]
}

@test "check-changes exits 0 when the working tree is dirty" {
  echo "dirty" >>"$TMP_REPO/file.txt"
  run "$AUTO_FORMAT" --check-changes --repo "$TMP_REPO"
  [ "$status" -eq 0 ]
  [[ "$output" == *"dirty"* ]]
}

@test "check-changes exits 0 when a new file appears in the working tree" {
  echo "new" >"$TMP_REPO/new.txt"
  (cd "$TMP_REPO" && git add -N new.txt)
  run "$AUTO_FORMAT" --check-changes --repo "$TMP_REPO"
  [ "$status" -eq 0 ]
}

@test "check-changes exits 1 when only an untracked directory is present" {
  # Regression: NEAT-AI-core/ is checked out alongside the workspace as a
  # path dependency but is not a tracked file. cargo fmt cannot modify it,
  # so its presence must not trigger a commit attempt (issue #22 / PR #34).
  mkdir -p "$TMP_REPO/NEAT-AI-core/src"
  echo "fn main() {}" >"$TMP_REPO/NEAT-AI-core/src/lib.rs"
  run "$AUTO_FORMAT" --check-changes --repo "$TMP_REPO"
  [ "$status" -eq 1 ]
  [[ "$output" == *"clean"* ]]
}

@test "unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$AUTO_FORMAT"
}

@test "missing mode prints usage and exits non-zero" {
  run "$AUTO_FORMAT"
  [ "$status" -ne 0 ]
  [[ "$output" == *"Usage"* ]]
}

# --- check-auto-format-workflow.sh ----------------------------------------

write_good_workflow() {
  cat >"$TMP_WF/auto-format.yml" <<'EOF'
# Auto-format PR job (Issue #19).
name: Auto Format
on:
  pull_request:
    types: [opened, synchronize, reopened]
    branches:
      - Develop
      - "milestone/**"
permissions:
  contents: read
  pull-requests: read
jobs:
  auto-format:
    name: Auto-format Code
    runs-on: ubuntu-latest
    if: github.event.pull_request.head.repo.full_name == github.repository
    steps:
      - name: Checkout PR branch
        uses: actions/checkout@v4
        with:
          ref: ${{ github.event.pull_request.head.ref }}
          fetch-depth: 0
          persist-credentials: false
      - name: Install Rust toolchain
        uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt
      - name: Apply cargo fmt
        run: |
          set -euo pipefail
          cargo fmt --all
      - name: Sync Cargo.lock to latest neat-core
        run: |
          set -euo pipefail
          cargo update -p neat-core
      - name: Detect formatting / lockfile changes
        id: detect
        run: |
          set -euo pipefail
          if ./scripts/auto-format.sh --check-changes; then
            echo "changed=true" >>"$GITHUB_OUTPUT"
          else
            echo "changed=false" >>"$GITHUB_OUTPUT"
          fi
      - name: Commit and push rustfmt / lock sync fixes
        if: steps.detect.outputs.changed == 'true'
        uses: stSoftwareAU/NEAT-AI-core/.github/actions/bot-push@abb24d372963153100ef53f6a59fb526aba66614  # v0.51.10
        with:
          branch: ${{ github.event.pull_request.head.ref }}
          commit-message: "fmt"
          allow-github-token: "false"
EOF
}

# break_good <sed-program> — the good fixture with one rule broken, then check.
break_good() {
  write_good_workflow
  sed "$1" "$TMP_WF/auto-format.yml" >"$TMP_WF/broken.yml"
  ! cmp -s "$TMP_WF/auto-format.yml" "$TMP_WF/broken.yml"
  run "$WF_CHECK" --workflow "$TMP_WF/broken.yml"
}

@test "workflow validator passes on a well-formed fixture" {
  write_good_workflow
  run "$WF_CHECK" --workflow "$TMP_WF/auto-format.yml"
  [ "$status" -eq 0 ]
  [[ "$output" == *"OK"* ]]
}

@test "workflow validator fails when pull_request trigger is missing" {
  break_good 's/^  pull_request:/  push:/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"no pull_request trigger"* ]]
}

@test "workflow validator fails when permissions grant more than needed" {
  break_good 's/^permissions:/permissions: write-all/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"'permissions: write-all' grants more than this job needs"* ]]
}

@test "workflow validator fails when a job is granted contents: write" {
  break_good 's/^    runs-on: ubuntu-latest$/&\n    permissions:\n      contents: write/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"a scope is granted write"* ]]
}

@test "workflow validator fails when the top-level contents: read is missing" {
  break_good '/^  contents: read$/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"not 'contents: read'"* ]]
}

@test "workflow validator fails when cargo fmt is not invoked" {
  break_good '/cargo fmt --all/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'cargo fmt --all' invocation"* ]]
}

@test "workflow validator fails when neat-core lock sync is missing" {
  break_good '/cargo update -p neat-core/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'cargo update -p neat-core'"* ]]
}

@test "workflow validator fails when the commit step is unconditional" {
  break_good '/if: steps\.detect/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"commit/push must be conditional"* ]]
}

@test "workflow validator fails when fork PRs would be pushed to" {
  break_good '/head\.repo\.full_name/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"no head.repo check"* ]]
}

@test "workflow validator fails when the push does not go through bot-push" {
  break_good 's|uses: stSoftwareAU/.*|run: git push|'
  [ "$status" -ne 0 ]
  [[ "$output" == *"no bot-push step"* ]]
}

@test "real repository auto-format workflow validates cleanly" {
  # The shipped .github/workflows/auto-format.yml must satisfy every rule.
  run "$WF_CHECK"
  [ "$status" -eq 0 ]
  [[ "$output" == *"OK"* ]]
  [[ "$output" != *"FAIL"* ]]
}
