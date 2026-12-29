//! `one_creature::mean_error` reports the error the command line does, for each
//! cost, forward-only or not. The two add the records up in different groups, so
//! the last few bits may differ.

use std::path::Path;
use std::process::Command;

use neat_core::creature::parse_creature_json;
use neat_core::training_data::find_bin_files;
use rust_scorer::cost::CostKind;
use rust_scorer::fixture_json::dense_mlp_creature_json;
use rust_scorer::one_creature::{Memory, mean_error};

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

fn command_line_error(creature: &Path, corpus: &Path, cost: CostKind) -> f64 {
    let output = Command::new(env!("CARGO_BIN_EXE_rust_scorer"))
        .args(["--cost", cost.as_str()])
        .args([creature, corpus])
        .output()
        .expect("the scorer runs");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    answer["error"].as_f64().expect("an error")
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
            let expected = command_line_error(&path, &corpus, cost);
            let found = mean_error(&creature, &files, cost, None, Memory::Cleared, &mut || true)
                .expect("an answer")
                .expect("not stopped");
            assert!(
                expected > 0.0,
                "{} of a corpus it doesn't fit",
                cost.as_str()
            );
            assert!(
                (found - expected).abs() <= expected * 1e-12,
                "{} with forwardOnly {forward_only}: {found} against {expected}",
                cost.as_str()
            );
        }
    }
}
