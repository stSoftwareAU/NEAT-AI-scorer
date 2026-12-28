#!/usr/bin/env bash
# Validate the Semgrep SAST scanning workflow (Issue #47).
#
# The workflow must:
#   1. Trigger on `pull_request` so PRs are scanned before merge.
#   2. Declare an explicit read-only `permissions:` block (least privilege).
#   3. Run the scan through NEAT-AI-core's family composite action,
#      `stSoftwareAU/NEAT-AI-core/.github/actions/semgrep`, pinned to a
#      40-character core commit SHA (NEAT-AI-core#1106). The Semgrep version and
#      its digest, the rule set, the checkout without persisted credentials and
#      failing on a crashed scan live in that action, so core checks them.
#
# The script takes a single optional `--workflow PATH` argument so BATS tests
# can exercise it against fixtures. When called with no argument it validates
# `.github/workflows/semgrep.yml` relative to the repo root.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/check-harness.sh
source "$SCRIPT_DIR/lib/check-harness.sh"
# Shared workflow-validation helpers (Issues #511, #514).
WORKFLOW_CHECKS_LIB="$SCRIPT_DIR/lib/workflow-checks.sh"
if [[ ! -r "$WORKFLOW_CHECKS_LIB" ]]; then
  echo "Missing shared helper: $WORKFLOW_CHECKS_LIB" >&2
  exit 2
fi
# shellcheck source=lib/workflow-checks.sh disable=SC1091
source "$WORKFLOW_CHECKS_LIB"

usage() {
  cat <<'EOF'
Usage: check-semgrep-workflow.sh [--workflow PATH]

Options:
  --workflow PATH   Path to the Semgrep workflow YAML file (default:
                    .github/workflows/semgrep.yml relative to the repo root).
  -h, --help        Show this message.

Exits 0 when the workflow satisfies every rule listed in the script header.
Exits non-zero with a descriptive message otherwise.
EOF
}

parse_check_args --workflow ".github/workflows/semgrep.yml" "$@"
WORKFLOW="$CHECK_TARGET"
check_require_file "$WORKFLOW"
check_subject "$WORKFLOW"

# 1. Triggered on pull_request events.
if grep -qE '^on:[[:space:]]*$' "$WORKFLOW" && grep -qE '^[[:space:]]+pull_request:' "$WORKFLOW"; then
  ok "triggers on pull_request"
elif grep -qE '^on:[[:space:]]*\[?.*pull_request' "$WORKFLOW"; then
  ok "triggers on pull_request"
else
  fail "workflow is not triggered on pull_request"
fi

# 2. Explicit permissions block (least privilege), via the shared rule in
#    scripts/lib/workflow-checks.sh (Issue #514).
require_readonly_permissions "$WORKFLOW"

# 3. Core's action at a commit SHA. The organisation requires SHA-pinned
#    actions, so GitHub refuses to start a branch-referenced one. Any SHA
#    passes, so a Dependabot bump of the pin needs no change here.
ACTION='stSoftwareAU/NEAT-AI-core/.github/actions/semgrep'
if grep -qE "^[[:space:]]+(- )?uses:[[:space:]]*${ACTION//./\\.}@[0-9a-f]{40}([[:space:]]+#.*)?[[:space:]]*\$" "$WORKFLOW"; then
  ok "Semgrep runs through $ACTION at a core commit SHA"
else
  fail "Semgrep does not call NEAT-AI-core's family action at a commit SHA — add a step 'uses: $ACTION@<40-character core commit SHA>' (NEAT-AI-core#1106)"
fi

exit "$EXIT_CODE"
