#!/usr/bin/env bats
# Tests for scripts/check-bot-push-callers.sh (Issues #435, #497, #498;
# NEAT-AI-core#1105).
#
# Each case breaks one rule in a copy of the shipped workflows. `mutate`
# refuses a mutation that changed nothing, so a stale fixture cannot pass.

load 'test_helper'

setup() {
  CHECK="${BATS_TEST_DIRNAME}/../../scripts/check-bot-push-callers.sh"
  SHIPPED="${BATS_TEST_DIRNAME}/../../.github/workflows"
  TMP_WF="$(mktemp -d)"
  export CHECK SHIPPED TMP_WF
  cp "$SHIPPED"/*.yml "$TMP_WF/"
}

teardown() {
  rm -rf "$TMP_WF"
}

# mutate <workflow> <sed-program> — rewrite one copied workflow, then check.
mutate() {
  sed -E "$2" "$SHIPPED/$1" >"$TMP_WF/$1"
  ! cmp -s "$SHIPPED/$1" "$TMP_WF/$1"
  run "$CHECK" --workflows-dir "$TMP_WF"
}

@test "the shipped workflows pass, and all three bot pushes are inspected" {
  run "$CHECK"
  [ "$status" -eq 0 ]
  [[ "$output" != *"FAIL"* ]]
  for workflow in auto-format family-sync version-increment; do
    [[ "$output" == *"OK   ${workflow}.yml: "*"delegates to bot-push"* ]]
  done
}

@test "an inline git push fails" {
  mutate version-increment.yml '0,/^( *)set -euo pipefail$/s//\1set -euo pipefail\n\1\/usr\/bin\/git -c core.hooksPath=\/dev\/null push/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"version-increment.yml: carries its own push"* ]]
}

@test "a workflow that mints its own push token fails" {
  mutate auto-format.yml 's|^( *)- name: Commit and push.*|\1- uses: actions/create-github-app-token@bcd2ba49218906704ab6c1aa796996da409d3eb1\n&|'
  [ "$status" -ne 0 ]
  [[ "$output" == *"auto-format.yml: carries its own push"* ]]
}

@test "push logic that is only described in a comment passes" {
  mutate auto-format.yml '1i # formerly: git push origin with an extraheader'
  [ "$status" -eq 0 ]
}

@test "bot-push pinned to a tag fails" {
  mutate auto-format.yml 's/bot-push@[0-9a-f]+/bot-push@v0.50.0/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"40-character commit SHA"* ]]
}

@test "bot-push pinned to a short SHA fails" {
  mutate auto-format.yml 's/bot-push@([0-9a-f]{7})[0-9a-f]+/bot-push@\1/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"40-character commit SHA"* ]]
}

@test "a caller that drops ACTIONS_PUSH fails (Issue #435)" {
  mutate family-sync.yml '/^ *push-pat:/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not pass push-pat"* ]]
}

@test "a caller that passes GITHUB_TOKEN as push-pat fails (Issue #435)" {
  mutate family-sync.yml 's/(push-pat:).*/\1 ${{ secrets.GITHUB_TOKEN }}/'
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not pass push-pat"* ]]
}

@test "a caller that drops the App client id fails (Issue #498)" {
  mutate auto-format.yml '/^ *app-client-id:/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not pass app-client-id"* ]]
}

@test "a caller that drops the App private key fails (Issue #498)" {
  mutate version-increment.yml '/^ *app-private-key:/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"does not pass app-private-key"* ]]
}

@test "a caller that commits its own working tree fails (Issue #497)" {
  mutate version-increment.yml '/^ *patch-artifact:/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"passes no patch-artifact"* ]]
}

@test "a caller that names no paths fails (Issue #497)" {
  mutate version-increment.yml '/^ *add-paths:/d'
  [ "$status" -ne 0 ]
  [[ "$output" == *"passes no add-paths"* ]]
}

@test "a directory with no bot-push call fails — nothing was checked" {
  rm "$TMP_WF"/*.yml
  printf 'name: Idle\non: workflow_dispatch\n' >"$TMP_WF/idle.yml"
  run "$CHECK" --workflows-dir "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"nothing was checked"* ]]
}

@test "a missing workflows directory fails loud" {
  assert_missing_target_rejected "$CHECK" --workflows-dir "$TMP_WF/absent"
}

@test "an unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$CHECK"
}
