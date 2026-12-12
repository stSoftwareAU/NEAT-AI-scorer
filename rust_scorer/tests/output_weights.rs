//! End-to-end tests for `--output-weights` (weighted MSE / RMSE).
//!
//! A creature with one output per forecast horizon has outputs on very
//! different scales; `--output-weights W1,W2,…` multiplies each output's
//! squared error by its weight before the mean over outputs, so no output
//! drowns the others out. The maths is neat-core's
//! `weighted_mse_sum_batch_packed`; these tests drive the compiled binary and
//! check every scoring path honours the weights (or refuses them loudly).
//!
//! Fixture: one input `x`, two IDENTITY outputs `o0 = x`, `o1 = 2x`, and two
//! records `(x=1; t=0,0)` and `(x=2; t=1,1)`. Per-record squared errors are
//! `(1, 4)` and `(1, 9)`, so
//!
//! * plain MSE    = ((1+4)/2 + (1+9)/2) / 2                     = 3.75
//! * weights 2,¼  = ((2·1 + ¼·4)/2 + (2·1 + ¼·9)/2) / 2 = (1.5 + 2.125) / 2 = 1.8125

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PLAIN_MSE: f64 = 3.75;
const WEIGHTED_MSE: f64 = 1.8125;
const WEIGHTS: &str = "2,0.25";

fn creature_json(forward_only: bool) -> String {
    format!(
        r#"{{"input":1,"output":2,"forwardOnly":{forward_only},"semanticVersion":"4.0.0","neurons":[
            {{"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"}},
            {{"type":"output","uuid":"output-1","bias":0.0,"squash":"IDENTITY"}}
        ],"synapses":[
            {{"fromUUID":"input-0","toUUID":"output-0","weight":1.0}},
            {{"fromUUID":"input-0","toUUID":"output-1","weight":2.0}}
        ]}}"#
    )
}

/// `creature.json`, `creatures/` (two copies) and `data/0.bin` under one root.
struct Fixture {
    _root: tempfile::TempDir,
    creature: PathBuf,
    recurrent: PathBuf,
    creatures: PathBuf,
    data: PathBuf,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("create temp root");
    let creature = root.path().join("creature.json");
    std::fs::write(&creature, creature_json(true)).expect("write creature");
    let recurrent = root.path().join("recurrent.json");
    std::fs::write(&recurrent, creature_json(false)).expect("write recurrent creature");
    let creatures = root.path().join("creatures");
    std::fs::create_dir_all(&creatures).expect("create creatures dir");
    for name in ["a.json", "b.json"] {
        std::fs::write(creatures.join(name), creature_json(true)).expect("write creature");
    }
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).expect("create data dir");
    let mut file = std::fs::File::create(data.join("0.bin")).expect("create data file");
    for v in [1.0_f32, 0.0, 0.0, 2.0, 1.0, 1.0] {
        file.write_all(&v.to_le_bytes()).expect("write f32");
    }
    Fixture {
        _root: root,
        creature,
        recurrent,
        creatures,
        data,
    }
}

fn run(args: &[&str], creature: &Path, data: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rust_scorer"))
        .args(args)
        .arg(creature)
        .arg(data)
        .output()
        .expect("spawn rust_scorer")
}

fn json_ok(out: &Output) -> serde_json::Value {
    assert!(
        out.status.success(),
        "rust_scorer failed with {:?}\nstderr:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("stdout is JSON")
}

fn stderr_err(out: &Output) -> String {
    assert!(
        !out.status.success(),
        "rust_scorer must exit non-zero; stdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn error_of(v: &serde_json::Value) -> f64 {
    v["error"].as_f64().expect("`error` field")
}

fn assert_close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-9, "got {got}, want {want}");
}

#[test]
fn weighted_mse_matches_hand_computed_value_and_differs_from_plain() {
    let f = fixture();
    let plain = json_ok(&run(&[], &f.creature, &f.data));
    assert_close(error_of(&plain), PLAIN_MSE);
    assert!(
        plain.get("outputWeights").is_none(),
        "no echo without weights"
    );

    let weighted = json_ok(&run(&["--output-weights", WEIGHTS], &f.creature, &f.data));
    assert_close(error_of(&weighted), WEIGHTED_MSE);
    assert_eq!(weighted["costName"], "MSE");
    assert_eq!(weighted["outputWeights"], serde_json::json!([2.0, 0.25]));
    assert!(
        weighted["score"].as_f64().unwrap() > plain["score"].as_f64().unwrap(),
        "the lower weighted error must score higher"
    );
}

#[test]
fn weighted_rmse_is_the_square_root_of_weighted_mse() {
    let f = fixture();
    let out = run(
        &["--cost", "RMSE", "--output-weights", WEIGHTS],
        &f.creature,
        &f.data,
    );
    let v = json_ok(&out);
    assert_close(error_of(&v), WEIGHTED_MSE.sqrt());
    assert_eq!(v["costName"], "RMSE");
}

#[test]
fn unit_weights_equal_plain_mse() {
    let f = fixture();
    let v = json_ok(&run(&["--output-weights", "1, 1"], &f.creature, &f.data));
    assert_close(error_of(&v), PLAIN_MSE);
}

