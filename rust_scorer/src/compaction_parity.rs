//! Original-versus-compact candidate scoring evidence — Issue #690.
//!
//! `neat-core` owns the one canonical compaction API (`compact_creature`) and
//! its JSON ABI. The scorer owns **none** of it: it stays a pure scorer, never
//! compacts an input before scoring, and never changes how identity or
//! complexity is accounted for. This module is the single owner of the two
//! things the scorer-side evidence needs, so the integration test and the
//! `compaction_bench` binary cannot drift apart:
//!
//! * the **fixtures** — small hand-built creatures that each trigger one core
//!   rule, and [`compactable_layered`], which injects compactable structure
//!   into a [`layered_creature`] at any scale; and
//! * the **comparison rule** — [`compare_pair`] puts an original and its
//!   candidate side by side (error, score, magnitude penalty, structural
//!   cost), verifies the scorer's accounting for each, and
//!   [`within_safe_tolerance`] applies the one bar a *Safe* candidate must meet.
//!
//! Nothing here implements a compaction rule; the fixtures only build input and
//! the callers invoke `neat_core::compact_creature` themselves.

use neat_core::creature::CreatureExport;
use serde::Serialize;

use crate::cohort_fixture::{
    CreatureSpec, LayeredShape, NeuronSpec, SplitMix64, SynapseSpec, layered_creature,
};
use crate::fixture_json::dense_mlp_creature_json;
use crate::scoring::{ScoreResult, complexity_penalty, compute_score_components};

/// Largest relative change in `error` a **Safe** candidate may show against
/// its original.
///
/// Safe compaction is exact in real arithmetic, but it folds weights in `f64`
/// while the forward pass sums in `f32`, so a candidate can differ by rounding.
/// The change is measured as `|candidate - original| / max(|original|,
/// ERROR_DENOMINATOR_FLOOR)`; the floor stops an original error that is itself
/// rounding noise (near zero) from turning a negligible absolute change into a
/// huge relative one.
pub const SAFE_COMPACTION_REL_ERROR_TOLERANCE: f64 = 1e-6;

/// Smallest original error the relative delta divides by (see
/// [`SAFE_COMPACTION_REL_ERROR_TOLERANCE`]). Below `1e-9` an `f32`-accumulated
/// mean squared error is rounding noise.
pub const ERROR_DENOMINATOR_FLOOR: f64 = 1e-9;

/// Relative agreement required between the growth costs recovered from the two
/// results' `complexityPenalty`.
const GROWTH_COST_REL_TOLERANCE: f64 = 1e-12;

/// One fixture creature for the compaction parity checks.
#[derive(Debug, Clone)]
pub struct CompactionCase {
    /// Stable name, also the file stem in the bench.
    pub name: &'static str,
    /// The creature in wire JSON.
    pub creature: String,
    /// Whether a Safe `compact_creature` call is expected to change it.
    pub expect_changed: bool,
    /// The `CompactRule::name()` the Safe pass is expected to record first
    /// (`None` for an already-compact creature).
    pub expect_rule: Option<&'static str>,
}

fn hidden(uuid: &str, bias: f64, squash: &str) -> NeuronSpec {
    NeuronSpec {
        uuid: uuid.to_string(),
        kind: "hidden",
        bias,
        squash: squash.to_string(),
    }
}

fn output(uuid: &str) -> NeuronSpec {
    NeuronSpec {
        uuid: uuid.to_string(),
        kind: "output",
        bias: 0.0,
        squash: "IDENTITY".to_string(),
    }
}

fn constant(uuid: &str, value: f64) -> NeuronSpec {
    NeuronSpec {
        uuid: uuid.to_string(),
        kind: "constant",
        bias: value,
        squash: String::new(),
    }
}

fn edge(from: &str, to: &str, weight: f64) -> SynapseSpec {
    SynapseSpec {
        from: from.to_string(),
        to: to.to_string(),
        weight,
        role: None,
    }
}

fn spec(inputs: usize, neurons: Vec<NeuronSpec>, synapses: Vec<SynapseSpec>) -> CreatureSpec {
    CreatureSpec {
        inputs,
        outputs: 1,
        neurons,
        synapses,
    }
}

