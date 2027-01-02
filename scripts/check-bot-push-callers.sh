#!/usr/bin/env bash
# Validate the workflows' commit pushes (Issues #435, #497, #498, #736).
#
# NEAT-AI-core's `bot-push` action is the family's one home for minting the
# repository-scoped App token, committing, rebasing and pushing
# (NEAT-AI-core#1105). Core tests the action itself; this gate parses each
# workflow as YAML and keeps this repository's callers right.
#
# Every workflow must:
#   a. Parse to a mapping (otherwise it is not checked, so it fails).
#   b. Never read the shared ACTIONS_PUSH token, every secret, or a secret by a
#      computed name; never use `secrets: inherit` (#736).
#   c. Carry no push of its own — it delegates to the action.
#   d. Hand the App secrets only to a bot-push step (#498).
#   e. Call bot-push pinned to a 40-character SHA, with both App secrets, a
#      patch and its paths (#497), no push-pat, `allow-github-token: "false"`,
#      no `if:` or continue-on-error, and no skip marker in the message, so a
#      missing credential or failed push is visible (#435, #736).
#   f. In a workflow that calls bot-push, every job's GITHUB_TOKEN has
#      declared, write-free permissions (this script owns that rule). The
#      pushing job also names no environment and stores no checkout credential.
#   g. Start a workflow that calls bot-push on `pull_request`.
#   h. Start any pull_request workflow that runs on `opened` on `synchronize`
#      too, so a bot commit is checked.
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

