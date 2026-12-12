//! Issue #690 — scorer-side evidence for the `neat-core` compaction migration.
//!
//! The scorer stays pure: it never compacts an input before scoring and never
//! changes identity or complexity accounting. These tests score an original and
//! its `neat_core::compact_creature` candidate through the real directory-mode
//! path (each creature alone in its own directory, so directory regrouping
//! cannot colour a comparison) and check:
//!
//! * a **Safe** candidate keeps its error (within
//!   [`SAFE_COMPACTION_REL_ERROR_TOLERANCE`]) and never raises structural cost;
//! * a no-op candidate scores bit-identically;
//! * the CLI reports the **original's** counts, i.e. it did not compact;
//! * the native API and the WASM-exported JSON ABI
//!   (`compact_creature_json`) yield the same candidate, which scores
//!   bit-identically;
//! * an **Aggressive** candidate is scored exactly as given.

use std::path::Path;
use std::process::Command;

use neat_core::compact_creature_json::compact_creature_json;
use neat_core::creature::{CreatureExport, parse_creature_json};
use neat_core::{CompactMode, CompactOptions, CompactOutcome, CompactReport, compact_creature};
use rust_scorer::cohort_fixture::{LayeredShape, corpus, to_le_bytes};
use rust_scorer::compaction_parity::{
    CompactionCase, SAFE_COMPACTION_REL_ERROR_TOLERANCE, aggressive_case, compactable_layered,
    compare_pair, small_cases, within_safe_tolerance,
};
use rust_scorer::cost::CostKind;
use rust_scorer::gpu::GpuBackendLabel;
use rust_scorer::multi_score::score_from_creature_dir_sampled;
use rust_scorer::sampling::SampleSpec;
use rust_scorer::scoring::{
    ScoreResult, complexity_penalty, compute_score_components, value_penalty,
};

const RECORDS: usize = 400;

fn parse(json: &str) -> CreatureExport {
    parse_creature_json(json).expect("fixture parses")
}

fn write_corpus(dir: &Path, c: &CreatureExport) {
    let recs = corpus(c.input, c.output, RECORDS, 690);
    std::fs::write(dir.join("part-00.bin"), to_le_bytes(&recs)).expect("write corpus");
}

/// Score `creature` alone in its own directory through directory mode.
fn score_alone(creature: &CreatureExport) -> ScoreResult {
    let root = tempfile::tempdir().expect("tempdir");
    let creatures = root.path().join("creatures");
    let data = root.path().join("data");
    std::fs::create_dir_all(&creatures).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(
        creatures.join("c.json"),
        serde_json::to_string(creature).expect("serialise creature"),
    )
    .unwrap();
    write_corpus(&data, creature);
    let mut results = score_from_creature_dir_sampled(
        &creatures,
        &data,
        GpuBackendLabel::CpuFallback,
        CostKind::Mse.into(),
        &SampleSpec::full(),
    )
    .expect("directory scoring");
    assert_eq!(results.len(), 1);
    results.remove("c").expect("result keyed by file stem")
}

fn safe(creature: &CreatureExport) -> CompactReport {
    compact_creature(creature, &CompactOptions::default()).expect("safe compaction")
}

fn all_cases() -> Vec<CompactionCase> {
    let mut cases = small_cases();
    for seed in [690_u64, 691] {
        cases.push(CompactionCase {
            name: "compactable_layered",
            creature: compactable_layered(&LayeredShape::small(seed), seed).to_json(),
            expect_changed: true,
            expect_rule: Some("complementBypass"),
        });
    }
    cases
}

#[test]
fn safe_candidates_keep_error_and_never_raise_structural_cost() {
    for case in all_cases() {
        let original = parse(&case.creature);
        let report = safe(&original);
        let expected = if case.expect_changed {
            CompactOutcome::Changed
        } else {
            CompactOutcome::NoOp
        };
        assert_eq!(report.outcome, expected, "{}", case.name);
        let o = score_alone(&original);
        let c = score_alone(&report.creature);
        let cmp = compare_pair(&original, &o, &report.creature, &c)
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        eprintln!(
            "{}: relErrorDelta {:e}, scoreDelta {:e}, structural {} -> {}",
            case.name,
            cmp.error_rel_delta,
            cmp.score_delta,
            cmp.original.structural_cost,
            cmp.candidate.structural_cost
        );
        assert!(
            within_safe_tolerance(&cmp),
            "{}: relative error delta {:e} exceeds {:e}",
            case.name,
            cmp.error_rel_delta,
            SAFE_COMPACTION_REL_ERROR_TOLERANCE
        );
        assert!(c.hidden_neurons <= o.hidden_neurons, "{}", case.name);
        assert!(c.synapse_count <= o.synapse_count, "{}", case.name);
        if case.expect_rule == Some("simplifyLargeWeights") {
            // A rescale rewrites magnitudes, not structure: the counts are
            // unchanged and the magnitude penalty is what falls.
            assert_eq!(cmp.structural_cost_delta, 0.0, "{}", case.name);
            assert!(cmp.mean_value_penalty_delta < 0.0, "{}", case.name);
        } else if case.expect_changed {
            assert!(
                c.hidden_neurons < o.hidden_neurons || c.synapse_count < o.synapse_count,
                "{}: a Changed candidate must be strictly smaller",
                case.name
            );
            assert!(cmp.structural_cost_delta < 0.0, "{}", case.name);
        }
    }
}