/// A hidden COMPLEMENT relay between a hidden neuron and the output.
fn complement_relay() -> CreatureSpec {
    spec(
        2,
        vec![
            hidden("h0", 1.5, "TANH"),
            hidden("comp", 0.2, "COMPLEMENT"),
            output("output-0"),
        ],
        vec![
            edge("input-0", "h0", 2.5),
            edge("input-1", "h0", -0.3),
            edge("h0", "comp", 0.8),
            edge("comp", "output-0", 3.0),
        ],
    )
}

/// A hidden IDENTITY relay (one in, one out) between an IDENTITY neuron and a
/// summing consumer.
fn identity_relay() -> CreatureSpec {
    spec(
        2,
        vec![
            hidden("src", 0.0, "IDENTITY"),
            hidden("relay", 0.05, "IDENTITY"),
            hidden("sink", 0.1, "TANH"),
            output("output-0"),
        ],
        vec![
            edge("input-0", "src", 0.7),
            edge("input-1", "src", -0.4),
            edge("src", "relay", 4.0),
            edge("relay", "sink", 2.5),
            edge("input-1", "sink", 0.3),
            edge("sink", "output-0", 0.6),
        ],
    )
}

/// An exact-zero-weight synapse into a non-aggregate hidden neuron.
fn zero_weight() -> CreatureSpec {
    spec(
        2,
        vec![hidden("h0", 0.1, "TANH"), output("output-0")],
        vec![
            edge("input-0", "h0", 0.5),
            edge("input-1", "h0", 0.0),
            edge("h0", "output-0", 6.0),
        ],
    )
}

/// A hidden neuron with no path to any output.
fn dead_hidden() -> CreatureSpec {
    spec(
        2,
        vec![
            hidden("h0", 0.1, "TANH"),
            hidden("dead", 8.0, "LOGISTIC"),
            output("output-0"),
        ],
        vec![
            edge("input-0", "h0", 0.5),
            edge("input-1", "dead", 25.0),
            edge("h0", "output-0", 0.9),
        ],
    )
}

/// A constant neuron feeding a hidden neuron that also reads an input.
fn constant_into_hidden() -> CreatureSpec {
    spec(
        2,
        vec![
            constant("k", 3.0),
            hidden("h0", 0.1, "TANH"),
            output("output-0"),
        ],
        vec![
            edge("k", "h0", 2.5),
            edge("input-0", "h0", 0.4),
            edge("input-1", "h0", -0.6),
            edge("h0", "output-0", 0.9),
        ],
    )
}

/// A hidden IDENTITY neuron whose inbound weights are huge and whose outbound
/// weight is tiny (a factor of `4e6` apart, past the rule's `1000` trigger):
/// the scale-homogeneous rescale leaves the function unchanged but moves both
/// magnitudes towards each other, so the magnitude penalty falls while the
/// structure does not change. Two inputs feed it so it is not an identity
/// relay, and it is the only compactable thing in the creature.
fn large_weights() -> CreatureSpec {
    spec(
        2,
        vec![
            hidden("amp", 1500.0, "IDENTITY"),
            hidden("h0", 0.1, "TANH"),
            output("output-0"),
        ],
        vec![
            edge("input-0", "amp", 2000.0),
            edge("input-1", "amp", -1500.0),
            edge("amp", "output-0", 0.0005),
            edge("input-0", "h0", 0.5),
            edge("input-1", "h0", -0.4),
            edge("h0", "output-0", 0.9),
        ],
    )
}

/// The Safe-changing fixture the Aggressive checks build on: a dead hidden
/// neuron (so the safe pass changes something and Aggressive runs) plus a
/// small but non-zero weight (`9e-4`, below the default `1e-3` threshold) on
/// an edge that carries real signal, so removing it visibly moves the error.
#[must_use]
pub fn aggressive_case() -> CompactionCase {
    let c = spec(
        2,
        vec![
            hidden("h0", 0.1, "TANH"),
            hidden("dead", 0.0, "LOGISTIC"),
            output("output-0"),
        ],
        vec![
            edge("input-0", "h0", 0.02),
            edge("input-1", "h0", 0.0009),
            edge("input-1", "dead", 0.7),
            edge("h0", "output-0", 40.0),
        ],
    );
    CompactionCase {
        name: "aggressive_small_weight",
        creature: c.to_json(),
        expect_changed: true,
        expect_rule: Some("cleanup"),
    }
}

