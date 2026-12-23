#!/usr/bin/env bats
# Tests for scripts/check-markdown-lint-workflow.sh — Issue #63.
#
# NEAT-AI-core#1079: the checkout, Node setup and pinned markdownlint-cli2
# install/run now live in NEAT-AI-core's family composite action, which the
# workflow calls pinned to a 40-character core commit SHA; the tests for those
# steps moved to core.
#
# Exercises the standalone Markdown Lint workflow validator with synthetic
# workflow YAML in temporary directories so behaviour (exit codes, reported
# failures) is verified end-to-end without mutating the real workflow file.

load 'test_helper'

setup() {
  SCRIPT_UNDER_TEST="${BATS_TEST_DIRNAME}/../../scripts/check-markdown-lint-workflow.sh"
  [ -x "$SCRIPT_UNDER_TEST" ] || chmod +x "$SCRIPT_UNDER_TEST"

  TMP_WF="$(mktemp -d)"
  export TMP_WF
}

teardown() {
  rm -rf "$TMP_WF"
}

# Canonical hardened workflow. Failure tests mutate this fixture to drop or
# break one rule at a time.
#
# Issue #371: a lint/checker workflow must gate the PR only — it must NOT
# trigger on push to the default branch `Develop`. The canonical fixture
# therefore carries no `push:` trigger (this reverses the Issue #207 policy
# that previously required push→Develop).
write_markdown_lint_workflow() {
  local file="$1"
  cat >"$file" <<'EOF'
name: Markdown Lint

on:
  pull_request:
    branches: ["*"]

permissions:
  contents: read

jobs:
  markdownlint:
    runs-on: ubuntu-latest
    steps:
      - uses: stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint@ed07dd6049a9a8a080e7cbf712a879c1082f6478 # NEAT-AI-core Develop 2026-12-23
EOF
}

@test "passes on the canonical fixture" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -eq 0 ]
  # Issue #360: prove every rule was individually evaluated and passed via the
  # machine-checkable "OK   " marker rather than pinning informational wording.
  [ "$(grep -c '^OK   ' <<<"$output")" -eq 4 ]
}

# Business-logic change (Issue #371 reverses Issue #207): a lint/checker
# workflow must gate the PR only, so a `push:` trigger reaching the default
# branch `Develop` is now a failure rather than a requirement.
@test "fails when the push trigger targets the default branch Develop (Issue #371)" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  # Re-introduce a push→Develop trigger to prove the checker rejects it.
  python3 - "$TMP_WF/markdown-lint.yml" <<'PY'
import sys
path = sys.argv[1]
with open(path) as fh:
    text = fh.read()
text = text.replace(
    "on:\n  pull_request:\n    branches: [\"*\"]\n",
    "on:\n  pull_request:\n    branches: [\"*\"]\n  push:\n    branches: [main, master, Develop]\n",
)
with open(path, "w") as fh:
    fh.write(text)
PY
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"push trigger targets the default branch (Develop)"* ]]
}

# A push trigger that excludes the default branch is acceptable — the workflow
# may still lint pushes to non-default branches without duplicating the PR gate.
@test "passes when a push trigger excludes the default branch Develop (Issue #371)" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  python3 - "$TMP_WF/markdown-lint.yml" <<'PY'
import sys
path = sys.argv[1]
with open(path) as fh:
    text = fh.read()
text = text.replace(
    "on:\n  pull_request:\n    branches: [\"*\"]\n",
    "on:\n  pull_request:\n    branches: [\"*\"]\n  push:\n    branches: [main, master]\n",
)
with open(path, "w") as fh:
    fh.write(text)
PY
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -eq 0 ]
  [[ "$output" == *"push trigger excludes the default branch (Develop)"* ]]
}

# An unfiltered push trigger (no branches list) reaches every branch, including
# the default — the checker must reject it.
@test "fails when the push trigger has no branches filter (Issue #371)" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  python3 - "$TMP_WF/markdown-lint.yml" <<'PY'
import sys
path = sys.argv[1]
with open(path) as fh:
    text = fh.read()
text = text.replace(
    "on:\n  pull_request:\n    branches: [\"*\"]\n",
    "on:\n  pull_request:\n    branches: [\"*\"]\n  push:\n",
)
with open(path, "w") as fh:
    fh.write(text)
PY
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"unfiltered branches list"* ]]
}

