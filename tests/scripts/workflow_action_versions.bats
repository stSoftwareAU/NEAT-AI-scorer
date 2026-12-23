#!/usr/bin/env bats
# Tests for scripts/check-workflow-action-versions.sh — Issues #24 and #100.
#
# Drives the validator with synthetic workflow YAML in a temp directory so
# policy behaviour (exit codes, reported failures) is verified end-to-end
# without relying on the real repo workflows staying static.

load 'test_helper'

setup() {
  SCRIPT_UNDER_TEST="${BATS_TEST_DIRNAME}/../../scripts/check-workflow-action-versions.sh"
  [ -x "$SCRIPT_UNDER_TEST" ] || chmod +x "$SCRIPT_UNDER_TEST"

  TMP_WF="$(mktemp -d)"
  export TMP_WF
}

teardown() {
  rm -rf "$TMP_WF"
}

# Forty-character placeholder SHAs used by the synthetic fixtures below.
# The validator only checks the SHA shape (40 lowercase hex chars), so any
# distinct hex string is acceptable for the unit tests.
SHA_CHECKOUT="1111111111111111111111111111111111111111"
SHA_CACHE="2222222222222222222222222222222222222222"
SHA_TOOLCHAIN="3333333333333333333333333333333333333333"
SHA_SHELLCHECK="4444444444444444444444444444444444444444"
SHA_PR="5555555555555555555555555555555555555555"
SHA_DEPREV="6666666666666666666666666666666666666666"
SHA_AUDIT="7777777777777777777777777777777777777777"
SHA_SETUP_NODE="8888888888888888888888888888888888888888"

# A minimal compliant workflow — every action SHA-pinned with the version
# label in the trailing comment. Individual failure tests rewrite a single
# line to break exactly one rule at a time.
write_compliant_workflow() {
  local file="$1"
  cat >"$file" <<EOF
name: Example
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@${SHA_CHECKOUT}  # v5
      - uses: actions/cache@${SHA_CACHE}  # v5
      - uses: actions/setup-node@${SHA_SETUP_NODE}  # v6
      - uses: dtolnay/rust-toolchain@${SHA_TOOLCHAIN}  # stable, frozen 2026-05-18
      - uses: ludeeus/action-shellcheck@${SHA_SHELLCHECK}  # v2.0.0
      - uses: peter-evans/create-pull-request@${SHA_PR}  # v8
      - uses: actions/dependency-review-action@${SHA_DEPREV}  # v5.0.0
      - uses: rustsec/audit-check@${SHA_AUDIT}  # v2 (master HEAD, Node 24, post upstream #48)
EOF
}

@test "passes on a SHA-pinned workflow that satisfies every policy rule" {
  write_compliant_workflow "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -eq 0 ]
  # Issue #360: prove every action line was individually evaluated and passed via
  # the machine-checkable "OK   " marker rather than pinning informational wording.
  [ "$(grep -c '^OK   ' <<<"$output")" -eq 8 ]
  # Issue #136: dependency-review-action and audit-check both now ship on
  # Node 24 (>= v5 and master post #48 respectively) — no Node 20 exceptions
  # remain in the policy. Guard against a regression to the tracked exception
  # path (a genuine behavioural outcome, not just success wording).
  [[ "$output" != *"Node 20 exception, tracked"* ]]
}

@test "fails when an action is pinned to a version tag instead of a SHA" {
  cat >"$TMP_WF/example.yml" <<'EOF'
name: Example
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v5
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"actions/checkout@v5"* ]]
  [[ "$output" == *"not SHA-pinned"* ]]
}

@test "fails when an action is pinned to a branch ref instead of a SHA" {
  cat >"$TMP_WF/example.yml" <<'EOF'
name: Example
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: dtolnay/rust-toolchain@stable
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"dtolnay/rust-toolchain@stable"* ]]
  [[ "$output" == *"not SHA-pinned"* ]]
}

@test "fails when a SHA-pinned action has no trailing version comment" {
  cat >"$TMP_WF/example.yml" <<EOF
name: Example
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@${SHA_CHECKOUT}
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"missing trailing"* ]]
}

@test "fails when actions/checkout version comment is older than v5" {
  write_compliant_workflow "$TMP_WF/example.yml"
  sed -i.bak "s|actions/checkout@${SHA_CHECKOUT}  # v5|actions/checkout@${SHA_CHECKOUT}  # v4|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v5 or newer"* ]]
}

@test "fails when actions/cache version comment is older than v5" {
  write_compliant_workflow "$TMP_WF/example.yml"
  sed -i.bak "s|actions/cache@${SHA_CACHE}  # v5|actions/cache@${SHA_CACHE}  # v4|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v5 or newer"* ]]
}

@test "fails when actions/setup-node version comment is older than v6 (Node 20 — Issue #137)" {
  write_compliant_workflow "$TMP_WF/example.yml"
  # setup-node v4 and v5 still ship a Node 20 runtime; v6 is the first
  # Node 24 release. Regressing to v4 or v5 re-introduces the Node.js 20
  # deprecation warning that triggered Issue #137.
  sed -i.bak "s|actions/setup-node@${SHA_SETUP_NODE}  # v6|actions/setup-node@${SHA_SETUP_NODE}  # v4|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v6 or newer"* ]]
}