/// The hand-built fixtures: one per core rule, plus an already-compact MLP.
#[must_use]
pub fn small_cases() -> Vec<CompactionCase> {
    let case = |name, rule, c: CreatureSpec| CompactionCase {
        name,
        creature: c.to_json(),
        expect_changed: true,
        expect_rule: Some(rule),
    };
    vec![
        case("complement_relay", "complementBypass", complement_relay()),
        case("identity_relay", "identityChainFold", identity_relay()),
        case("zero_weight", "zeroWeightPrune", zero_weight()),
        case("dead_hidden", "cleanup", dead_hidden()),
        case(
            "constant_into_hidden",
            "constantFold",
            constant_into_hidden(),
        ),
        case("large_weights", "simplifyLargeWeights", large_weights()),
        CompactionCase {
            name: "already_compact_mlp",
            creature: dense_mlp_creature_json(3, 1, 4, "TANH"),
            expect_changed: false,
            expect_rule: None,
        },
    ]
}

/// Dead hidden neurons injected by [`compactable_layered`].
pub const INJECTED_DEAD_HIDDEN: usize = 4;
/// Exact-zero-weight synapses injected by [`compactable_layered`].
pub const INJECTED_ZERO_WEIGHT: usize = 6;
/// COMPLEMENT relays injected by [`compactable_layered`]. One Safe call
/// bypasses at most one, so the rest survive compaction by design.
pub const INJECTED_COMPLEMENT: usize = 2;

/// Squashes safe to aim an injected zero-weight edge at: scalar, non-aggregate.
const SCALAR_SQUASHES: [&str; 6] = ["TANH", "LOGISTIC", "RELU", "IDENTITY", "GELU", "SINE"];

/// [`layered_creature`] plus a modest, deterministic amount of compactable
/// structure, so a Safe pass has something to remove at any scale:
///
/// * [`INJECTED_DEAD_HIDDEN`] hidden neurons fed from inputs with no outbound
///   edge (cleanup), each inbound weight drawn from `[-3, 3]`;
/// * [`INJECTED_ZERO_WEIGHT`] exact-zero-weight edges from inputs into
///   scalar-squash layer-0 neurons (zero-weight prune);
/// * [`INJECTED_COMPLEMENT`] COMPLEMENT relays, each fed by a layer-0 neuron
///   and feeding a scalar-squash layer-1 neuron, listed between the layers so
///   evaluation order stays forward (complement bypass); the out-edge weight is
///   drawn from `[0.1, 2.5]`, so most exceed `1`.
///
/// Both ranges reach past `|w| = 1` on purpose: the scorer charges a magnitude
/// penalty above that, so the injected structure gives the layered creatures a
/// non-zero `meanValuePenalty` that compaction then changes.
///
/// The base creature's three unused constants are left alone — cleanup removes
/// them too, which is why even the plain base is usually `Changed`.
#[must_use]
pub fn compactable_layered(shape: &LayeredShape, seed: u64) -> CreatureSpec {
    assert!(
        shape.layers.len() >= 2,
        "compactable_layered needs at least two hidden layers"
    );
    let mut rng = SplitMix64::new(seed);
    let mut out = layered_creature(shape);
    let layer0 = shape.layers[0].0;
    let layer1 = shape.layers[1].0;
    let scalar = |out: &CreatureSpec, uuid: &str| {
        out.neurons
            .iter()
            .find(|n| n.uuid == uuid)
            .is_some_and(|n| SCALAR_SQUASHES.contains(&n.squash.as_str()))
    };

    // Complement relays go in just before the first layer-1 neuron.
    let at = out
        .neurons
        .iter()
        .position(|n| n.uuid == "h1-0")
        .expect("layer 1 exists");
    let mut relays = Vec::new();
    let mut tries = 0;
    while relays.len() < INJECTED_COMPLEMENT {
        tries += 1;
        assert!(tries < 10_000, "no scalar layer-1 neuron to feed");
        let src = format!("h0-{}", rng.index(layer0));
        let dst = format!("h1-{}", rng.index(layer1));
        if !scalar(&out, &dst) {
            continue;
        }
        let uuid = format!("inject-comp-{}", relays.len());
        out.synapses.push(edge(&src, &uuid, rng.range(-0.8, 0.8)));
        out.synapses.push(edge(&uuid, &dst, rng.range(0.1, 2.5)));
        relays.push(NeuronSpec {
            uuid,
            kind: "hidden",
            bias: rng.range(-0.2, 0.2),
            squash: "COMPLEMENT".to_string(),
        });
    }
    for (k, relay) in relays.into_iter().enumerate() {
        out.neurons.insert(at + k, relay);
    }

    // Dead hidden neurons: listed after the constants, fed by inputs only.
    for d in 0..INJECTED_DEAD_HIDDEN {
        let uuid = format!("inject-dead-{d}");
        let feature = rng.index(shape.inputs);
        out.neurons.insert(3 + d, hidden(&uuid, 0.0, "TANH"));
        out.synapses.push(edge(
            &format!("input-{feature}"),
            &uuid,
            rng.range(-3.0, 3.0),
        ));
    }

    // Exact-zero-weight edges into scalar layer-0 neurons, never duplicating
    // an existing (from, to) pair.
    let mut zeros = 0;
    let mut tries = 0;
    while zeros < INJECTED_ZERO_WEIGHT {
        tries += 1;
        assert!(tries < 100_000, "no scalar layer-0 neuron to target");
        let dst = format!("h0-{}", rng.index(layer0));
        if !scalar(&out, &dst) {
            continue;
        }
        let src = format!("input-{}", rng.index(shape.inputs));
        if out.synapses.iter().any(|s| s.from == src && s.to == dst) {
            continue;
        }
        out.synapses.push(edge(&src, &dst, 0.0));
        zeros += 1;
    }
    out
}