# Prints one tab-separated `OK|FAIL <file> <message>` line per verdict. A
# function, so bash 3.2 never has to parse the heredoc inside `$(…)`.
parse_workflows() {
  python3 - "$CHECK_TARGET" <<'PY'
import glob
import os
import re
import sys

import yaml

ACTION = "stsoftwareau/neat-ai-core/.github/actions/bot-push"
SECRET = r"""secrets\s*(?:\.\s*|\[\s*['"])"""
SHARED = re.compile(SECRET + r"ACTIONS_PUSH(?![A-Za-z0-9_-])", re.I)
APP = re.compile(SECRET + r"ACTIONS_PUSH_APP_", re.I)
EVERY = re.compile(
    r"""[(,]\s*secrets\s*[),]|secrets\s*\.\s*\*|secrets\s*\[(?!\s*(?:'[^']*'|"[^"]*")\s*\])""",
    re.I,
)
PUSH = re.compile(
    r"""create-github-app-token|extraheader|(^|[^A-Za-z0-9_-])push\s+origin|git["}]*\s+([^|;&]*\s)?push(?=\s|$|[;&|)"'`<>}])""",
    re.I,
)
SKIP = re.compile(
    r"\[(skip ci|ci skip|no ci|skip actions|actions skip)\]|skip-checks:\s*true", re.I
)
OWN_PUSH = "carries its own push — commit and push through NEAT-AI-core's bot-push action"
SHARED_MSG = "reads the shared token ACTIONS_PUSH"
EVERY_MSG = "reads every secret, or one by a computed name"


def mapping(value):
    return value if isinstance(value, dict) else {}


def sequence(value):
    return value if isinstance(value, list) else []


def is_false(value):
    return value is False or value == "false"


def is_bot_step(step):
    uses = mapping(step).get("uses")
    return isinstance(uses, str) and uses.strip().lower().split("@")[0] == ACTION


def shell_code(script):
    """The script without comments, backslash-newline continuations joined."""
    code, quote = [], ""
    i, word_start = 0, True
    while i < len(script):
        char = script[i]
        if char == "\\" and quote != "'":
            if script[i + 1 : i + 2] != "\n":
                code.append(script[i : i + 2])
                word_start = False
            i += 2
            continue
        if not quote and char == "#" and word_start:
            end = script.find("\n", i)
            i = len(script) if end < 0 else end
            continue
        if char == quote:
            quote = ""
        elif not quote and char in "'\"":
            quote = char
        word_start = not quote and char in " \t\n;&|("
        code.append(char)
        i += 1
    return "".join(code)


def strings(node, key=None, app_allowed=False):
    """Yield (key, string, whether an App secret may appear there)."""
    if isinstance(node, str):
        yield key, node, app_allowed
    elif isinstance(node, dict):
        bot = is_bot_step(node)
        for name, value in node.items():
            if isinstance(name, str):
                yield None, name, app_allowed
            allowed = app_allowed or (bot and name == "with")
            yield from strings(value, name, allowed)
    elif isinstance(node, list):
        for value in node:
            yield from strings(value, key, app_allowed)


def triggers(workflow):
    # YAML 1.1 reads the bare key `on` as True.
    on = workflow.get("on", workflow.get(True))
    if isinstance(on, str):
        return {on: None}
    if isinstance(on, list):
        return {name: None for name in on if isinstance(name, str)}
    return mapping(on)


def step_problems(step, job):
    inputs = {str(k).lower(): v for k, v in mapping(step.get("with")).items()}
    ref = step["uses"].strip().partition("@")[2]
    if not re.fullmatch(r"[0-9a-f]{40}", ref):
        yield "does not pin bot-push to a 40-character commit SHA"
    for name, secret in (
        ("app-client-id", "ACTIONS_PUSH_APP_CLIENT_ID"),
        ("app-private-key", "ACTIONS_PUSH_APP_PRIVATE_KEY"),
    ):
        value = str(inputs.get(name, "")).strip()
        if not re.fullmatch(r"\$\{\{\s*secrets\.%s\s*\}\}" % secret, value, re.I):
            yield "does not pass %s from secrets.%s" % (name, secret)
    if "push-pat" in inputs:
        yield "is handed push-pat — the App token is the only push credential"
    if not is_false(inputs.get("allow-github-token")):
        yield 'does not set allow-github-token: "false" — bot-push would fall back to GITHUB_TOKEN'
    if not str(inputs.get("patch-artifact") or "").strip():
        yield "passes no patch-artifact — run the scripts in a job without the credential"
    if not str(inputs.get("add-paths") or "").strip():
        yield "passes no add-paths — name what the patch may change"
    if "if" in step:
        yield "has an `if:` — a missing credential could be skipped silently"
    for scope in (step, job):
        if "continue-on-error" in scope and not is_false(scope["continue-on-error"]):
            yield "sets continue-on-error — a failed push would look green"
            break
    if SKIP.search(str(inputs.get("commit-message", ""))):
        yield "commit-message carries a skip marker — the bot commit would start no checks"


def permission_problems(job_id, job, workflow):
    permissions = job["permissions"] if "permissions" in job else workflow.get("permissions")
    if not isinstance(permissions, dict) or "write" in permissions.values():
        yield (
            "job '%s' gives GITHUB_TOKEN write access, or declares no permissions"
            " — the App token pushes, so read is enough" % job_id
        )


def job_problems(job_id, job):
    """Rules for the pushing job alone."""
    if "environment" in job:
        yield "job '%s' names an environment, which could wait for an approval" % job_id
    for step in sequence(job.get("steps")):
        uses = str(mapping(step).get("uses", "")).lower()
        if uses.startswith("actions/checkout@"):
            inputs = {str(k).lower(): v for k, v in mapping(step.get("with")).items()}
            if not is_false(inputs.get("persist-credentials")) or "token" in inputs:
                yield (
                    "job '%s' checks out with a stored credential, which git would"
                    " send beside the App token" % job_id
                )


def check(workflow):
    """Return (failures, passing bot-push step names)."""
    failures, passed = [], []
    for key, text, app_allowed in strings(workflow):
        if key == "if":
            expression = text
        elif "${{" in text:
            expression = text[text.index("${{") :]
        else:
            expression = ""
        if SHARED.search(expression):
            failures.append(SHARED_MSG)
        if EVERY.search(expression):
            failures.append(EVERY_MSG)
        if APP.search(expression) and not app_allowed:
            failures.append("hands an App secret to something other than bot-push")
        if key != "name":
            code = shell_code(text) if key == "run" else text
            if any(PUSH.search(line) for line in code.split("\n")):
                failures.append(OWN_PUSH)

    on = triggers(workflow)
    called = mapping(mapping(on.get("workflow_call")).get("secrets"))
    if any(str(name).upper() == "ACTIONS_PUSH" for name in called):
        failures.append(SHARED_MSG)

    jobs = {k: mapping(v) for k, v in mapping(workflow.get("jobs")).items()}
    calls_bot_push = any(
        is_bot_step(step) for job in jobs.values() for step in sequence(job.get("steps"))
    )
    for job_id, job in jobs.items():
        if job.get("secrets") == "inherit":
            failures.append("passes every secret with secrets: inherit")
        denied = []
        if calls_bot_push:
            denied = list(permission_problems(job_id, job, workflow))
            failures.extend(denied)
        bot_steps = [step for step in sequence(job.get("steps")) if is_bot_step(step)]
        if not bot_steps:
            continue
        pushing = list(job_problems(job_id, job))
        failures.extend(pushing)
        in_job = denied + pushing
        for step in bot_steps:
            name = step.get("name") or step["uses"]
            problems = ["step '%s' %s" % (name, what) for what in step_problems(step, job)]
            failures.extend(problems)
            if not problems and not in_job:
                passed.append(name)

    if calls_bot_push and "pull_request" not in on:
        failures.append("is not started by pull_request — the bot job would need a manual start")
    if "pull_request" in on:
        types = mapping(on["pull_request"]).get("types")
        if types is None:
            types = ["opened", "synchronize", "reopened"]
        elif isinstance(types, str):
            types = [types]
        if "opened" in types and "synchronize" not in types:
            failures.append(
                "starts on an opened pull request but not on `synchronize`"
                " — a bot commit would not be checked"
            )
    return failures, passed


def report(verdict, name, message):
    print("\t".join([verdict, name, " ".join(str(message).split())]))


directory = glob.escape(sys.argv[1])
for path in sorted(
    glob.glob(os.path.join(directory, "*.yml")) + glob.glob(os.path.join(directory, "*.yaml"))
):
    name = os.path.basename(path)
    try:
        with open(path, encoding="utf-8") as handle:
            workflow = yaml.safe_load(handle)
    except (yaml.YAMLError, UnicodeDecodeError, ValueError):
        workflow = None
    if not isinstance(workflow, dict):
        report("FAIL", name, "does not parse as a YAML mapping — not checked")
        continue
    failures, passed = check(workflow)
    for message in dict.fromkeys(failures):
        report("FAIL", name, message)
    for step in passed:
        report("OK", name, "'%s' delegates to bot-push" % step)
PY
}

if ! python3 -c 'import yaml' >/dev/null 2>&1; then
  fail "needs python3 with PyYAML to parse the workflows — nothing was checked"
  exit "$EXIT_CODE"
fi
if ! report="$(parse_workflows)"; then
  fail "the python3 with PyYAML parser failed — the workflows were not checked"
  exit "$EXIT_CODE"
fi

CALLS=0
while IFS=$'\t' read -r verdict file message; do
  [[ -n "$verdict" ]] || continue
  check_subject "$file"
  if [[ "$verdict" == "OK" ]]; then
    CALLS=$((CALLS + 1))
    ok "$message"
  else
    fail "$message"
  fi
done <<<"$report"

check_subject ""
if [[ "$CALLS" -eq 0 && "$EXIT_CODE" -eq 0 ]]; then
  fail "no workflow under $CHECK_TARGET calls bot-push — nothing was checked"
fi

exit "$EXIT_CODE"
