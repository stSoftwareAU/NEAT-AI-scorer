#!/usr/bin/env bats
# Tests for scripts/check-semgrep-workflow.sh — Issue #47.
#
# NEAT-AI-core#1106: the Semgrep version, its digest, the rule set and the scan
# itself live in NEAT-AI-core's family composite action, which the workflow
# calls pinned to a 40-character core commit SHA; the tests for those moved to
# core.
#
# Exercises the Semgrep workflow validator with synthetic workflow YAML in
# temporary directories so behaviour (exit codes, reported failures) is
# verified end-to-end without mutating the real workflow file.

load 'test_helper'

setup() {
  SCRIPT_UNDER_TEST="${BATS_TEST_DIRNAME}/../../scripts/check-semgrep-workflow.sh"
  TMP_WF="$(mktemp -d)"
  export TMP_WF
  cat >"$TMP_WF/semgrep.yml" <<'EOF'
name: Semgrep

on:
  pull_request:
    branches: ["*"]

permissions:
  contents: read

jobs:
  semgrep:
    name: Semgrep SAST Scanning
    runs-on: ubuntu-latest
    steps:
      - uses: stSoftwareAU/NEAT-AI-core/.github/actions/semgrep@0123456789abcdef0123456789abcdef01234567  # v0.48.5
EOF
}

teardown() {
  rm -rf "$TMP_WF"
}

run_check() {
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/semgrep.yml"
}

@test "passes on the canonical fixture" {
  run_check
  [ "$status" -eq 0 ]
  [ "$(grep -c '^OK   ' <<<"$output")" -eq 3 ]
}

@test "fails when the workflow is not triggered on pull_request" {
  sed -i.bak 's/pull_request:/push:/' "$TMP_WF/semgrep.yml"
  run_check
  [ "$status" -ne 0 ]
  [[ "$output" == *"not triggered on pull_request"* ]]
}

@test "fails when the permissions block is missing" {
  sed -i.bak '/^permissions:/,/contents: read/d' "$TMP_WF/semgrep.yml"
  run_check
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'permissions: contents: read'"* ]]
}

# A copy of the scan drifts from the family's one version, which is what
# NEAT-AI-core#1106 retires.
@test "fails when the scan runs in a container of its own (NEAT-AI-core#1106)" {
  sed -i.bak 's|- uses: stSoftwareAU.*|- run: semgrep ci --config p/default --no-suppress-errors|' \
    "$TMP_WF/semgrep.yml"
  run_check
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not call NEAT-AI-core's family action"* ]]
}

# The organisation requires SHA-pinned actions, so a branch, tag, short SHA or
# malformed SHA is refused: GitHub would not even start the job.
@test "fails when core's action is not pinned to a 40-character SHA (NEAT-AI-core#1106)" {
  cp "$TMP_WF/semgrep.yml" "$TMP_WF/good.yml"
  for ref in Develop v0.48.5 0123456 0123456789abcdef0123456789abcdef012345670; do
    sed "s|semgrep@[0-9a-f]*|semgrep@${ref}|" "$TMP_WF/good.yml" >"$TMP_WF/semgrep.yml"
    run_check
    [ "$status" -ne 0 ]
    [[ "$output" == *"at a commit SHA"* ]]
  done
}

@test "fails when core's action is only named in a comment (NEAT-AI-core#1106)" {
  sed -i.bak 's|- uses: stSoftwareAU|# - uses: stSoftwareAU|' "$TMP_WF/semgrep.yml"
  run_check
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not call NEAT-AI-core's family action"* ]]
}

@test "reports an error when the workflow file does not exist" {
  assert_missing_target_rejected "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/does-not-exist.yml"
}

@test "unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$SCRIPT_UNDER_TEST"
}

@test "real repository semgrep workflow satisfies every rule" {
  run "$SCRIPT_UNDER_TEST"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
}