/// The magnitude penalty is real on both sides: the fixtures carry `|v| > 1`,
/// compaction changes it for at least one candidate, and the scorer charged
/// exactly the structural and magnitude cost of the candidate it was given.
#[test]
fn magnitude_penalty_is_accounted_on_both_sides() {
    // Literal anchor: the penalty is zero up to 1 and positive above it.
    assert_eq!(value_penalty(1.0).unwrap(), 0.0);
    assert!(value_penalty(2.5).unwrap() > 0.0);

    let mut with_penalty = 0;
    let mut changed_penalty = 0;
    let mut rules_seen = Vec::new();
    for case in all_cases().into_iter().filter(|c| c.expect_changed) {
        let original = parse(&case.creature);
        let report = safe(&original);
        let o = score_alone(&original);
        let c = score_alone(&report.creature);
        let cmp = compare_pair(&original, &o, &report.creature, &c)
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        eprintln!(
            "{}: meanValuePenalty {} -> {}",
            case.name, cmp.original.mean_value_penalty, cmp.candidate.mean_value_penalty
        );
        if cmp.original.mean_value_penalty > 0.0 {
            with_penalty += 1;
        }
        if cmp.mean_value_penalty_delta != 0.0 {
            changed_penalty += 1;
            rules_seen.push(case.expect_rule.unwrap());
            let growth = cmp.growth_cost.expect("a non-empty creature has a penalty");
            let want = growth
                * (complexity_penalty(&compute_score_components(&report.creature).unwrap(), 1.0)
                    .unwrap()
                    - complexity_penalty(&compute_score_components(&original).unwrap(), 1.0)
                        .unwrap());
            let got = c.complexity_penalty - o.complexity_penalty;
            assert!(
                (got - want).abs() <= 1e-9 * want.abs().max(got.abs()).max(1e-300),
                "{}: complexity penalty moved by {got:e}, expected {want:e}",
                case.name
            );
            assert_ne!(got, 0.0, "{}", case.name);
        }
    }
    assert!(with_penalty >= 1, "no Changed case carries |v| > 1");
    assert!(changed_penalty >= 1, "no Changed case changes the penalty");
    assert!(
        rules_seen.contains(&"simplifyLargeWeights"),
        "the rescale rule must move the penalty: {rules_seen:?}"
    );
    assert!(rules_seen.contains(&"constantFold"), "{rules_seen:?}");
}

#[test]
fn noop_candidate_scores_bit_identically() {
    let case = small_cases()
        .into_iter()
        .find(|c| !c.expect_changed)
        .expect("an already-compact case");
    let original = parse(&case.creature);
    let report = safe(&original);
    assert_eq!(report.outcome, CompactOutcome::NoOp);
    assert_eq!(report.creature, original);
    let o = score_alone(&original);
    let c = score_alone(&report.creature);
    assert_eq!(o.error.to_bits(), c.error.to_bits());
    assert_eq!(o.score.to_bits(), c.score.to_bits());
    let cmp = compare_pair(&original, &o, &report.creature, &c).unwrap();
    assert_eq!(cmp.error_delta, 0.0);
    assert_eq!(cmp.structural_cost_delta, 0.0);
}

#[test]
fn scoring_never_compacts_its_input() {
    // The layered fixture has dead neurons, zero weights and a COMPLEMENT relay,
    // so original and candidate counts differ and the check discriminates.
    let json = compactable_layered(&LayeredShape::small(690), 690).to_json();
    let original = parse(&json);
    let candidate = safe(&original).creature;
    let want = compute_score_components(&original).unwrap();
    let compact = compute_score_components(&candidate).unwrap();
    assert_ne!(
        (want.hidden_neuron_count, want.synapse_count),
        (compact.hidden_neuron_count, compact.synapse_count),
        "fixture must be discriminating"
    );

    let root = tempfile::tempdir().unwrap();
    let creature_path = root.path().join("creature.json");
    std::fs::write(&creature_path, &json).unwrap();
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    write_corpus(&data, &original);

    let out = Command::new(env!("CARGO_BIN_EXE_rust_scorer"))
        .arg(&creature_path)
        .arg(&data)
        .output()
        .expect("run rust_scorer");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("scorer prints JSON");
    assert_eq!(
        v["hiddenNeurons"].as_u64().unwrap() as usize,
        want.hidden_neuron_count
    );
    assert_eq!(
        v["synapseCount"].as_u64().unwrap() as usize,
        want.synapse_count
    );
    assert_ne!(
        v["synapseCount"].as_u64().unwrap() as usize,
        compact.synapse_count
    );
}