/// What the scorer reported, and what it cost, for one side of a pair.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SideSummary {
    /// Mean cost over the corpus.
    pub error: f64,
    /// Final fitness score.
    pub score: f64,
    /// Complexity penalty the scorer subtracted (at its own growth cost).
    pub complexity_penalty: f64,
    /// Hidden (and constant) neuron count.
    pub hidden_neurons: usize,
    /// Synapse count.
    pub synapse_count: usize,
    /// Mean magnitude penalty over every weight and bias.
    pub mean_value_penalty: f64,
    /// Structural cost at unit growth cost: `hidden + synapses / 10`.
    pub structural_cost: f64,
}

/// An original and its candidate, side by side.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairComparison {
    /// The creature as given.
    pub original: SideSummary,
    /// The compaction candidate.
    pub candidate: SideSummary,
    /// The growth cost both results were scored at, recovered from
    /// `complexityPenalty`; `None` when a side's unit penalty is zero.
    pub growth_cost: Option<f64>,
    /// `candidate.error - original.error`.
    pub error_delta: f64,
    /// `|error_delta|`.
    pub error_delta_abs: f64,
    /// `|error_delta| / max(|original.error|, ERROR_DENOMINATOR_FLOOR)`.
    pub error_rel_delta: f64,
    /// `candidate.score - original.score`.
    pub score_delta: f64,
    /// `candidate.structural_cost - original.structural_cost`.
    pub structural_cost_delta: f64,
    /// `candidate.mean_value_penalty - original.mean_value_penalty`.
    pub mean_value_penalty_delta: f64,
}

fn side(
    which: &str,
    creature: &CreatureExport,
    result: &ScoreResult,
) -> Result<(SideSummary, Option<f64>), String> {
    let components = compute_score_components(creature)
        .map_err(|e| format!("{which}: cannot compute score components: {e}"))?;
    if result.hidden_neurons != components.hidden_neuron_count {
        return Err(format!(
            "{which}: hiddenNeurons {} does not match the scored creature's {}",
            result.hidden_neurons, components.hidden_neuron_count
        ));
    }
    if result.synapse_count != components.synapse_count {
        return Err(format!(
            "{which}: synapseCount {} does not match the scored creature's {}",
            result.synapse_count, components.synapse_count
        ));
    }
    let unit = complexity_penalty(&components, 1.0)
        .map_err(|e| format!("{which}: cannot compute unit complexity penalty: {e}"))?;
    let growth = (unit > 0.0).then(|| result.complexity_penalty / unit);
    let summary = SideSummary {
        error: result.error,
        score: result.score,
        complexity_penalty: result.complexity_penalty,
        hidden_neurons: components.hidden_neuron_count,
        synapse_count: components.synapse_count,
        mean_value_penalty: components.mean_value_penalty,
        structural_cost: components.hidden_neuron_count as f64
            + components.synapse_count as f64 / 10.0,
    };
    Ok((summary, growth))
}

