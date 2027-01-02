#!/usr/bin/env bats
# Tests for scripts/check-bot-push-callers.sh (Issues #435, #497, #498, #736;
# NEAT-AI-core#1105).
#
# Each case breaks one rule in a copy of the shipped workflows. `mutate` and
# `replace` refuse a mutation that changed nothing, so a stale fixture cannot
# pass.

load 'test_helper'

APP_KEY_LINE='          app-private-key: ${{ secrets.ACTIONS_PUSH_APP_PRIVATE_KEY }}'
NO_FALLBACK='          allow-github-token: "false"'
CI_ENV='  CARGO_TERM_COLOR: always'
TYPES='types: [opened, synchronize, reopened, ready_for_review]'
COMMIT_PERMS=$'    permissions:\n      contents: read\n    steps:'
BOT_STEP='      - name: Commit and push bump'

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
  if cmp -s "$SHIPPED/$1" "$TMP_WF/$1"; then
    echo "mutation changed nothing" >&2
    return 1
  fi
  run "$CHECK" --workflows-dir "$TMP_WF"
}

# edit <workflow> <old> <new> — literal first-occurrence replacement, which may
# span lines. Fails when nothing changed.
edit() {
  python3 - "$TMP_WF/$1" "$2" "$3" <<'PY'
import sys
path, old, new = sys.argv[1:]
with open(path, encoding="utf-8") as handle:
    text = handle.read()
changed = text.replace(old, new, 1)
if changed == text:
    sys.exit("fixture is stale: nothing to replace in " + path)
with open(path, "w", encoding="utf-8") as handle:
    handle.write(changed)
PY
}

# replace <workflow> <old> <new> — edit, then check.
replace() {
  edit "$@"
  run "$CHECK" --workflows-dir "$TMP_WF"
}

