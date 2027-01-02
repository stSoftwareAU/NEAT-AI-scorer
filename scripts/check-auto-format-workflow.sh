#!/usr/bin/env bash
# Validate the auto-format PR workflow (Issues #19, #542).
#
# The auto-format workflow must:
#   1. Run on `pull_request` events only — formatting / lock fixes push back
#      to the PR branch, which is meaningless for `push` / scheduled events.
#   2. Declare minimal permissions: a top-level `contents: read`, and no
#      `write` scope (nor `write-all`) anywhere — the App token pushes, so
#      GITHUB_TOKEN only reads (Issue #736).
#   3. Invoke `cargo fmt --all` to produce the formatting fixes.
#   4. Invoke `cargo update -p neat-core` so Cargo.lock tracks the pinned
#      NEAT-AI-core release tag (Issues #542, #630).
#   5. Gate the commit/push step behind a change-detection output so the
#      job is idempotent — re-running on a clean branch is a no-op.
#   6. Refuse to push onto a fork's PR branch (the GITHUB_TOKEN cannot
#      write there anyway; skipping keeps failure messages tidy).
#   7. Use strict bash in the run: blocks.
#   8. Push through NEAT-AI-core's `bot-push` action (NEAT-AI-core#1105).
#      `check-bot-push-callers.sh` owns the credential rules for that call.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/check-harness.sh
source "$SCRIPT_DIR/lib/check-harness.sh"

usage() {
  cat <<'EOF'
Usage: check-auto-format-workflow.sh [--workflow PATH]

Options:
  --workflow PATH   Path to the auto-format workflow YAML file (default:
                    .github/workflows/auto-format.yml relative to repo root).
  -h, --help        Show this message.

Exits 0 when the workflow satisfies every rule listed in the script header.
Exits non-zero with a descriptive message otherwise.
EOF
}

parse_check_args --workflow ".github/workflows/auto-format.yml" "$@"
WORKFLOW="$CHECK_TARGET"
check_require_file "$WORKFLOW"
check_subject "$WORKFLOW"

# 1. pull_request trigger present.
if grep -qE '^[[:space:]]*pull_request:' "$WORKFLOW"; then
  ok "pull_request trigger present"
else
  fail "no pull_request trigger — auto-format must only run on PRs"
fi

# Comment lines removed: prose must neither satisfy nor trip rules 2 and 8.
BODY="$(grep -vE '^[[:space:]]*#' "$WORKFLOW" || true)"

# 2. Minimal permissions. Reject `write-all` or any `write` scope, and require
#    the top-level block to be `contents: read`.
TOP_PERMISSIONS="$(
  awk '
    /^permissions:/ { inside = 1; next }
    inside && /^[^[:space:]]/ { inside = 0 }
    inside { print }
  ' <<<"$BODY"
)"
if grep -qE '^[[:space:]]*permissions:[[:space:]]*write-all' <<<"$BODY"; then
  fail "'permissions: write-all' grants more than this job needs (use contents: read)"
elif grep -qE "^[[:space:]]+[a-z-]+:[[:space:]]*[\"']?write[\"']?[[:space:]]*(#.*)?\$|permissions:[[:space:]]*\{.*write" <<<"$BODY"; then
  fail "a scope is granted write — the App token pushes, so read is enough"
elif ! grep -qE '^[[:space:]]+contents:[[:space:]]*read[[:space:]]*(#.*)?$' <<<"$TOP_PERMISSIONS"; then
  fail "the top-level permissions block is not 'contents: read'"
else
  ok "read-only permissions (contents: read, no write scope)"
fi

# 3. cargo fmt invocation present. Require `--all` so the whole workspace is
#    formatted (matches quality.sh and ci.yml's `cargo fmt --all -- --check`).
if grep -qE 'cargo[[:space:]]+fmt[[:space:]]+--all' "$WORKFLOW"; then
  ok "cargo fmt --all invocation present"
else
  fail "no 'cargo fmt --all' invocation"
fi

# 4. neat-core lock sync present (Issue #542). Scoped `-p neat-core` keeps
#    crates.io bumps on the quarantine / weekly path; only the path-dep
#    version (and the workspace member version Cargo rewrites with it) moves.
if grep -qE 'cargo[[:space:]]+update[[:space:]]+-p[[:space:]]+neat-core' "$WORKFLOW"; then
  ok "cargo update -p neat-core lock sync present"
else
  fail "no 'cargo update -p neat-core' — PRs will leave Cargo.lock lagging NEAT-AI-core (Issue #542)"
fi

# 5. Change-detection guard on the commit/push step. We look for a step that
#    declares `if:` and references the detection output — the specific id
#    name is flexible but the presence of conditional commit/push is
#    mandatory for idempotency.
#    The pattern: somewhere in the file, a step's `if:` references
#    `steps.<id>.outputs.` — that is the only way a prior step's change
#    detection can gate the commit.
if grep -qE '^[[:space:]]*if:[[:space:]]*steps\.[A-Za-z0-9_-]+\.outputs\.' "$WORKFLOW"; then
  ok "commit/push is conditional on change-detection output (idempotent guard)"
else
  fail "no conditional 'if: steps.*.outputs.*' guard — commit/push must be conditional"
fi

# 6. Fork-PR safety — skip when the PR head is on a fork. Any of the common
#    forms satisfy this check: comparing `head.repo.full_name` to
#    `github.repository`, or checking `head.repo.fork == false`.
if grep -qE 'github\.event\.pull_request\.head\.repo\.full_name[[:space:]]*==' "$WORKFLOW" \
  || grep -qE 'github\.event\.pull_request\.head\.repo\.fork' "$WORKFLOW"; then
  ok "fork PRs are excluded from the push step"
else
  fail "no head.repo check — pushes onto forks will fail silently"
fi

# 7. Strict bash in every run: block that does a commit/push sequence.
if grep -qE 'set[[:space:]]+-euo[[:space:]]+pipefail' "$WORKFLOW"; then
  ok "strict bash (set -euo pipefail) present"
else
  fail "no 'set -euo pipefail' in run: blocks — failures may be swallowed"
fi

# 8. The push goes through core's bot-push. The credential rules for that call
#    have one owner, `check-bot-push-callers.sh`.
if grep -qE '^[[:space:]]*(- )?uses:[[:space:]]*stSoftwareAU/NEAT-AI-core/\.github/actions/bot-push@' <<<"$BODY"; then
  ok "pushes through bot-push"
else
  fail "no bot-push step — the push must go through NEAT-AI-core's bot-push action"
fi

exit "$EXIT_CODE"