@test "fails when actions/setup-node is pinned to v5 (still Node 20 — Issue #137)" {
  write_compliant_workflow "$TMP_WF/example.yml"
  sed -i.bak "s|actions/setup-node@${SHA_SETUP_NODE}  # v6|actions/setup-node@${SHA_SETUP_NODE}  # v5|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v6 or newer"* ]]
}

@test "fails when peter-evans/create-pull-request comment is older than v8" {
  write_compliant_workflow "$TMP_WF/example.yml"
  sed -i.bak "s|peter-evans/create-pull-request@${SHA_PR}  # v8|peter-evans/create-pull-request@${SHA_PR}  # v7|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v8 or newer"* ]]
}

@test "fails when actions/dependency-review-action comment is older than v5" {
  # Issue #136 regression: bumping back to v4 (Node 20) must fail because the
  # policy now requires v5 or newer (Node 24).
  write_compliant_workflow "$TMP_WF/example.yml"
  sed -i.bak "s|actions/dependency-review-action@${SHA_DEPREV}  # v5.0.0|actions/dependency-review-action@${SHA_DEPREV}  # v4.9.0|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v5 or newer"* ]]
}

@test "fails when rustsec/audit-check comment is older than v2" {
  # Issue #136 regression: the master HEAD pin must still carry a v2 (or
  # newer) label so an accidental downgrade to v1 surfaces immediately.
  write_compliant_workflow "$TMP_WF/example.yml"
  sed -i.bak "s|rustsec/audit-check@${SHA_AUDIT}  # v2 (master HEAD, Node 24, post upstream #48)|rustsec/audit-check@${SHA_AUDIT}  # v1.4.1|" "$TMP_WF/example.yml"
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"requires v2 or newer"* ]]
}

@test "warns but does not fail on an unknown SHA-pinned action" {
  cat >"$TMP_WF/example.yml" <<EOF
name: Example
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: some-random/action@${SHA_CHECKOUT}  # v1
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -eq 0 ]
  [[ "$output" == *"WARN"* ]]
  [[ "$output" == *"some-random/action"* ]]
  [[ "$output" == *"not in policy tables"* ]]
}

@test "ignores uses lines that live inside YAML comments" {
  cat >"$TMP_WF/example.yml" <<EOF
name: Example
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      # Historical note: we used to rely on \`uses: actions/checkout@v4\`.
      - uses: actions/checkout@${SHA_CHECKOUT}  # v5
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -eq 0 ]
  [[ "$output" != *"actions/checkout@v4"* ]]
  [[ "$output" == *"actions/checkout@${SHA_CHECKOUT}"* ]]
}

@test "ignores reusable-workflow calls (./.github/workflows/*.yml)" {
  cat >"$TMP_WF/example.yml" <<'EOF'
name: Example
on: [pull_request]
jobs:
  security:
    uses: ./.github/workflows/security.yml
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  # No actions to audit, but the scan still runs — exits 0 with no findings.
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
  [[ "$output" != *"WARN"* ]]
}

# NEAT-AI-core#1079: core's family Markdown lint action is followed at
# `@Develop` (a bump is one change in core; Develop is review-protected).
@test "accepts core's family Markdown lint action at @Develop (NEAT-AI-core#1079)" {
  cat >"$TMP_WF/example.yml" <<'EOF'
name: Example
on: [pull_request]
jobs:
  markdownlint:
    runs-on: ubuntu-latest
    steps:
      - uses: stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint@Develop
EOF
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
  [ "$(grep -c '^OK   ' <<<"$output")" -eq 1 ]
}

# The exception is exactly that action at exactly `Develop`: another ref of it,
# or another core action at `Develop`, keeps the SHA-pin rule.
@test "still requires a SHA for core's action at another ref or another core action (NEAT-AI-core#1079)" {
  for line in \
    "stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint@main" \
    "stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint@v1" \
    "stSoftwareAU/NEAT-AI-core/.github/actions/other@Develop" \
    "stSoftwareAU/NEAT-AI-scorer/.github/actions/markdown-lint@Develop"; do
    cat >"$TMP_WF/example.yml" <<EOF
name: Example
on: [pull_request]
jobs:
  markdownlint:
    runs-on: ubuntu-latest
    steps:
      - uses: ${line}
EOF
    run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
    [ "$status" -ne 0 ]
    [[ "$output" == *"not SHA-pinned"* ]]
  done
}

@test "reports an error when the workflows directory does not exist" {
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF/does-not-exist"
  [ "$status" -ne 0 ]
  [[ "$output" == *"Workflows directory not found"* ]]
}

@test "reports an error when the workflows directory is empty" {
  run "$SCRIPT_UNDER_TEST" --workflows "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"No workflow files found"* ]]
}

@test "unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$SCRIPT_UNDER_TEST"
}

@test "real repository workflows satisfy the Node 24 compat policy" {
  run "$SCRIPT_UNDER_TEST"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
}