#[test]
fn recurrent_per_record_path_honours_the_weights() {
    let f = fixture();
    let v = json_ok(&run(&["--output-weights", WEIGHTS], &f.recurrent, &f.data));
    assert_eq!(v["forwardOnly"], false);
    assert_close(error_of(&v), WEIGHTED_MSE);
}

#[test]
fn creature_stdin_path_honours_the_weights() {
    let f = fixture();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rust_scorer"))
        .args(["--output-weights", WEIGHTS, "--creature-stdin"])
        .arg(&f.data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rust_scorer");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(creature_json(true).as_bytes())
        .unwrap();
    let v = json_ok(&child.wait_with_output().unwrap());
    assert_close(error_of(&v), WEIGHTED_MSE);
}

/// Under `--gpu auto` (the default) and `--gpu off` the directory path scores
/// the weights on the CPU; the GPU kernels have no per-output weights.
#[test]
fn directory_mode_scores_weights_on_the_cpu() {
    let f = fixture();
    for gpu in ["auto", "off"] {
        let v = json_ok(&run(
            &["--gpu", gpu, "--output-weights", WEIGHTS],
            &f.creatures,
            &f.data,
        ));
        for key in ["a", "b"] {
            assert_close(error_of(&v[key]), WEIGHTED_MSE);
            assert_eq!(v[key]["gpuBackend"], "cpu-fallback", "--gpu {gpu}");
            assert_eq!(v[key]["outputWeights"], serde_json::json!([2.0, 0.25]));
        }
    }
}

/// `--gpu on` cannot honour weights, so it refuses before any scoring — on a
/// GPU host and a GPU-less host alike.
#[test]
fn gpu_on_refuses_output_weights() {
    let f = fixture();
    for path in [&f.creature, &f.creatures] {
        let err = stderr_err(&run(
            &["--gpu", "on", "--output-weights", WEIGHTS],
            path,
            &f.data,
        ));
        assert!(
            err.contains("GPU") && err.contains("output weights"),
            "stderr must name the GPU and the weights, got: {err}"
        );
    }
}

#[test]
fn a_weight_count_that_does_not_match_the_outputs_is_refused() {
    let f = fixture();
    for path in [&f.creature, &f.recurrent, &f.creatures] {
        let err = stderr_err(&run(&["--output-weights", "1"], path, &f.data));
        assert!(
            err.contains("1 output weights given for a creature with 2 outputs"),
            "{}: got {err}",
            path.display()
        );
    }
}

#[test]
fn output_weights_are_refused_with_a_cost_other_than_mse_or_rmse() {
    let f = fixture();
    let err = stderr_err(&run(
        &["--cost", "MAE", "--output-weights", WEIGHTS],
        &f.creature,
        &f.data,
    ));
    assert!(
        err.contains("MAE") && err.contains("MSE or RMSE"),
        "got: {err}"
    );
}

#[test]
fn weights_that_are_not_positive_finite_numbers_are_refused() {
    let f = fixture();
    for (weights, needle) in [
        ("1,0", "positive, finite"),
        ("1,inf", "positive, finite"),
        ("1,abc", "abc"),
        ("1,,2", "--output-weights"),
    ] {
        let err = stderr_err(&run(
            &[&format!("--output-weights={weights}")],
            &f.creature,
            &f.data,
        ));
        assert!(err.contains(needle), "{weights}: got {err}");
    }
}

/// The cohort evaluator has no per-output weights, so a weighted cohort run
/// falls back to the ordinary directory path, which honours them.
#[test]
fn cohort_falls_back_to_directory_mode_with_weights() {
    let f = fixture();
    let out = run(
        &["--cohort", "--output-weights", WEIGHTS],
        &f.creatures,
        &f.data,
    );
    let v = json_ok(&out);
    for key in ["a", "b"] {
        assert_close(error_of(&v[key]), WEIGHTED_MSE);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("[cohort] fallback to directory mode") && stderr.contains("output weights"),
        "got: {stderr}"
    );
}

/// The ensemble decomposition is plain MSE only; refuse rather than report
/// unweighted numbers.
#[test]
fn ensemble_refuses_output_weights() {
    let f = fixture();
    let err = stderr_err(&run(
        &["--ensemble", "mean", "--output-weights", WEIGHTS],
        &f.creatures,
        &f.data,
    ));
    assert!(
        err.contains("--ensemble") && err.contains("output weights"),
        "got: {err}"
    );
}

/// Racing drives the CPU directory sweep through the halving dispatch.
#[test]
fn race_stdio_honours_the_weights() {
    let f = fixture();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rust_scorer"))
        .args(["--gpu", "off", "--race-stdio", "--output-weights", WEIGHTS])
        .arg(&f.creatures)
        .arg(&f.data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rust_scorer");
    // One verdict per scored chunk; the two-record corpus is a single chunk.
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"verdict\":\"continue\"}\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    // Chunk events are one line each; the result map is pretty-printed after.
    let map: String = stdout
        .lines()
        .filter(|l| !l.starts_with("{\"racing\""))
        .collect::<Vec<_>>()
        .join("\n");
    let v: serde_json::Value = serde_json::from_str(&map).expect("result map JSON");
    for key in ["a", "b"] {
        assert_close(error_of(&v[key]), WEIGHTED_MSE);
    }
}