@test "fails when the workflow is not triggered on pull_request" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  python3 - "$TMP_WF/markdown-lint.yml" <<'PY'
import sys
path = sys.argv[1]
with open(path) as fh:
    text = fh.read()
text = text.replace("  pull_request:\n    branches: [\"*\"]\n", "")
with open(path, "w") as fh:
    fh.write(text)
PY
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"not triggered on pull_request"* ]]
}

@test "fails when the permissions block is missing" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  python3 - "$TMP_WF/markdown-lint.yml" <<'PY'
import sys
path = sys.argv[1]
with open(path) as fh:
    text = fh.read()
text = text.replace("permissions:\n  contents: read\n\n", "")
with open(path, "w") as fh:
    fh.write(text)
PY
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'permissions: contents: read'"* ]]
}

@test "fails when the workflow does not call core's family action (NEAT-AI-core#1079)" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  sed -i.bak '/NEAT-AI-core\/.github\/actions\/markdown-lint/d' "$TMP_WF/markdown-lint.yml"
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not call NEAT-AI-core's family action"* ]]
}

# The inline steps the action replaced are no substitute for it: a copy drifts
# from the family's one lint, which is what NEAT-AI-core#1079 retires.
@test "fails when the lint is inlined instead of calling core's action (NEAT-AI-core#1079)" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  python3 - "$TMP_WF/markdown-lint.yml" <<'PY'
import sys
path = sys.argv[1]
with open(path) as fh:
    text = fh.read()
text = text.replace(
    "      - uses: stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint@ed07dd6049a9a8a080e7cbf712a879c1082f6478 # NEAT-AI-core Develop 2026-12-23\n",
    "      - uses: actions/checkout@v5\n"
    "      - name: Install markdownlint-cli2\n"
    "        run: npm install -g markdownlint-cli2@0.23.3\n"
    "      - name: Run markdownlint-cli2\n"
    "        run: markdownlint-cli2\n",
)
with open(path, "w") as fh:
    fh.write(text)
PY
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not call NEAT-AI-core's family action"* ]]
}

# The organisation requires SHA-pinned actions, so a branch, tag, short SHA or
# malformed SHA is refused: GitHub would not even start the job.
@test "fails when core's action is not pinned to a 40-character SHA (NEAT-AI-core#1079)" {
  for ref in "Develop" "main" "v1" "ed07dd6" \
    "ed07dd6049a9a8a080e7cbf712a879c1082f64780"; do
    write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
    sed -i.bak "s|markdown-lint@ed07dd6049a9a8a080e7cbf712a879c1082f6478|markdown-lint@${ref}|" "$TMP_WF/markdown-lint.yml"
    run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
    [ "$status" -ne 0 ]
    [[ "$output" == *"does not call NEAT-AI-core's family action at a commit SHA"* ]]
  done
}

# Any 40-character SHA passes, with or without its trailing comment, so a later
# bump of the pin needs no change to the check.
@test "passes when core's action is pinned to any 40-character SHA (NEAT-AI-core#1079)" {
  for pin in "1111111111111111111111111111111111111111 # NEAT-AI-core Develop 2027-01-01" \
    "0123456789abcdef0123456789abcdef01234567"; do
    write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
    sed -i.bak "s|markdown-lint@ed07dd6049a9a8a080e7cbf712a879c1082f6478 # NEAT-AI-core Develop 2026-12-23|markdown-lint@${pin}|" "$TMP_WF/markdown-lint.yml"
    run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
    [ "$status" -eq 0 ]
    [[ "$output" == *"runs through stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint at a core commit SHA"* ]]
  done
}

@test "fails when core's action is only named in a comment (NEAT-AI-core#1079)" {
  write_markdown_lint_workflow "$TMP_WF/markdown-lint.yml"
  sed -i.bak 's|      - uses: stSoftwareAU|      # - uses: stSoftwareAU|' "$TMP_WF/markdown-lint.yml"
  run "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/markdown-lint.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not call NEAT-AI-core's family action"* ]]
}

@test "reports an error when the workflow file does not exist" {
  assert_missing_target_rejected "$SCRIPT_UNDER_TEST" --workflow "$TMP_WF/does-not-exist.yml"
}

@test "unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$SCRIPT_UNDER_TEST"
}

@test "real repository markdown-lint workflow satisfies every rule" {
  run "$SCRIPT_UNDER_TEST"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
}
