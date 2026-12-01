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

/// Entries already sitting in the temp dir (including PID-named look-alikes
/// and a symlink out of them) survive a default run unchanged, receive no
/// writes, and the run's own scratch directory is gone afterwards.
#[cfg(unix)]
#[test]
fn default_run_leaves_preexisting_temp_entries_untouched() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let tmpdir = tmp.path().join("tmp");
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&tmpdir).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("precious.txt"), "precious").unwrap();

    // Deterministically occupy the path the old implementation would use: a
    // launcher shell seeds `compaction_bench-<its own pid>` (stale corpus part,
    // stale creature, symlink out of the root) and then `exec`s the real CLI, so
    // the benchmark inherits that very PID. No reliance on PID proximity.
    let launcher = r#"root="$TMPDIR/compaction_bench-$$"
mkdir -p "$root/data" "$root/originals" &&
printf stale > "$root/data/part-99.bin" &&
printf '{}' > "$root/originals/stale.json" &&
ln -s "$OUTSIDE" "$root/compacted" &&
printf '%s' "$$" > "$PIDFILE" &&
exec "$BIN" "$@""#;
    let pidfile = tmp.path().join("child.pid");

    let run = |envs_tmp: &std::path::Path, seed: bool| {
        let mut cmd = if seed {
            let mut c = Command::new("sh");
            c.args(["-c", launcher, "launcher"]);
            c
        } else {
            Command::new(env!("CARGO_BIN_EXE_compaction_bench"))
        };
        cmd.args([
            "--shape",
            "small",
            "--bytes",
            "20000",
            "--repeats",
            "1",
            "--variants",
            "1",
        ])
        .env("TMPDIR", envs_tmp)
        .env("OUTSIDE", &outside)
        .env("PIDFILE", &pidfile)
        .env("BIN", env!("CARGO_BIN_EXE_compaction_bench"));
        cmd.output().expect("run compaction_bench")
    };

    let out = run(&tmpdir, true);
    let child_pid = std::fs::read_to_string(&pidfile).expect("launcher recorded its pid");
    let planted = [tmpdir.join(format!("compaction_bench-{child_pid}"))];
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for root in &planted {
        assert_eq!(
            std::fs::read_to_string(root.join("data").join("part-99.bin")).unwrap(),
            "stale"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("originals").join("stale.json")).unwrap(),
            "{}"
        );
        assert!(root.join("compacted").is_symlink());
    }
    let outside_entries: Vec<_> = std::fs::read_dir(&outside)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(outside_entries, ["precious.txt"], "nothing written outside");
    let left: usize = std::fs::read_dir(&tmpdir).unwrap().count();
    assert_eq!(left, planted.len(), "the run's own scratch dir was removed");

    // Control: a clean temp dir also succeeds and is left empty.
    let clean = tmp.path().join("clean");
    std::fs::create_dir_all(&clean).unwrap();
    let out = run(&clean, false);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read_dir(&clean).unwrap().count(), 0);
}
