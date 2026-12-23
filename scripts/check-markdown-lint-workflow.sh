#!/usr/bin/env bash
# Validate the standalone Markdown Lint workflow (Issue #63).
#
# The markdown-lint workflow must:
#   1. Trigger on pull_request so every change is linted before merge.
#   2. Declare an explicit `permissions:` block (least privilege —
#      `contents: read` is sufficient because markdownlint only reads source).
#   3. Run the lint through NEAT-AI-core's family composite action,
#      `stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint`, pinned to a
#      40-character core commit SHA (NEAT-AI-core#1079). The checkout without persisted credentials
#      (Issue #384), the exact Node, the exact markdownlint-cli2 install
#      (Issue #639) and the run itself live in that action now, so they are
#      checked in core, not here.
#
# The script takes a single optional `--workflow PATH` argument so BATS tests
# can exercise it against fixtures. When called with no argument it validates
# `.github/workflows/markdown-lint.yml` relative to the repo root.
set -euo pipefail

# Shared workflow-validation helpers (Issues #511, #514) — the `actions/checkout`
# pin rule and the least-privilege `permissions:` rule each live in one place
# instead of inline copies that drift apart.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKFLOW_CHECKS_LIB="$SCRIPT_DIR/lib/workflow-checks.sh"
if [[ ! -r "$WORKFLOW_CHECKS_LIB" ]]; then
  echo "Missing shared helper: $WORKFLOW_CHECKS_LIB" >&2
  exit 2
fi
# shellcheck source=lib/workflow-checks.sh disable=SC1091
source "$WORKFLOW_CHECKS_LIB"

usage() {
  cat <<'EOF'
Usage: check-markdown-lint-workflow.sh [--workflow PATH]

Options:
  --workflow PATH   Path to the markdown-lint workflow YAML file (default:
                    .github/workflows/markdown-lint.yml relative to the repo
                    root).
  -h, --help        Show this message.

Exits 0 when the workflow satisfies every rule listed in the script header.
Exits non-zero with a descriptive message otherwise.
EOF
}

WORKFLOW=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --workflow)
      WORKFLOW="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ -z "$WORKFLOW" ]]; then
  WORKFLOW="$SCRIPT_DIR/../.github/workflows/markdown-lint.yml"
fi

if [[ ! -f "$WORKFLOW" ]]; then
  echo "Workflow file not found: $WORKFLOW" >&2
  exit 2
fi

EXIT_CODE=0
fail() {
  echo "FAIL $WORKFLOW: $*" >&2
  EXIT_CODE=1
}
ok() {
  echo "OK   $WORKFLOW: $*"
}

# 1. Triggered on pull_request events.
if grep -qE '^[[:space:]]+pull_request:' "$WORKFLOW" \
  || grep -qE '^on:[[:space:]]*\[?.*pull_request' "$WORKFLOW"; then
  ok "triggers on pull_request"
else
  fail "workflow is not triggered on pull_request"
fi

# 2. Explicit permissions block (least privilege), via the shared rule in
#    scripts/lib/workflow-checks.sh (Issue #514).
require_readonly_permissions "$WORKFLOW"

# 3. The lint runs through NEAT-AI-core's family composite action
#    (NEAT-AI-core#1079): it checks the repository out without persisted
#    credentials, sets up an exact Node, installs one exact markdownlint-cli2
#    (Issue #639) and runs it against this repository's own config. Those
#    steps are guarded in core now. The caller must name the action pinned to
#    a 40-character core commit SHA, like every other action (Issue #100): the
#    organisation requires SHA-pinned actions, so GitHub refuses to start a
#    branch-referenced one. Any SHA passes, so when Dependabot moves the pin
#    and its `# vX.Y.Z` comment to a new core release (NEAT-AI-core#1081)
#    this check needs no change.
CORE_MARKDOWN_LINT_ACTION='stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint'
core_action_re='^[[:space:]]+(- )?uses:[[:space:]]*stSoftwareAU/NEAT-AI-core/\.github/actions/markdown-lint@[0-9a-f]{40}([[:space:]]+#.*)?[[:space:]]*$'
if grep -qE "$core_action_re" "$WORKFLOW"; then
  ok "markdown lint runs through $CORE_MARKDOWN_LINT_ACTION at a core commit SHA"
else
  fail "markdown lint does not call NEAT-AI-core's family action at a commit SHA — add a step 'uses: $CORE_MARKDOWN_LINT_ACTION@<40-character core commit SHA>' (NEAT-AI-core#1079)"
fi

# 6. A lint/checker workflow must gate the PR only — it must NOT trigger on
#    push to the default branch `Develop` (Issue #371, reversing Issue #207).
#    Once this check is a required status, a post-merge push run only duplicates
#    the run that already gated the PR: it wastes CI minutes and can leave a red
#    tick on the default branch for a check that already passed. The PR gate
#    (rule 1) is the sole gate a checker needs.
#      * No `push:` trigger              -> pass (PR-gated only).
#      * `push:` whose branches exclude   -> pass (non-default pushes are fine).
#        the default branch `Develop`
#      * `push:` reaching `Develop`, or   -> fail.
#        an unfiltered `push:`
if grep -qE '^[[:space:]]+push:' "$WORKFLOW"; then
  push_branches="$(awk '
    /^[[:space:]]+push:[[:space:]]*$/ { in_push = 1; next }
    in_push && /branches:/ { print; exit }
    in_push && /^[^[:space:]#]/ { exit }
  ' "$WORKFLOW")"
  if [[ -z "$push_branches" ]]; then
    fail "push trigger has an unfiltered branches list — a lint/checker workflow must not push to the default branch (Develop); remove push or exclude Develop (Issue #371)"
  elif echo "$push_branches" | grep -q 'Develop'; then
    fail "push trigger targets the default branch (Develop) — a lint/checker workflow should gate the PR only (Issue #371)"
  else
    ok "push trigger excludes the default branch (Develop)"
  fi
else
  ok "no push trigger — the lint workflow gates the PR only (Issue #371)"
fi

exit "$EXIT_CODE"
