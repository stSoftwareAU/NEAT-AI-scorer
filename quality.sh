#!/bin/bash
# Local gate — mirrors `.github/workflows/ci.yml` plus shellcheck, cargo-deny, doc, release.
set -euo pipefail

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi

# The outer owner keeps Cargo scratch alive through the entire command, even
# when this script installs its own EXIT trap for reports or temporary data.
CLEANUP_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/." && pwd -P)"
if [[ "${NEAT_CARGO_CLEANUP_ROOT:-}" != "$CLEANUP_ROOT" && "${1:-}" != --help && "${1:-}" != -h ]]; then
  exec bash "$CLEANUP_ROOT/scripts/cargo-build-cleanup.sh" "$CLEANUP_ROOT" -- bash "${BASH_SOURCE[0]}" "$@"
fi

export RUSTFLAGS="-D warnings"

python3 scripts/test_cargo_cleanup.py

echo "🔍 Pre-deployment Quality Check (NEAT-AI-scorer)"
echo "==============================================="

echo "📝 Checking bash script syntax..."
find . -name "*.sh" -type f -not -path "./target/*" -not -path "./.git/*" -exec bash -n {} \;

echo "Running shellcheck on bash scripts..."
if ! command -v shellcheck &>/dev/null; then
  echo "shellcheck is required — install: https://github.com/koalaman/shellcheck#installing"
  exit 1
fi
SHELLCHECK_FAILED=0
while IFS= read -r script; do
  echo "  shellcheck: $script"
  # -x follows `# shellcheck source=` directives so the shared guard-script
  # harness (scripts/lib/check-harness.sh, Issue #512) is analysed in context.
  if ! shellcheck -x -s bash "$script"; then
    SHELLCHECK_FAILED=1
  fi
done < <(find . -name "*.sh" -type f -not -path "./target/*" -not -path "./.git/*")
if [[ "$SHELLCHECK_FAILED" -ne 0 ]]; then
  echo "shellcheck: FAILED"
  exit 1
fi
echo "shellcheck: all scripts passed"

echo "📦 Checking scripts/runlib.sh already-installed contract (Issue #629)..."
./scripts/test-runlib.sh

echo "🔄 Validating the canonical runlib.sh family-sync workflow (Issue #629)..."
./scripts/check-family-sync-workflow.sh

echo "🦀 Validating pinned rust-toolchain.toml (Issue #209)..."
./scripts/check-rust-toolchain.sh

echo "🛡️  Validating crate-level rustc lint hardening (Issue #274)..."
./scripts/check-rust-lints.sh

echo "🧩 Validating the NEAT-AI-core sibling checkout stays retired (Issues #401, #630)..."
./scripts/check-neat-core-composite-action.sh

echo "🚧 Gating on unhandled breaking neat-core bump (Issues #252, #630)..."
# Mirrors the CI `validation` job step. Reads the pinned release tag from
# `Cargo.lock`, so it runs everywhere — no sibling clone is involved.
./scripts/check-neat-core-version.sh

echo "🔐 Validating the workflows that run core's shared scans (Issues #21, #47)..."
./scripts/check-core-scan-workflow.sh --workflow .github/workflows/gitleaks.yml
./scripts/check-core-scan-workflow.sh --workflow .github/workflows/semgrep.yml

echo "🦀 Validating Cargo Security Audit workflow (Issue #64)..."
./scripts/check-cargo-audit-workflow.sh

echo "🤖 Validating Dependabot cargo update channel (Issue #658)..."
./scripts/check-dependabot-config.sh

echo "📋 Validating SBOM workflow (Issue #172)..."
./scripts/check-sbom-workflow.sh

echo "⚡ Validating prebuilt cargo tool installs in CI (Issue #208)..."
./scripts/check-prebuilt-tool-install.sh

echo "🧹 Validating Cargo Quality (fmt + clippy) workflow (Issue #66)..."
./scripts/check-cargo-quality-workflow.sh

echo "🐚 Guarding against duplicated ShellCheck across workflows (Issue #157)..."
./scripts/check-shellcheck-dedup.sh

echo "📝 Validating Markdown Lint workflow (Issue #63)..."
./scripts/check-markdown-lint-workflow.sh

echo "🎬 Validating Actionlint workflow (Issue #195)..."
./scripts/check-actionlint-workflow.sh

echo "📦 Validating Dependency Review workflow (Issue #62)..."
./scripts/check-dependency-review-workflow.sh

echo "👥 Validating CODEOWNERS coverage for .github/workflows/ (Issue #176)..."
./scripts/check-codeowners.sh

echo "🔒 Validating SECURITY.md vulnerability disclosure policy (Issue #177)..."
./scripts/check-security-policy.sh

echo "🪄 Validating auto-format PR workflow (Issue #19)..."
./scripts/check-auto-format-workflow.sh

echo "🔑 Validating every workflow pushes through core's bot-push (Issues #435, #497, #498)..."
./scripts/check-bot-push-callers.sh

echo "🧭 Validating CI job dependency graph (Issue #23)..."
./scripts/check-ci-job-graph.sh

echo "🚫 Validating CI checker does not re-trigger on push to Develop (Issue #370)..."
./scripts/check-ci-push-trigger.sh

