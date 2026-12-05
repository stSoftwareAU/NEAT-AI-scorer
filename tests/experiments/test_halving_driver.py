"""Deterministic protocol and statistics tests; native CLI tests cover the worker."""

import importlib.util
import argparse
import json
import shutil
from unittest import mock
import pathlib
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location(
    "halving_driver", pathlib.Path(__file__).resolve().parents[2] / "scripts/bench-halving.py"
)
DRIVER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(DRIVER)


class ProtocolTests(unittest.TestCase):
    def test_prepare_preserves_worker_for_replay_after_build_cleanup(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            target = root / "cargo-target"
            target.mkdir()
            worker = target / "halving_bench"
            worker.write_text("#!/bin/sh\necho worker\n")
            worker.chmod(0o755)
            cases = []
            for split in ("calibration", "validation"):
                creatures = root / split / "creatures"
                data = root / split / "data"
                creatures.mkdir(parents=True)
                data.mkdir()
                (creatures / "one.json").write_text(split)
                (data / "one.bin").write_text(split)
                cases.append({"id": split, "split": split, "kind": "synthetic",
                              "creaturesDir": str(creatures), "dataDir": str(data)})
            config = {"schema": "neat-halving-config/1", "cases": cases,
                      "seeds": [0, 17, 101], "repetitions": 4, "cost": "MSE",
                      "splitJustification": "independent cohorts",
                      "limits": {"maxCorpusBytes": 1024, "maxRecordEvaluations": 10000,
                                 "trialSeconds": 10, "totalSeconds": 120}}
            config_path = root / "config.json"
            config_path.write_text(json.dumps(config))
            manifest = root / "manifest.json"
            args = argparse.Namespace(binary=None, synthetic_root=None,
                                      config=str(config_path), manifest=str(manifest))

            def command(argv, seconds=30):
                if argv[0] == "cargo":
                    return json.dumps({"reason": "compiler-artifact",
                                       "target": {"name": "halving_bench"},
                                       "executable": str(worker)})
                return "fixture"

            with mock.patch.object(DRIVER, "checked_command", side_effect=command), \
                    mock.patch.object(DRIVER, "native_protocol", return_value={}), \
                    mock.patch.object(DRIVER, "source_identity", return_value="source"), \
                    mock.patch.object(DRIVER, "hardware", return_value={}):
                DRIVER.prepare(args)
            frozen = json.loads(manifest.read_text())
            shutil.rmtree(target)
            persisted = pathlib.Path(frozen["binary"])
            self.assertEqual(persisted.read_text(), "#!/bin/sh\necho worker\n")
            self.assertEqual(DRIVER.sha256(persisted), frozen["binarySha256"])
            self.assertTrue(persisted.stat().st_mode & 0o111)

    def test_counterbalance_places_each_arm_in_each_position(self):
        orders = [DRIVER.arm_order(i) for i in range(4)]
        for position in range(4):
            self.assertEqual({row[position] for row in orders}, set(DRIVER.ARMS))
        pairs = [(row[i], row[i + 1]) for row in orders for i in range(3)]
        self.assertEqual(len(set(pairs)), 12)

    def test_uncertainty_clusters_repetitions_by_seed(self):
        # Duplicating timings within a seed must not create independent evidence.
        result = DRIVER.distribution({0: [1.0] * 8, 17: [3.0] * 8, 101: [5.0] * 8})
        self.assertEqual(result["seedMeans"], [1.0, 3.0, 5.0])
        self.assertEqual(result["mean"], 3.0)
        self.assertEqual(result["pairs"], 24)
        self.assertEqual(result["bootstrap95"], DRIVER.distribution({0: [1.0], 17: [3.0], 101: [5.0]})["bootstrap95"])

    def test_hashes_detect_same_length_edits_and_extra_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            (root / "a.bin").write_bytes(b"abcd")
            before = DRIVER.inventory(root, ".bin")
            self.assertEqual(before, DRIVER.inventory(root, ".bin"))
            (root / "a.bin").write_bytes(b"abce")
            self.assertNotEqual(before, DRIVER.inventory(root, ".bin"))
            (root / "a.bin").write_bytes(b"abcd")
            (root / "b.bin").write_bytes(b"abcd")
            self.assertNotEqual(before, DRIVER.inventory(root, ".bin"))

    def test_protocol_requires_separate_splits_and_balanced_repetitions(self):
        cases = [{"id": "c", "split": "calibration", "kind": "synthetic"},
                 {"id": "v", "split": "validation", "kind": "synthetic"}]
        config = {"schema": "neat-halving-config/1", "cases": cases,
                  "seeds": [0, 17, 101], "repetitions": 4, "cost": "MSE",
                  "splitJustification": "independent cohorts",
                  "limits": {"maxCorpusBytes": 1024, "maxRecordEvaluations": 10000,
                             "trialSeconds": 10, "totalSeconds": 120}}
        DRIVER.validate_config(config)
        with self.assertRaisesRegex(ValueError, "multiple of four"):
            DRIVER.validate_config(dict(config, repetitions=3))
        with self.assertRaisesRegex(ValueError, "calibration and validation"):
            DRIVER.validate_config(dict(config, cases=cases[:1]))
        with self.assertRaisesRegex(ValueError, "distinct seeds"):
            DRIVER.validate_config(dict(config, seeds=[0, 0, 17]))


if __name__ == "__main__":
    unittest.main()