# rejects <workflow> <message> — the last run failed, naming that workflow.
rejects() {
  [ "$status" -ne 0 ]
  grep -F "FAIL $1: " <<<"$output" | grep -qF -- "$2"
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

@test "a caller that hands bot-push ACTIONS_PUSH as push-pat fails (Issue #736)" {
  replace family-sync.yml "$APP_KEY_LINE" "$APP_KEY_LINE"$'\n          push-pat: ${{ secrets.ACTIONS_PUSH }}'
  rejects family-sync.yml "is handed push-pat — the App token is the only push credential"
  rejects family-sync.yml "reads the shared token ACTIONS_PUSH"
}

@test "a caller that hands bot-push GITHUB_TOKEN as push-pat fails (Issue #736)" {
  replace family-sync.yml "$APP_KEY_LINE" "$APP_KEY_LINE"$'\n          Push-PAT: ${{ secrets.GITHUB_TOKEN }}'
  rejects family-sync.yml "is handed push-pat — the App token is the only push credential"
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

@test "every old line of the shared-token shape is reported in all three (Issue #736)" {
  for workflow in auto-format family-sync version-increment; do
    edit "$workflow.yml" "$NO_FALLBACK" '          push-pat: ${{ secrets.ACTIONS_PUSH }}'
    edit "$workflow.yml" "$COMMIT_PERMS" $'    permissions:\n      contents: write\n    steps:'
  done
  run "$CHECK" --workflows-dir "$TMP_WF"
  for workflow in auto-format family-sync version-increment; do
    rejects "$workflow.yml" "is handed push-pat"
    rejects "$workflow.yml" 'does not set allow-github-token: "false"'
    rejects "$workflow.yml" "gives GITHUB_TOKEN write access"
  done
}

@test "the shared token read as env in another workflow fails" {
  replace ci.yml "$CI_ENV" "$CI_ENV"$'\n  TOKEN: ${{ secrets.ACTIONS_PUSH }}'
  rejects ci.yml "reads the shared token ACTIONS_PUSH"
}

@test "the shared token read with bracket syntax fails" {
  replace ci.yml "$CI_ENV" "$CI_ENV"$'\n  TOKEN: ${{ secrets[\'ACTIONS_PUSH\'] }}'
  rejects ci.yml "reads the shared token ACTIONS_PUSH"
}

@test "the shared token in lower case, wrapped in a folded scalar, fails" {
  replace ci.yml "$CI_ENV" "$CI_ENV"$'\n  TOKEN: >-\n    ${{ secrets\n    . actions_push }}'
  rejects ci.yml "reads the shared token ACTIONS_PUSH"
}

@test "the shared token in a bare if: fails" {
  replace ci.yml "    needs: [validation]" $'    needs: [validation]\n    if: secrets.ACTIONS_PUSH != \'\''
  replace ci.yml "    if: github.event_name != 'pull_request' || !github.event.pull_request.draft"$'\n    name: Quality Checks' "    name: Quality Checks"
  rejects ci.yml "reads the shared token ACTIONS_PUSH"
}

@test "a called workflow that declares ACTIONS_PUSH fails" {
  replace ci.yml $'  workflow_dispatch:\n' $'  workflow_call:\n    secrets:\n      ACTIONS_PUSH:\n        required: false\n'
  rejects ci.yml "reads the shared token ACTIONS_PUSH"
}

@test "reading every secret with toJSON fails" {
  replace ci.yml "$CI_ENV" "$CI_ENV"$'\n  ALL: ${{ toJSON(secrets) }}'
  rejects ci.yml "reads every secret, or one by a computed name"
}

@test "reading a secret by a computed name fails" {
  replace ci.yml "$CI_ENV" "$CI_ENV"$'\n  ONE: ${{ secrets[format(\'ACTIONS_{0}\', \'PUSH\')] }}'
  rejects ci.yml "reads every secret, or one by a computed name"
}

@test "secrets: inherit fails" {
  replace ci.yml "    needs: [validation]" $'    needs: [validation]\n    secrets: inherit'
  rejects ci.yml "passes every secret with secrets: inherit"
}

@test "an App secret in a job env fails" {
  replace version-increment.yml "$COMMIT_PERMS" $'    permissions:\n      contents: read\n    env:\n      KEY: ${{ secrets.ACTIONS_PUSH_APP_PRIVATE_KEY }}\n    steps:'
  rejects version-increment.yml "hands an App secret to something other than bot-push"
}

@test "an App key with a fallback token fails" {
  replace auto-format.yml "$APP_KEY_LINE" '          app-private-key: ${{ secrets.ACTIONS_PUSH_APP_PRIVATE_KEY || github.token }}'
  rejects auto-format.yml "does not pass app-private-key"
}

@test "a caller that drops allow-github-token fails" {
  replace auto-format.yml "$NO_FALLBACK"$'\n' ""
  rejects auto-format.yml 'does not set allow-github-token: "false"'
}

@test "a caller that allows the GITHUB_TOKEN fallback fails" {
  replace family-sync.yml "$NO_FALLBACK" '          allow-github-token: "true"'
  rejects family-sync.yml 'does not set allow-github-token: "false"'
}

@test "a commit job with contents: write fails" {
  replace auto-format.yml "$COMMIT_PERMS" $'    permissions:\n      contents: write\n    steps:'
  rejects auto-format.yml "job 'commit' gives GITHUB_TOKEN write access, or declares no permissions"
}

@test "a commit job that inherits write-all fails" {
  edit version-increment.yml $'permissions:\n  contents: read' "permissions: write-all"
  replace version-increment.yml "$COMMIT_PERMS" "    steps:"
  rejects version-increment.yml "job 'commit' gives GITHUB_TOKEN write access, or declares no permissions"
}

@test "a commit job with no permissions at all fails" {
  edit version-increment.yml $'permissions:\n  contents: read\n' ""
  replace version-increment.yml "$COMMIT_PERMS" "    steps:"
  rejects version-increment.yml "job 'commit' gives GITHUB_TOKEN write access, or declares no permissions"
}

@test "contents: write on the script job of auto-format fails" {
  replace auto-format.yml $'    name: Auto-format Code\n' $'    name: Auto-format Code\n    permissions:\n      contents: write\n'
  rejects auto-format.yml "job 'auto-format' gives GITHUB_TOKEN write access, or declares no permissions"
}

@test "a quoted write-all on the script job of family-sync fails" {
  local name='    name: Sync canonical family scripts and move the neat-core pin'
  replace family-sync.yml "$name"$'\n' "$name"$'\n    permissions: "write-all"\n'
  rejects family-sync.yml "job 'family-sync' gives GITHUB_TOKEN write access, or declares no permissions"
}

@test "a split flow mapping granting write to the guard job fails" {
  replace version-increment.yml $'    name: Version Bump Guard\n' $'    name: Version Bump Guard\n    permissions: {\n      "contents": write }\n'
  rejects version-increment.yml "job 'guard' gives GITHUB_TOKEN write access, or declares no permissions"
}

@test "continue-on-error on the push step fails" {
  replace version-increment.yml "$BOT_STEP" "$BOT_STEP"$'\n        continue-on-error: true'
  rejects version-increment.yml "sets continue-on-error — a failed push would look green"
}

@test "continue-on-error on the pushing job fails" {
  replace version-increment.yml "$COMMIT_PERMS" $'    continue-on-error: true\n'"$COMMIT_PERMS"
  rejects version-increment.yml "sets continue-on-error — a failed push would look green"
}

@test "an if: on the push step fails" {
  replace version-increment.yml "$BOT_STEP" "$BOT_STEP"$'\n        if: env.HAS_KEY == \'true\''
  rejects version-increment.yml "has an \`if:\` — a missing credential could be skipped silently"
}

@test "an environment on the pushing job fails" {
  replace version-increment.yml "$COMMIT_PERMS" $'    environment: release\n'"$COMMIT_PERMS"
  rejects version-increment.yml "job 'commit' names an environment, which could wait for an approval"
}

@test "a persisted checkout credential in the pushing job fails" {
  replace version-increment.yml $'ref: ${{ needs.bump.outputs.commit }}\n          fetch-depth: 0\n          persist-credentials: false' $'ref: ${{ needs.bump.outputs.commit }}\n          fetch-depth: 0'
  rejects version-increment.yml "job 'commit' checks out with a stored credential"
}

@test "a skip marker in the commit message fails" {
  replace version-increment.yml "Closes part of #20 — guarded auto-version increment." "Closes part of #20 [Skip CI]"
  rejects version-increment.yml "commit-message carries a skip marker"
}

@test "a skip-checks trailer in the commit message fails" {
  replace version-increment.yml "Closes part of #20 — guarded auto-version increment." "skip-checks: true"
  rejects version-increment.yml "commit-message carries a skip marker"
}

@test "a bot workflow that drops synchronize fails" {
  replace auto-format.yml "$TYPES" "types: [opened, reopened, ready_for_review]"
  rejects auto-format.yml "starts on an opened pull request but not on \`synchronize\`"
}

@test "a checking workflow that drops synchronize fails" {
  replace ci.yml "$TYPES" "types: [opened, reopened, ready_for_review]"
  rejects ci.yml "starts on an opened pull request but not on \`synchronize\`"
}

@test "a caller not started by pull_request fails" {
  replace version-increment.yml "  pull_request:" "  workflow_dispatch:"$'\n'"  ignored:"
  rejects version-increment.yml "is not started by pull_request"
}

@test "a git push split by a backslash-newline fails" {
  replace version-increment.yml "          set -euo pipefail" $'          set -euo pipefail\n          git -C . \\\n            push'
  rejects version-increment.yml "carries its own push"
}

@test "a git push ending a condition fails" {
  replace version-increment.yml "          set -euo pipefail" $'          set -euo pipefail\n          if ! git push; then exit 1; fi'
  rejects version-increment.yml "carries its own push"
}

@test "a git push in a subshell fails" {
  replace version-increment.yml "          set -euo pipefail" $'          set -euo pipefail\n          (git push)'
  rejects version-increment.yml "carries its own push"
}

@test "setting push.default passes" {
  replace version-increment.yml "          set -euo pipefail" $'          set -euo pipefail\n          git config push.default simple'
  [ "$status" -eq 0 ]
}

@test "an unparsable workflow fails closed" {
  printf 'name: [broken\n' >"$TMP_WF/broken.yml"
  run "$CHECK" --workflows-dir "$TMP_WF"
  rejects broken.yml "does not parse as a YAML mapping — not checked"
}

@test "a comment naming the shared token passes" {
  replace ci.yml "$CI_ENV" $'  # was: ${{ secrets.ACTIONS_PUSH }}\n'"$CI_ENV"
  [ "$status" -eq 0 ]
}

@test "a shell comment in a run block mentioning a push passes" {
  replace version-increment.yml "          set -euo pipefail" $'          set -euo pipefail\n          # never: git push origin HEAD'
  [ "$status" -eq 0 ]
}

@test "an unquoted allow-github-token: false passes" {
  replace auto-format.yml "$NO_FALLBACK" "          allow-github-token: false"
  [ "$status" -eq 0 ]
}

@test "a pull_request workflow that only runs on closed passes" {
  printf 'name: Tidy\non:\n  pull_request:\n    types: [closed]\njobs: {}\n' >"$TMP_WF/tidy.yml"
  run "$CHECK" --workflows-dir "$TMP_WF"
  [ "$status" -eq 0 ]
}

@test "a directory with no bot-push call fails — nothing was checked" {
  rm "$TMP_WF"/*.yml
  printf 'name: Idle\non: workflow_dispatch\n' >"$TMP_WF/idle.yml"
  run "$CHECK" --workflows-dir "$TMP_WF"
  [ "$status" -ne 0 ]
  [[ "$output" == *"nothing was checked"* ]]
}

@test "without PyYAML the check fails loud" {
  # The stub lives under this test's own TMP_WF, and `run env` scopes the PATH.
  mkdir "$TMP_WF/stub"
  printf '#!/bin/sh\nexit 1\n' >"$TMP_WF/stub/python3"
  chmod +x "$TMP_WF/stub/python3"
  run env PATH="$TMP_WF/stub:$PATH" "$CHECK" --workflows-dir "$SHIPPED"
  [ "$status" -ne 0 ]
  [[ "$output" == *"needs python3 with PyYAML"* ]]
}

@test "a parser that crashes fails loud" {
  mkdir "$TMP_WF/stub"
  printf '#!/bin/sh\n[ "$1" = "-c" ] && exit 0\nexit 1\n' >"$TMP_WF/stub/python3"
  chmod +x "$TMP_WF/stub/python3"
  run env PATH="$TMP_WF/stub:$PATH" "$CHECK" --workflows-dir "$SHIPPED"
  [ "$status" -ne 0 ]
  [[ "$output" == *"the python3 with PyYAML parser failed"* ]]
}

@test "a missing workflows directory fails loud" {
  assert_missing_target_rejected "$CHECK" --workflows-dir "$TMP_WF/absent"
}

@test "an unknown flag prints usage and exits non-zero" {
  assert_unknown_flag_rejected "$CHECK"
}