echo "🎯 Validating CI gates milestone PRs (Issue #393)..."
./scripts/check-milestone-branch-filter.sh

echo "🎯 Validating Gitleaks gates milestone PRs (Issue #394)..."
./scripts/check-milestone-branch-filter.sh --workflow .github/workflows/gitleaks.yml

echo "🎯 Validating CodeQL gates milestone PRs (NEAT-AI-Discovery#2651)..."
./scripts/check-milestone-branch-filter.sh --workflow .github/workflows/codeql.yml

echo "🔢 Validating workflow action versions for Node 24 compat (Issue #24)..."
./scripts/check-workflow-action-versions.sh

echo "🔑 Validating CI least-privilege token scope (Issue #155)..."
./scripts/check-ci-permissions.sh

echo "🔐 Validating guarded workflow checkouts disable credential persistence (Issues #388, #389)..."
./scripts/check-persist-credentials.sh

echo "⏱️  Validating per-job timeout-minutes across workflows (Issue #154)..."
./scripts/check-workflow-timeouts.sh

echo "🔁 Validating concurrency groups on pile-up-prone workflows (Issue #156)..."
./scripts/check-workflow-concurrency.sh

echo "🔒 Validating credential-free checkouts set persist-credentials: false (Issue #380)..."
./scripts/check-persist-credentials.sh

echo "🛟 Validating risk-bearing multi-line run: blocks open with set -euo pipefail (Issue #400)..."
./scripts/check-run-block-safety.sh

echo "📖 Validating README 'matches CI' block aligns with the CI quality job (Issue #212)..."
./scripts/check-readme-ci-alignment.sh

echo "📚 Validating read-chunk docs match read_tuning.rs constants (Issue #504)..."
./scripts/check-read-bytes-docs.sh

echo "🎛️  Validating self-tuning docs match the shipped knob tiers (Issue #550)..."
./scripts/check-self-tuning-docs.sh

echo "🖥️  Validating gpuBackend docs match GpuBackendLabel (Issue #507)..."
./scripts/check-gpu-backend-docs.sh

echo "📐 Validating RMSE docs keep ordering and reported score distinct (Issue #556)..."
./scripts/check-rmse-docs.sh

echo "🗄️  Validating the PR-summary archive is single and documented (Issue #508)..."
./scripts/check-pr-summary-archive.sh

echo "📦 Validating the binary list is single-homed in the README (Issue #509)..."
./scripts/check-binary-list-docs.sh

echo "🔗 Validating cross-document citations resolve (Issue #505)..."
./scripts/check-docs-cross-references.sh

echo "🖼️  Validating the README branding banner hot-links the hub preview (Issue #565)..."
./scripts/check-readme-banner.sh

echo "🕵️  Validating README names no private repository (Issue #450)..."
./scripts/check-readme-private-repo-refs.sh

echo "🕵️  Validating sources/scripts/AGENTS.md name no private repository (Issue #452)..."
./scripts/check-source-private-repo-refs.sh

echo "🕵️  Validating CHANGELOG and docs name no private repository (Issue #453)..."
./scripts/check-docs-private-repo-refs.sh

echo "🕵️  Validating the tree names no private automation repository (Issue #451)..."
./scripts/check-private-automation-repo-refs.sh

echo "📝 Running codespell preflight (mirrors CI spell-check job)..."
if ! ./scripts/spell-check.sh; then
  echo "spell-check: FAILED — fix the typos above or update .codespellrc (see README)."
  exit 1
fi

echo "🧰 Running bash helper tests (bats)..."
if command -v bats &>/dev/null; then
  # Only execute the bats suites we ship under tests/scripts — keeps runtime
  # scoped to shell helpers and avoids pulling in unrelated directories.
  if [ -d "tests/scripts" ]; then
    bats tests/scripts
  fi
else
  echo "⚠️  bats not installed — skipping shell helper tests"
  echo "   Install with: brew install bats-core  (or your package manager)"
fi

echo "📦 Dependency upgrade step (opt-in — read-only by default, Issue #210)..."
# Default gate is read-only against Cargo.lock / Cargo.toml. Pass --upgrade
# (or QUALITY_UPGRADE=1) to bump library dependencies via cargo-edit.
./scripts/cargo-upgrade.sh "$@"

echo "📜 Running licence and dependency audit (cargo-deny)..."
if ! command -v cargo-deny &>/dev/null; then
  echo "cargo-deny is required — install: cargo install cargo-deny --locked"
  exit 1
fi
cargo deny check

echo "🪄 Auto-formatting Rust code..."
cargo fmt --all

echo "🔧 Running linter..."
cargo clippy --workspace --all-targets --all-features -- \
  -D warnings \
  -D clippy::filter_next \
  -D clippy::collapsible_if

echo "✅ Running type checks..."
cargo check --workspace --all-targets --all-features

echo "🏗️ Building (debug)..."
cargo build --workspace

echo "🧪 Running tests..."
cargo test --workspace --all-features -- --test-threads=2

echo "🧩 Checking the library without the programs..."
cargo clippy -p rust_scorer --lib --no-default-features -- -D warnings
cargo test -p rust_scorer --lib --no-default-features

echo "📖 Building documentation..."
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

echo "🏗️ Building release..."
cargo build --workspace --release

echo "✅ All quality checks passed!"
