#!/usr/bin/env bash
# Validate every workflow that pushes a commit (Issues #435, #497, #498).
#
# NEAT-AI-core's `bot-push` action is the family's one home for minting the
# repo-scoped token, committing, rebasing and pushing (NEAT-AI-core#1105). Core
# tests the action itself; this gate keeps this repository's callers right.
#
# Every workflow must:
#   1. Carry no push of its own (`create-github-app-token`, `extraheader`, a
#      `git push`) — it delegates to the action.
#   2. Pin the action to a 40-character commit SHA.
#   3. Pass the App secrets and ACTIONS_PUSH on every call, so no caller
#      silently falls back to GITHUB_TOKEN, whose pushes start no checks
#      (Issue #435).
#   4. Pass a patch and the paths it may change on every call, so the scripts
#      that made the change run in another job, without the credential
#      (Issue #497).
#
# At least one call must be found: a gate that inspected none is not a pass.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/check-harness.sh
source "$SCRIPT_DIR/lib/check-harness.sh"

usage() {
  cat <<'EOF'
Usage: check-bot-push-callers.sh [--workflows-dir PATH]

Options:
  --workflows-dir PATH   Directory of workflow YAML files (default:
                         .github/workflows relative to the repo root).
  -h, --help             Show this message.

Exits 0 when every workflow that pushes a commit satisfies the rules listed in
the script header. Exits non-zero with a descriptive message otherwise.
EOF
}

parse_check_args --workflows-dir ".github/workflows" "$@"
check_require_dir "$CHECK_TARGET"

CALLS=0
shopt -s nullglob
for workflow in "$CHECK_TARGET"/*.yml "$CHECK_TARGET"/*.yaml; do
  check_subject "$(basename "$workflow")"
  # Comments removed: prose that mentions a pattern must neither satisfy nor
  # trip a rule.
  body="$(sed -E 's/(^|[[:space:]])#.*$//' "$workflow")"
  if grep -qiE 'create-github-app-token|extraheader|(^|[^[:alnum:]_-])push[[:space:]]+origin|git["}]*[[:space:]]+([^|;&]*[[:space:]])?push([[:space:]]|$)' <<<"$body"; then
    fail "carries its own push — commit and push through NEAT-AI-core's bot-push action"
  fi
  # One line per call: `ok <step>`, or `bad <step>: <what is missing>`.
  while IFS= read -r verdict; do
    [[ -n "$verdict" ]] || continue
    case "$verdict" in
      ok\ *)
        CALLS=$((CALLS + 1))
        ok "'${verdict#ok }' delegates to bot-push"
        ;;
      *) fail "${verdict#bad }" ;;
    esac
  done < <(awk '
    function bad(what) { print "bad step \x27" step "\x27 " what; broken = 1 }
    function report() {
      if (!bot) return
      broken = 0
      if (!pinned) bad("does not pin bot-push to a 40-character commit SHA")
      if (!app_id) bad("does not pass app-client-id from secrets.ACTIONS_PUSH_APP_CLIENT_ID")
      if (!app_key) bad("does not pass app-private-key from secrets.ACTIONS_PUSH_APP_PRIVATE_KEY")
      if (!pat) bad("does not pass push-pat from secrets.ACTIONS_PUSH")
      if (!patch) bad("passes no patch-artifact — run the scripts in a job without the credential")
      if (!paths) bad("passes no add-paths — name what the patch may change")
      if (!broken) print "ok " step
    }
    /^[[:space:]]*-[[:space:]]+(name|uses|id|if|with):/ {
      report()
      bot = 0; pinned = 0; app_id = 0; app_key = 0; pat = 0; patch = 0; paths = 0
      step = $0
      sub(/^[[:space:]]*-[[:space:]]+[a-z]+:[[:space:]]*/, "", step)
    }
    /uses:[[:space:]]*"?stSoftwareAU\/NEAT-AI-core\/\.github\/actions\/bot-push/ {
      bot = 1
      ref = $0
      sub(/^[^@]*@?/, "", ref)
      sub(/"?[[:space:]]*$/, "", ref)
      pinned = (length(ref) == 40 && ref !~ /[^0-9a-f]/)
    }
    /^[[:space:]]*app-client-id:[[:space:]]*\$\{\{[[:space:]]*secrets\.ACTIONS_PUSH_APP_CLIENT_ID[[:space:]]*\}\}/ { app_id = 1 }
    /^[[:space:]]*app-private-key:[[:space:]]*\$\{\{[[:space:]]*secrets\.ACTIONS_PUSH_APP_PRIVATE_KEY[[:space:]]*\}\}/ { app_key = 1 }
    /^[[:space:]]*push-pat:[[:space:]]*\$\{\{[[:space:]]*secrets\.ACTIONS_PUSH[[:space:]]*\}\}/ { pat = 1 }
    /^[[:space:]]*patch-artifact:[[:space:]]*[^[:space:]]/ { patch = 1 }
    /^[[:space:]]*add-paths:[[:space:]]*[^[:space:]]/ { paths = 1 }
    END { report() }
  ' <<<"$body")
done
shopt -u nullglob

check_subject ""
if [[ "$CALLS" -eq 0 && "$EXIT_CODE" -eq 0 ]]; then
  fail "no workflow under $CHECK_TARGET calls bot-push — nothing was checked"
fi

exit "$EXIT_CODE"