fn abi_request(creature: &CreatureExport, mode: &str, threshold: f64) -> String {
    let mut req = serde_json::json!({
        "creature": serde_json::to_value(creature).unwrap(),
        "mode": mode,
    });
    if mode == "aggressive" {
        req["weightThreshold"] = serde_json::json!(threshold);
    }
    req.to_string()
}

fn outcome_name(o: CompactOutcome) -> &'static str {
    match o {
        CompactOutcome::Changed => "changed",
        CompactOutcome::NoOp => "noOp",
    }
}

#[test]
fn native_and_wasm_abi_candidates_are_identical_and_score_identically() {
    const THRESHOLD: f64 = 0.05;
    let mut aggressive_ran = 0;
    for case in all_cases().into_iter().chain([aggressive_case()]) {
        let original = parse(&case.creature);
        for mode in ["safe", "aggressive"] {
            let native_mode = if mode == "safe" {
                CompactMode::Safe
            } else {
                CompactMode::Aggressive {
                    weight_threshold: THRESHOLD,
                    frozen_synapses: Vec::new(),
                }
            };
            let native = compact_creature(
                &original,
                &CompactOptions {
                    mode: native_mode,
                    feedback_loop: false,
                },
            )
            .expect("native compaction");
            let response: serde_json::Value = serde_json::from_str(&compact_creature_json(
                &abi_request(&original, mode, THRESHOLD),
            ))
            .expect("ABI answers JSON");
            let label = format!("{} / {mode}", case.name);
            assert_eq!(response["ok"], true, "{label}: {response}");
            assert_eq!(response["outcome"], outcome_name(native.outcome), "{label}");
            let abi_creature: CreatureExport =
                serde_json::from_value(response["creature"].clone()).expect("ABI creature");
            assert_eq!(abi_creature, native.creature, "{label}");
            let abi_rules: Vec<&str> = response["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["rule"].as_str().unwrap())
                .collect();
            let native_rules: Vec<&str> = native.steps.iter().map(|s| s.rule.name()).collect();
            assert_eq!(abi_rules, native_rules, "{label}");
            if mode == "aggressive" && native_rules.contains(&"aggressivePrune") {
                aggressive_ran += 1;
            }

            let a = score_alone(&native.creature);
            let b = score_alone(&abi_creature);
            assert_eq!(a.error.to_bits(), b.error.to_bits(), "{label}");
            assert_eq!(a.score.to_bits(), b.score.to_bits(), "{label}");
            assert_eq!(a.synapse_count, b.synapse_count, "{label}");
        }
    }
    assert!(
        aggressive_ran > 0,
        "at least one aggressive pass must really prune"
    );
}

#[test]
fn aggressive_candidates_are_scored_as_given() {
    let case = aggressive_case();
    let original = parse(&case.creature);
    let report = compact_creature(
        &original,
        &CompactOptions {
            mode: CompactMode::Aggressive {
                weight_threshold: 1e-3,
                frozen_synapses: Vec::new(),
            },
            feedback_loop: false,
        },
    )
    .expect("aggressive compaction");
    assert_eq!(report.outcome, CompactOutcome::Changed);
    let rules: Vec<&str> = report.steps.iter().map(|s| s.rule.name()).collect();
    assert!(rules.contains(&"aggressivePrune"), "{rules:?}");

    let safe_only = safe(&original);
    assert!(report.creature.synapses.len() < safe_only.creature.synapses.len());

    let o = score_alone(&original);
    let c = score_alone(&report.creature);
    let cmp = compare_pair(&original, &o, &report.creature, &c).expect("accounting matches");
    assert_eq!(c.synapse_count, report.creature.synapses.len());
    assert!(cmp.candidate.synapse_count < cmp.original.synapse_count);
    assert!(
        cmp.error_rel_delta > SAFE_COMPACTION_REL_ERROR_TOLERANCE * 100.0,
        "the pruned weight must visibly move the error, got {:e}",
        cmp.error_rel_delta
    );
    // The safe candidate of the same creature does not.
    let s = score_alone(&safe_only.creature);
    let safe_cmp = compare_pair(&original, &o, &safe_only.creature, &s).unwrap();
    assert!(within_safe_tolerance(&safe_cmp));
}