/// Compare an original and its candidate, refusing a pair whose accounting is
/// inconsistent.
///
/// Each [`ScoreResult`] must report the hidden-neuron and synapse counts of the
/// creature that was actually scored, and both must have been scored at the
/// same growth cost (`complexityPenalty / complexity_penalty(components, 1.0)`
/// agreeing to a relative `1e-12`). The `Err` names the offending field.
pub fn compare_pair(
    original_creature: &CreatureExport,
    original: &ScoreResult,
    candidate_creature: &CreatureExport,
    candidate: &ScoreResult,
) -> Result<PairComparison, String> {
    let (o, og) = side("original", original_creature, original)?;
    let (c, cg) = side("candidate", candidate_creature, candidate)?;
    if let (Some(a), Some(b)) = (og, cg)
        && (a - b).abs() > GROWTH_COST_REL_TOLERANCE * a.abs().max(b.abs())
    {
        return Err(format!(
            "complexityPenalty: growth cost {a} (original) differs from {b} (candidate)"
        ));
    }
    let error_delta = c.error - o.error;
    Ok(PairComparison {
        growth_cost: og.or(cg),
        error_delta,
        error_delta_abs: error_delta.abs(),
        error_rel_delta: error_delta.abs() / o.error.abs().max(ERROR_DENOMINATOR_FLOOR),
        score_delta: c.score - o.score,
        structural_cost_delta: c.structural_cost - o.structural_cost,
        mean_value_penalty_delta: c.mean_value_penalty - o.mean_value_penalty,
        original: o,
        candidate: c,
    })
}

