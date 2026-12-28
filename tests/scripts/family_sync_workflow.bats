#!/usr/bin/env bats
# Tests for scripts/check-family-sync-workflow.sh (Issue #629).
#
# The guard is driven against fixture workflows so each rule is exercised on
# its own, plus one run against the shipped .github/workflows/family-sync.yml.

load 'test_helper'

setup() {
  CHECK="${BATS_TEST_DIRNAME}/../../scripts/check-family-sync-workflow.sh"
  [ -x "$CHECK" ] || chmod +x "$CHECK"
  SHIPPED="${BATS_TEST_DIRNAME}/../../.github/workflows/family-sync.yml"
  TMP_DIR="$(mktemp -d)"
  export TMP_DIR SHIPPED
}

teardown() {
  rm -rf "$TMP_DIR"
}

# A workflow that satisfies every rule; callers mutate the copy they need.
write_valid_workflow() {
  cat >"${TMP_DIR}/family-sync.yml" <<'EOF'
name: Family Sync

on:
  pull_request:
    types: [opened, synchronize, reopened]
    branches:
      - Develop
      - "milestone/**"

permissions:
  contents: read

concurrency:
  group: family-sync-${{ github.ref }}
  cancel-in-progress: true

jobs:
  family-sync-check:
    name: Verify canonical runlib.sh (fork PRs)
    runs-on: ubuntu-latest
    timeout-minutes: 10
    if: github.event.pull_request.head.repo.full_name != github.repository
    permissions:
      contents: read
    steps:
      - name: Verify
        run: |
          set -euo pipefail
          ./scripts/family-sync.sh --check

  family-sync:
    name: Sync canonical family scripts and move the neat-core pin
    runs-on: ubuntu-latest
    timeout-minutes: 10
    if: github.event.pull_request.head.repo.full_name == github.repository
    permissions:
      contents: write
    steps:
      - name: Refresh
        run: |
          set -euo pipefail
          ./scripts/family-sync.sh
      - name: Move the pin
        id: sync
        run: |
          set -euo pipefail
          ./scripts/family-pins.sh
          echo "changed=true" >>"$GITHUB_OUTPUT"
      - name: Commit and push
        if: steps.sync.outputs.changed == 'true'
        uses: stSoftwareAU/NEAT-AI-core/.github/actions/bot-push@6cecdd36dbd6706e423c9ab640fc34e14858c074  # v0.50.0
        with:
          branch: ${{ github.event.pull_request.head.ref }}
          commit-message: |-
            chore: sync canonical family scripts and move the neat-core pin
          add-paths: |
            scripts/runlib.sh
            scripts/family-pins.sh
            rust_scorer/Cargo.toml
            Cargo.lock
          app-client-id: ${{ secrets.ACTIONS_PUSH_APP_CLIENT_ID }}
          app-private-key: ${{ secrets.ACTIONS_PUSH_APP_PRIVATE_KEY }}
          push-pat: ${{ secrets.ACTIONS_PUSH }}
EOF
}

@test "the shipped family-sync workflow validates cleanly" {
  run "$CHECK" --workflow "$SHIPPED"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
}

@test "a valid fixture passes every rule" {
  write_valid_workflow
  run "$CHECK" --workflow "${TMP_DIR}/family-sync.yml"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
}

@test "a renamed job fails — the audited job name must not drift" {
  write_valid_workflow
  sed 's/^  family-sync:/  sync-runlib:/' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/renamed.yml"
  run "$CHECK" --workflow "${TMP_DIR}/renamed.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'family-sync:' job"* ]]
}

@test "a branch filter that misses milestone PRs fails" {
  write_valid_workflow
  sed '/milestone/d' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/no-milestone.yml"
  run "$CHECK" --workflow "${TMP_DIR}/no-milestone.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"misses milestone"* ]]
}

@test "dropping the family-sync.sh invocation fails" {
  write_valid_workflow
  sed 's|\./scripts/family-sync\.sh|curl -o scripts/runlib.sh https://example.invalid|' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/inline.yml"
  run "$CHECK" --workflow "${TMP_DIR}/inline.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"family-sync.sh"* ]]
}

@test "a push that does not go through bot-push fails" {
  write_valid_workflow
  sed 's|uses: stSoftwareAU/.*|run: git push|' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/inline-push.yml"
  run "$CHECK" --workflow "${TMP_DIR}/inline-push.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no step pushes through NEAT-AI-core's bot-push"* ]]
}

