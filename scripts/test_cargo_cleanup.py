#!/usr/bin/env python3
"""Drive the shipped quality gate with fake compilers, checking disk outcomes."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[1]


class CargoCleanup(unittest.TestCase):
    def run_gate(self, failure=False, shared=False):
        with tempfile.TemporaryDirectory(prefix="neat-cargo-cleanup-") as temp:
            root = Path(temp)
            checkout = root / "checkout"
            checkout.mkdir()
            (checkout / "tests/experiments").mkdir(parents=True)
            (checkout / "tests/experiments/__init__.py").write_text("")
            (checkout / "tests/experiments/test_fixture.py").write_text("import unittest\nclass Fixture(unittest.TestCase):\n    def test_fixture(self): pass\n")
            shutil.copy(REPO / "quality.sh", checkout / "quality.sh")
            for directory in ("scripts", "quality"):
                if not (REPO / directory).exists():
                    continue
                for original in (REPO / directory).rglob("*.sh"):
                    target = checkout / original.relative_to(REPO)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_text("#!/usr/bin/env bash\nexit 0\n")
                    target.chmod(0o755)
            (checkout / "scripts/test_cargo_cleanup.py").write_text("# fixture test gate\n")
            helper = REPO / "scripts/cargo-build-cleanup.sh"
            if helper.exists():
                shutil.copy(helper, checkout / "scripts/cargo-build-cleanup.sh")
            (checkout / "Cargo.toml").write_text('[package]\nname="fixture"\nversion="0.1.0"\n')
            tools = root / "bin"
            tools.mkdir()
            for tool in ("shellcheck", "actionlint", "cargo-deny", "codespell", "gh", "bats"):
                (tools / tool).write_text("#!/usr/bin/env bash\nexit 0\n")
                (tools / tool).chmod(0o755)
            (tools / "cargo").write_text('''#!/usr/bin/env bash
set -eu
if [ "$1" = metadata ]; then
  printf '{"target_directory":"%s"}\\n' "${CARGO_TARGET_DIR:-$PWD/target}"
  exit 0
fi
case "$1" in
 build|clippy|test|doc|check)
  target="${CARGO_TARGET_DIR:-$PWD/target}"
  mkdir -p "$target"
  printf object > "$target/object"
  printf '%s\\n' "$target" >> "$FIXTURE_ROOT/targets"
  exit "$COMPILE_STATUS"
  ;;
esac
''')
            (tools / "cargo").chmod(0o755)
            keep = checkout / "target/keep"
            keep.parent.mkdir()
            keep.write_text("existing operator output")
            env = dict(os.environ, PATH=f"{tools}:{os.environ['PATH']}",
                       FIXTURE_ROOT=str(root), COMPILE_STATUS="27" if failure else "0")
            env.pop("CARGO_TARGET_DIR", None)
            env.pop("CARGO_BUILD_TARGET_DIR", None)
            env.pop("NEAT_CARGO_CLEANUP_ROOT", None)
            if shared:
                env["CARGO_TARGET_DIR"] = str(root / "shared")
            result = subprocess.run(["bash", "quality.sh"], cwd=checkout, env=env,
                                    text=True, capture_output=True, timeout=30)
            self.assertEqual(result.returncode, 27 if failure else 0, result.stdout + result.stderr)
            targets = (root / "targets").read_text().splitlines()
            self.assertTrue(targets)
            for target in targets:
                self.assertEqual(Path(target).exists(), shared, result.stdout + result.stderr)
            self.assertEqual(keep.read_text(), "existing operator output")
            if shared:
                self.assertIn("preserving", result.stderr.lower())
            else:
                self.assertIn("bytes", result.stderr)

    def test_success(self):
        self.run_gate()

    def test_failure(self):
        self.run_gate(failure=True)

    def test_shared_target(self):
        self.run_gate(shared=True)


if __name__ == "__main__":
    unittest.main()