/// Whether a **Safe** candidate's error stayed within
/// [`SAFE_COMPACTION_REL_ERROR_TOLERANCE`] of its original.
#[must_use]
pub fn within_safe_tolerance(comparison: &PairComparison) -> bool {
    comparison.error_rel_delta <= SAFE_COMPACTION_REL_ERROR_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::GpuBackendLabel;
    use neat_core::creature::parse_creature_json;

    const GROWTH: f64 = 1e-7;

    fn creature(case: &CompactionCase) -> CreatureExport {
        parse_creature_json(&case.creature).expect("fixture parses")
    }

    /// A result as the scorer would report it for `c` at `growth`.
    fn result_for(c: &CreatureExport, error: f64, growth: f64) -> ScoreResult {
        let comps = compute_score_components(c).unwrap();
        let penalty = complexity_penalty(&comps, growth).unwrap();
        ScoreResult {
            score: 1.0 - error - penalty,
            error,
            complexity_penalty: penalty,
            record_count: 10,
            hidden_neurons: comps.hidden_neuron_count,
            synapse_count: comps.synapse_count,
            forward_only: true,
            training_read_backend: "test".to_string(),
            gpu_backend: GpuBackendLabel::CpuFallback,
            read_buf_len: None,
            activation_threads: None,
            file_read_workers: None,
            parallel_activation_batches: None,
            max_activation_batch_records: None,
            time_taken_secs: 0.0,
            compile_time_secs: None,
            cost_name: "MSE".to_string(),
            gpu_kernel: None,
            gpu_inflight_chunks: None,
            gpu_dispatch_count: None,
            sample_rate: None,
            output_weights: None,
            perturbation: None,
        }
    }

    #[test]
    fn identical_pair_has_zero_deltas() {
        let c = creature(&small_cases()[0]);
        let r = result_for(&c, 0.25, GROWTH);
        let r2 = result_for(&c, 0.25, GROWTH);
        let cmp = compare_pair(&c, &r, &c, &r2).unwrap();
        assert_eq!(cmp.error_delta, 0.0);
        assert_eq!(cmp.score_delta, 0.0);
        assert_eq!(cmp.structural_cost_delta, 0.0);
        assert_eq!(cmp.mean_value_penalty_delta, 0.0);
        assert!(within_safe_tolerance(&cmp));
        let g = cmp.growth_cost.expect("non-empty creature has a penalty");
        assert!((g - GROWTH).abs() < 1e-18, "growth cost {g}");
        // hidden = 2 (h0 + comp), 4 synapses.
        assert_eq!(cmp.original.hidden_neurons, 2);
        assert_eq!(cmp.original.synapse_count, 4);
        assert!((cmp.original.structural_cost - 2.4).abs() < 1e-12);
    }

    #[test]
    fn mismatched_counts_are_refused_naming_the_field() {
        let c = creature(&small_cases()[0]);
        let mut r = result_for(&c, 0.25, GROWTH);
        r.synapse_count += 1;
        let err = compare_pair(&c, &r, &c, &result_for(&c, 0.25, GROWTH)).unwrap_err();
        assert!(err.starts_with("original: synapseCount 5"), "{err}");

        let mut r = result_for(&c, 0.25, GROWTH);
        r.hidden_neurons = 0;
        let err = compare_pair(&c, &result_for(&c, 0.25, GROWTH), &c, &r).unwrap_err();
        assert!(err.starts_with("candidate: hiddenNeurons 0"), "{err}");
    }

    #[test]
    fn different_growth_costs_are_refused_naming_complexity_penalty() {
        let c = creature(&small_cases()[0]);
        let a = result_for(&c, 0.25, GROWTH);
        let b = result_for(&c, 0.25, GROWTH * 2.0);
        let err = compare_pair(&c, &a, &c, &b).unwrap_err();
        assert!(err.starts_with("complexityPenalty:"), "{err}");
    }

    #[test]
    fn tolerance_is_relative_with_a_floor() {
        let c = creature(&small_cases()[0]);
        let a = result_for(&c, 0.25, GROWTH);
        let near = result_for(&c, 0.25 * (1.0 + 5e-7), GROWTH);
        assert!(within_safe_tolerance(
            &compare_pair(&c, &a, &c, &near).unwrap()
        ));
        let far = result_for(&c, 0.25 * (1.0 + 5e-6), GROWTH);
        assert!(!within_safe_tolerance(
            &compare_pair(&c, &a, &c, &far).unwrap()
        ));
        // Original error is noise: the floor, not the error, is the divisor.
        let zero = result_for(&c, 0.0, GROWTH);
        let tiny = result_for(&c, 1e-16, GROWTH);
        let cmp = compare_pair(&c, &zero, &c, &tiny).unwrap();
        assert!((cmp.error_rel_delta - 1e-16 / ERROR_DENOMINATOR_FLOOR).abs() < 1e-22);
        assert!(within_safe_tolerance(&cmp));
    }

    #[test]
    fn every_changed_small_case_really_changes_and_the_mlp_does_not() {
        use neat_core::{CompactOptions, CompactOutcome, compact_creature};
        for case in small_cases() {
            let c = creature(&case);
            let report = compact_creature(&c, &CompactOptions::default()).unwrap();
            let expect = if case.expect_changed {
                CompactOutcome::Changed
            } else {
                CompactOutcome::NoOp
            };
            assert_eq!(report.outcome, expect, "{}", case.name);
            assert_eq!(
                report.steps.first().map(|s| s.rule.name()),
                case.expect_rule,
                "{}",
                case.name
            );
            if case.expect_changed && case.expect_rule != Some("simplifyLargeWeights") {
                let smaller = report.creature.neurons.len() < c.neurons.len()
                    || report.creature.synapses.len() < c.synapses.len();
                assert!(smaller, "{} did not shrink", case.name);
            }
        }
    }

    #[test]
    fn compactable_layered_is_deterministic_and_adds_the_documented_structure() {
        let shape = LayeredShape::small(7);
        let base = layered_creature(&shape);
        let a = compactable_layered(&shape, 7);
        assert_eq!(a, compactable_layered(&shape, 7));
        assert_ne!(a, compactable_layered(&shape, 8));
        assert_eq!(
            a.neuron_count(),
            base.neuron_count() + INJECTED_DEAD_HIDDEN + INJECTED_COMPLEMENT
        );
        assert_eq!(
            a.synapse_count(),
            base.synapse_count()
                + INJECTED_DEAD_HIDDEN
                + INJECTED_ZERO_WEIGHT
                + 2 * INJECTED_COMPLEMENT
        );
    }
}