@test "a bot-push that is only promised in a comment fails" {
  write_valid_workflow
  sed 's|        uses: stSoftwareAU/|        # uses: stSoftwareAU/|' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/commented-push.yml"
  run "$CHECK" --workflow "${TMP_DIR}/commented-push.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no step pushes through NEAT-AI-core's bot-push"* ]]
}

@test "write-all permissions fail" {
  write_valid_workflow
  sed 's/^permissions:/permissions: write-all #/' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/write-all.yml"
  run "$CHECK" --workflow "${TMP_DIR}/write-all.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"write-all"* ]]
}

@test "write permission for the whole workflow fails" {
  write_valid_workflow
  sed 's/^  contents: read/  contents: write/' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/top-write.yml"
  run "$CHECK" --workflow "${TMP_DIR}/top-write.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"not 'contents: read'"* ]]
}

@test "a workflow whose pushing job cannot write fails" {
  write_valid_workflow
  sed 's/^      contents: write/      contents: read/' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/no-write.yml"
  run "$CHECK" --workflow "${TMP_DIR}/no-write.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no job is granted 'contents: write'"* ]]
}

@test "a push trigger fails — the sync must not commit onto Develop" {
  write_valid_workflow
  sed 's/^  pull_request:/  push:\n    branches: [Develop]\n  pull_request:/' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/push.yml"
  run "$CHECK" --workflow "${TMP_DIR}/push.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"push trigger present"* ]]
}

@test "dropping the fork --check job fails" {
  write_valid_workflow
  sed '/family-sync.sh --check/d' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/no-check.yml"
  run "$CHECK" --workflow "${TMP_DIR}/no-check.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"--check"* ]]
}

@test "dropping the family-pins.sh run fails — a behind pin would stay behind" {
  write_valid_workflow
  sed '/family-pins\.sh$/d' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/no-pins.yml"
  run "$CHECK" --workflow "${TMP_DIR}/no-pins.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'scripts/family-pins.sh' run"* ]]
}

@test "a family-pins.sh run that is only promised in a comment fails" {
  write_valid_workflow
  sed 's|          ./scripts/family-pins.sh|          # runs ./scripts/family-pins.sh|' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/commented-pins.yml"
  run "$CHECK" --workflow "${TMP_DIR}/commented-pins.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"no 'scripts/family-pins.sh' run"* ]]
}

@test "naming the pin paths outside add-paths does not satisfy the staging rule" {
  write_valid_workflow
  # The change-detection step names both paths; the push step does not. What is
  # committed is what matters, so this must still fail.
  sed -e '/^            \(rust_scorer\/Cargo\.toml\|Cargo\.lock\)$/d' \
    -e 's|          ./scripts/family-pins.sh|          ./scripts/family-pins.sh\n          git status --porcelain -- rust_scorer/Cargo.toml Cargo.lock|' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/mentioned-only.yml"
  run "$CHECK" --workflow "${TMP_DIR}/mentioned-only.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not name both"* ]]
}

@test "add-paths missing Cargo.lock fails the staging rule" {
  write_valid_workflow
  sed '/^            Cargo\.lock$/d' "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/no-lock.yml"
  run "$CHECK" --workflow "${TMP_DIR}/no-lock.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not name both"* ]]
}

@test "a push with no add-paths fails the staging rule" {
  write_valid_workflow
  sed -e '/^          add-paths: |$/d' -e '/^            [A-Za-z_./]*$/d' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/no-paths.yml"
  run "$CHECK" --workflow "${TMP_DIR}/no-paths.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not name both"* ]]
}

@test "a missing workflow file fails loud" {
  assert_missing_target_rejected "$CHECK" --workflow "${TMP_DIR}/absent.yml"
}

@test "an unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$CHECK"
}

@test "a run: block without strict bash fails" {
  write_valid_workflow
  sed '0,/          set -euo pipefail/s/          set -euo pipefail//' \
    "${TMP_DIR}/family-sync.yml" >"${TMP_DIR}/loose.yml"
  run "$CHECK" --workflow "${TMP_DIR}/loose.yml"
  [ "$status" -ne 0 ]
  [[ "$output" == *"set -euo pipefail"* ]]
}
