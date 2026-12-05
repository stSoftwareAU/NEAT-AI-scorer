# Rust build cleanup (#694)

## Summary

Use the canonical core cleanup owner for normal build/run scripts, including
nested benchmark and quality builds. Preserve installed artefacts, shared
operator targets and reusable experiment data.

## Evidence

The new quality-entrypoint tests first failed because compiler output remained
after success and failure. The canonical lifecycle suite covers interruption,
abandonment, concurrency and shared-target preservation.

## Test Plan

Run `python3 scripts/test_cargo_cleanup.py`, the local runlib contract tests,
and shell syntax/lint checks. Full Rust/GPU gates require the repository toolchain
and native dependencies.


## Validation results

- The quality-entrypoint lifecycle suite passes all three tests (owned output
  after success/failure, and shared-target preservation).
- Changed shell scripts pass Bash syntax checks and whitespace checks.
- The full quality gate was attempted and stopped because Cargo is not installed
  in the execution environment. Rust compilation and GPU execution are unverified.
- Runlib contract: 22 passing assertions; family-sync suite: 19 passing
  tests; experiment driver: five passing tests, including persisted replay worker.
- ShellCheck reports pre-existing SC2337 warnings on grep pipelines; changed
  scripts pass with that existing warning excluded.
