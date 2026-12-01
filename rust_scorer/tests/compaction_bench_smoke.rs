//! Issue #690 — `compaction_bench` smoke test on the small shape.

use std::process::Command;

use rust_scorer::compaction_parity::SAFE_COMPACTION_REL_ERROR_TOLERANCE;

#[test]
fn compaction_bench_reports_pairs_and_a_summary_within_tolerance() {
    let out = Command::new(env!("CARGO_BIN_EXE_compaction_bench"))
        .args([
            "--shape",
            "small",
            "--bytes",
            "200000",
            "--repeats",
            "1",
            "--variants",
            "2",
        ])
        .output()
        .expect("run compaction_bench");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rows: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).expect("one JSON object per line"))
        .collect();
    assert_eq!(rows.len(), 4, "three creatures plus the summary");
    let names: Vec<&str> = rows[..3]
        .iter()
        .map(|r| r["creature"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["base", "variant-00", "variant-01"]);
    for r in &rows[..3] {
        assert!(r["comparison"]["original"]["error"].as_f64().unwrap() > 0.0);
        assert!(r["compactMs"].as_f64().unwrap() >= 0.0);
    }
    assert!(
        rows[..3]
            .iter()
            .any(|r| r["comparison"]["original"]["meanValuePenalty"]
                .as_f64()
                .unwrap()
                > 0.0),
        "at least one creature must carry a magnitude penalty"
    );
    let summary = &rows[3];
    assert_eq!(summary["summary"], true);
    assert_eq!(summary["creatures"], 3);
    assert!(summary["changed"].as_u64().unwrap() >= 2, "{summary}");
    assert_eq!(summary["withinSafeTolerance"], true);
    assert!(
        summary["maxRelErrorDelta"].as_f64().unwrap() <= SAFE_COMPACTION_REL_ERROR_TOLERANCE,
        "{summary}"
    );
    assert_eq!(
        summary["wallMs"]["original"]["runs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn emit_dir_refuses_a_non_empty_directory_and_accepts_a_fresh_one() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mine = tmp.path().join("mine");
    std::fs::create_dir_all(mine.join("originals")).unwrap();
    std::fs::write(mine.join("keep.txt"), "keep me").unwrap();
    std::fs::write(mine.join("originals").join("mine.json"), "{\"mine\":1}").unwrap();

    let run = |dir: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_compaction_bench"))
            .args([
                "--shape",
                "small",
                "--bytes",
                "20000",
                "--repeats",
                "1",
                "--variants",
                "1",
                "--emit-dir",
            ])
            .arg(dir)
            .output()
            .expect("run compaction_bench")
    };

    let out = run(&mine);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("not empty"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(mine.join("keep.txt")).unwrap(),
        "keep me"
    );
    assert_eq!(
        std::fs::read_to_string(mine.join("originals").join("mine.json")).unwrap(),
        "{\"mine\":1}"
    );

    let fresh = tmp.path().join("fresh");
    let out = run(&fresh);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(fresh.join("originals/base.json").is_file());
    assert!(fresh.join("compacted/base.json").is_file());
}
