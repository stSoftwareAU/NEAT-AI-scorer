//! `one_creature::mean_error` reports the error the command line does, for each
//! cost, forward-only or not.
//!
//! The command line splits each batch of a forward-only creature between its
//! activation workers (the CPUs over the file readers). `neat-core` scores the
//! records of a slice in SIMD groups of four or more, with a lane-parallel
//! weighted sum and approximate squash, and the last `n % 4` of them one at a
//! time, with the single-record weighted sum and the exact squash. A split which
//! leaves such tails therefore moves a few records by `f32` rounding. Whether it
//! does depends on the host's CPU count, not its architecture (Issue #738), so
//! this test pins the worker count rather than taking the host's.

use std::path::Path;
use std::process::Command;

use neat_core::creature::parse_creature_json;
use neat_core::training_data::find_bin_files;
use rust_scorer::cost::CostKind;
use rust_scorer::fixture_json::dense_mlp_creature_json;
use rust_scorer::one_creature::{Memory, mean_error};

/// The relative difference allowed when the same records are scored together, so
/// only the order of the `f64` additions could differ.
const SAME_GROUPS_TOLERANCE: f64 = 1e-12;

/// The relative difference allowed when the command line splits the records
/// between two workers. The 1500- and 700-record files split into 750s and
/// 350s, each leaving 2 records for the single-record kernels: 8 of the 2,201
/// records change kernel. One `f32` rounding step (1.2e-7 relative) in each
/// would move the mean by 8/2201 * 1.2e-7 = 4e-10 before cancellation. The
/// bound is set from the measured difference, at most 1.8e-10 over the costs on
/// aarch64 and 2.7e-10 on x86-64. Leaving one record out would move the mean by
/// around 1/2201 = 4.5e-4, far outside it.
const OTHER_GROUPS_TOLERANCE: f64 = 1e-9;

/// Records of three inputs and two targets, in `0.1` to `0.9` so that every cost
/// is defined for them.
fn write_corpus(folder: &Path) {
    let mut step = 0_u32;
    for (file, records) in [1500, 1, 700].into_iter().enumerate() {
        let mut bytes = Vec::new();
        for _ in 0..records * 5 {
            step += 1;
            let value = 0.1 + 0.8 * ((step * 37 % 101) as f32 / 101.0);
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        std::fs::write(folder.join(format!("{file}.bin")), bytes).expect("a corpus file");
    }
}

/// The error the command line reports with one file reader and `workers`
/// activation workers, and whether it split any batch between them. The read
/// size is the default one whatever the host's environment says: a smaller one
/// would regroup the records too.
fn command_line_error(
    creature: &Path,
    corpus: &Path,
    cost: CostKind,
    workers: usize,
) -> (f64, bool) {
    let output = Command::new(env!("CARGO_BIN_EXE_rust_scorer"))
        .env("NEAT_SCORER_FILE_THREADS", "1")
        .env("NEAT_SCORER_ACTIVATION_THREADS", workers.to_string())
        .env_remove("NEAT_SCORER_READ_BYTES")
        .args(["--cost", cost.as_str()])
        .args([creature, corpus])
        .output()
        .expect("the scorer runs");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let split = answer["parallelActivationBatches"]
        .as_u64()
        .is_some_and(|batches| batches > 0);
    (answer["error"].as_f64().expect("an error"), split)
}

#[test]
fn it_reports_the_error_the_command_line_does() {
    let folder = tempfile::tempdir().expect("a folder");
    let corpus = folder.path().join("corpus");
    std::fs::create_dir(&corpus).expect("the corpus folder");
    write_corpus(&corpus);
    let files = find_bin_files(&corpus).expect("the corpus files");

    for forward_only in [true, false] {
        let mlp = dense_mlp_creature_json(3, 2, 6, "TANH");
        let mut text: serde_json::Value = serde_json::from_str(&mlp).expect("JSON");
        text["forwardOnly"] = forward_only.into();
        let text = text.to_string();
        let path = folder.path().join("creature.json");
        std::fs::write(&path, &text).expect("the creature file");
        let creature = parse_creature_json(&text).expect("a creature");
        for cost in CostKind::ALL {
            let found = mean_error(&creature, &files, cost, None, Memory::Cleared, &mut || true)
                .expect("an answer")
                .expect("not stopped");
            for workers in [1, 2] {
                let (expected, split) = command_line_error(&path, &corpus, cost, workers);
                assert_eq!(
                    split,
                    forward_only && workers > 1,
                    "{} with forwardOnly {forward_only} and {workers} workers: only a \
                     forward-only creature with more than one worker has its batches split",
                    cost.as_str()
                );
                let tolerance = if split {
                    OTHER_GROUPS_TOLERANCE
                } else {
                    SAME_GROUPS_TOLERANCE
                };
                assert!(
                    expected > 0.0,
                    "{} of a corpus it doesn't fit",
                    cost.as_str()
                );
                assert!(
                    (found - expected).abs() <= expected * tolerance,
                    "{} with forwardOnly {forward_only} and {workers} workers: \
                     {found} against {expected}",
                    cost.as_str()
                );
            }
        }
    }
}
