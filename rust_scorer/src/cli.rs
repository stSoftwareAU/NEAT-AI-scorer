//! Rust CLI scorer for NEAT-AI creatures.
//!
//! Minimal tool: full-dataset **MSE** error and the same fitness **score** formula
//! as TypeScript (`Score.ts`). Reads `input`, `output`, optional `forwardOnly`,
//! and `semanticVersion` from the creature JSON only — no separate I/O flags.
//!
//! When `"forwardOnly": true`, uses self-tuned chunked reads plus
//! `mse_sum_batch_packed` (fused path). Otherwise uses a streaming iterator with
//! per-record activation (slower; for recurrent / non-forward-only exports).
//!
//! Issue #1967 - Build Rust CLI scorer application.
//!
//! Issue #475: this module *is* the binary. `src/main.rs` is a thin shim that
//! calls [`main`], so the `rust_scorer` bin target links the library rather
//! than recompiling a second, independent copy of every module. One copy means
//! the shipped binary cannot drift from the code the benches and integration
//! tests exercise, and `dead_code` is armed across the whole crate.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process;
use std::time::Instant;

use clap::Parser;
use neat_core::creature::{compile_creature, parse_creature_json};
use neat_core::training_data::{TrainingDataConfig, TrainingDataIterator, find_bin_files};

use crate::corpus_guard::assert_records_aligned;
use crate::cost::{Cost, CostKind};
use crate::creature_width::validate_creature_width;
use crate::gpu::{GpuBackendLabel, GpuMode};
use crate::host_report::{DEFAULT_REPORT_RECORD_BYTES, HostReport};
use crate::multi_score::{score_from_creature_dir_gpu_sampled, score_from_creature_dir_sampled};
use crate::racing_stdio::RacingStdio;
use crate::read_tuning::{
    training_read_backend_label, training_read_target_bytes_from_env_for_readers,
};
use crate::sampling::{SampleSpec, parse_sample_phase, parse_sample_rate};
use crate::scoring::{ScoreResult, calculate_score, compute_score_components};
use crate::signal_exit;
use crate::stream_score::AUTO_FILE_READ_WORKERS;
use crate::{cohort, cost, ensemble, gpu, multi_score, perturb, scoring, stream_score};

mod gpu_plan;

/// Matches `DEFAULT_COST_OF_GROWTH` in `src/config/NeatConfig.ts` (CLI is KISS: no flag).
const GROWTH_COST: f64 = 0.000_000_1;

/// Full-dataset fitness score for a NEAT creature (native, minimal CLI).
///
/// Two input modes (positional contract unchanged):
/// * default: `rust_scorer <creature.json> <data_dir>`
/// * stdin:   `rust_scorer --creature-stdin <data_dir>` (creature JSON on stdin)
///
/// Loss is `MSE` by default; pick another with `--cost <NAME>` (see the
/// README "Cost function selector" section for the full list and examples).
#[derive(Parser, Debug)]
#[command(
    name = "rust_scorer",
    about = "Full-dataset fitness score for a NEAT creature (fast native path; see README for --cost names)",
    arg_required_else_help = true
)]
struct Cli {
    /// Read the creature JSON from stdin instead of a file.
    ///
    /// When set, the only positional argument is `<data_dir>`; useful for
    /// restricted worker/sandbox environments where `Deno.makeTempFile`
    /// (or similar) may fail even with write permission granted.
    #[arg(long)]
    creature_stdin: bool,

    /// GPU mode (Issue #80, default flipped to `auto` in Issue #83).
    ///
    /// * `auto` — **default**. Probe for a compatible GPU; silently fall
    ///   back to CPU when none is found, when the GPU kernel cannot host
    ///   the loaded creatures, or when the scoring path's bench evidence
    ///   does not support GPU (see [`auto_should_use_gpu`]). For the
    ///   directory path a CPU-only pre-flight (Issue #180) checks the set
    ///   against the 256-neuron shader cap *before* a GPU device is
    ///   created, so an unhostable set falls back cleanly (valid JSON,
    ///   exit 0) without ever building a `wgpu` context.
    /// * `on`   — require a compatible GPU; non-zero exit if none found.
    /// * `off`  — skip GPU detection entirely; run the CPU pipeline.
    ///
    /// Falls back to the `NEAT_SCORER_GPU` env var when not provided.
    #[arg(long, value_enum, value_name = "MODE")]
    gpu: Option<GpuMode>,

    /// Built-in cost function (Issues #120, #121).
    ///
    /// Names match the TypeScript `BUILT_IN_COST_NAMES` strings exactly —
    /// see `NEAT-AI/src/Costs.ts`. Defaults to `MSE`, preserving the
    /// historical scoring behaviour. There is **no** environment-variable
    /// override (KISS); unknown values are rejected by clap with a
    /// non-zero exit and a stderr message listing the supported set.
    ///
    /// Dispatch is wired (#121, #134): the fused forward-only path and
    /// the per-record recurrent path both call `accumulate_cost_sum`,
    /// so every one of `MSE`, `RMSE`, `MAE`, `MAPE`, `MSLE`, `HINGE`,
    /// `CROSS_ENTROPY` and `CATEGORICAL_ERROR` computes the requested
    /// loss — the last one unblocked in #134 after the upstream
    /// `categorical_error_sum_batch_packed` helper landed via
    /// `NEAT-AI-core#88`.
    ///
    /// GPU support: the batched/scratch kernels host `MSE`, `RMSE` and `MAE`
    /// on one shared forward pass. `MSE`/`RMSE` accumulate squared error
    /// (`RMSE` adds only a host-side `sqrt` at finalisation, Issue #339); `MAE`
    /// accumulates absolute error (Issue #316), selected per dispatch by the
    /// shader's `cost_kind` header field. The remaining costs under `--gpu auto`
    /// silently fall back to the CPU pipeline; under `--gpu on` they hard-error
    /// before any scoring runs.
    ///
    /// See the README "Cost function selector" section for per-cost
    /// usage examples.
    #[arg(long, value_enum, value_name = "NAME", default_value_t = CostKind::default())]
    cost: CostKind,

    /// Per-output weights for `--cost MSE` / `--cost RMSE`: a comma-separated
    /// list with one positive, finite weight per creature output.
    ///
    /// Each output's squared error is multiplied by its weight before the mean
    /// over outputs, so with every weight `1` the result is plain MSE. Meant
    /// for creatures whose outputs sit on very different scales, such as one
    /// forecast per horizon. Refused with any other cost, with a weight count
    /// that does not match the creature's outputs, and with `--gpu on` and
    /// `--ensemble`; `--gpu auto` scores on the CPU, and `--cohort` falls back
    /// to the ordinary directory path. Each result echoes `outputWeights`.
    /// See the README "Cost function selector" section.
    // `::std::vec::Vec` stops clap's derive treating this as a repeated flag:
    // the parser returns the whole list.
    #[arg(long, value_name = "W1,W2,...", value_parser = parse_output_weights)]
    output_weights: Option<::std::vec::Vec<f32>>,

    /// Record-level sub-sampling rate for the forward-only streaming reader
    /// (Issue #310, multi-fidelity fitness).
    ///
    /// A value in `(0, 1]`; defaults to `1` (score every record). When `< 1`
    /// the reader deterministically keeps a stratified subsample of the corpus
    /// — record `i` is kept iff `floor((i+1)·rate) > floor(i·rate)` — cutting
    /// the scored record count (and wall-clock) roughly proportionally with **no
    /// second corpus on disk**. The stride matches the TypeScript consumer
    /// (NEAT-AI#3257) so both agree on which records survive. Out-of-range
    /// values are rejected with a non-zero exit (never silently clamped).
    ///
    /// The reported `error`/`score` are then computed over the sampled subset,
    /// `recordCount` is the number of records actually scored, and `sampleRate`
    /// echoes the effective rate so a caller can confirm it was honoured.
    #[arg(long, value_name = "RATE", value_parser = parse_sample_rate)]
    sample_rate: Option<f64>,

    /// Stride phase offset for `--sample-rate` (Issue #310).
    ///
    /// Shifts the deterministic stratified stride to select a *different*
    /// subsample of the same size — e.g. rotating the sampled stratum per
    /// generation — without any randomness. An integer in `[0, 2^32-1]`; a
    /// larger value is rejected with a non-zero exit (Issue #685) because the
    /// stride index would stop being exact. Defaults to `0`. Has no effect when
    /// `--sample-rate` is `1` or absent, but is still range-checked.
    #[arg(long, value_name = "PHASE", default_value_t = 0, value_parser = parse_sample_phase)]
    sample_phase: u64,

    /// Race the directory-mode batch over stdio: publish per-chunk partial
    /// scores on stdout and read one abandon verdict per chunk from stdin
    /// (Issue #308's early-exit hook, consumed by NEAT-AI#3928).
    ///
    /// Only valid with a **creatures directory** positional argument. After
    /// every scored chunk the scorer writes one line
    /// `{"racing":"chunk","chunk":N,"partials":[…]}` and blocks until the
    /// caller answers with exactly one of `{"verdict":"continue"}`,
    /// `{"verdict":"abort","creatures":[i,…]}`, or `{"verdict":"abortAll"}`.
    /// The result map is printed afterwards exactly as in plain directory
    /// mode; answering `continue` every time reproduces the full-corpus scores
    /// bit-identically.
    ///
    /// Runs on the CPU directory path — the GPU kernel has no early-exit
    /// surface — so `--gpu on` is rejected rather than silently full-scoring.
    /// A closed stdin, or a malformed or unknown verdict, aborts the sweep with
    /// a non-zero exit.
    #[arg(long)]
    race_stdio: bool,

    /// Cohort (delta) scoring for a creatures directory (Issue #683).
    ///
    /// Builds one union network in which every computation the creatures
    /// share — matched by structural hashing of squash, bias and the ordered
    /// inbound list, never by UUID — appears once, then activates it once per
    /// record. A near-clone of an incumbent costs only the neurons it changed
    /// and their downstream cone. The printed result map is the one directory
    /// mode prints; each creature's score is bit-identical to scoring it alone
    /// in a directory.
    ///
    /// CPU only, `MSE`/`RMSE` only, forward-only creatures only. A directory the
    /// mode cannot host is scored on the ordinary directory path after one
    /// `[cohort] fallback to directory mode: …` stderr line. Incompatible with
    /// `--race-stdio` and `--gpu on`. See the README "Cohort scoring" section.
    #[arg(long)]
    cohort: bool,

    /// Perturbation-robustness mode (Issue #588): also score `--perturb-seeds`
    /// copies of each creature with synapse weights perturbed by `N(0, σ²)`.
    ///
    /// The unperturbed result is unchanged; each creature's entry gains a
    /// `perturbation` block with the mean and standard deviation of the
    /// perturbed error and score. Noise is a pure function of the seed and the
    /// synapse's `(from, to, role)`, so every creature is perturbed with the same
    /// seeds and shared synapses get the same noise (paired comparisons). The
    /// copies are scored on the CPU in one extra sweep. Rejected with
    /// `--race-stdio`, `--cohort`, `--ensemble` and `--gpu on`. See the README
    /// "Perturbation robustness" section.
    #[arg(long, value_name = "SIGMA")]
    perturb_sigma: Option<f64>,

    /// With `--perturb-sigma`: number of perturbed copies per creature.
    #[arg(
        long,
        value_name = "N",
        default_value_t = 8,
        requires = "perturb_sigma"
    )]
    perturb_seeds: usize,

    /// With `--perturb-sigma`: first seed; copy `k` uses `base + k`.
    #[arg(
        long,
        value_name = "SEED",
        default_value_t = 0,
        requires = "perturb_sigma"
    )]
    perturb_seed_base: u64,

    /// Ensemble mode for a creatures directory (Issue #589).
    ///
    /// Scores the directory in the ordinary single corpus pass (the
    /// per-creature results are unchanged) and adds an `"ensemble"` block for
    /// the uniform mean prediction of the members: `meanMemberError`,
    /// `ensembleError`, `ambiguity` (= `meanMemberError − ensembleError`, the
    /// Krogh–Vedelsby identity), `bestMemberError` and `beatsBestMember`.
    /// Measurement only: no `score` for the ensemble and no candidate emitted.
    /// `MSE` and forward-only creatures only; CPU. See the README "Ensemble
    /// mode" section.
    #[arg(long, value_enum, value_name = "METHOD")]
    ensemble: Option<ensemble::EnsembleMethod>,

    /// With `--ensemble`, average only the `N` members with the lowest own
    /// full-corpus error (still one corpus pass).
    #[arg(long, value_name = "N", requires = "ensemble")]
    ensemble_top_k: Option<usize>,

    /// Print the detected host resources and every resolved knob as one JSON
    /// object, then exit — score nothing (Issue #545).
    ///
    /// The report names the logical CPU count, physical RAM, and the resolved
    /// `default_worker_count`, `max_worker_count`, `max_read_bytes`,
    /// `default_training_read_bytes`, `file_read_workers` (the reader count the
    /// read chunk was resolved for, Issue #549) and GPU scratch budget, each
    /// tagged `default` or `env` so a fleet operator can see which knobs an
    /// environment override moved. Measurement only: no default changes and no
    /// `wgpu` adapter is created, so it runs on a GPU-less host and under
    /// `--gpu off` alike. Takes no positional arguments.
    ///
    /// See the README "Host knob report" section.
    #[arg(long)]
    host_report: bool,

    /// Record width (bytes) `--host-report` resolves the read-chunk knob for.
    ///
    /// The read default is record-size adaptive, so the report needs a width;
    /// it defaults to the production corpus shape (2461 inputs + 1 output as
    /// `f32` = 9848 B). Ignored unless `--host-report` is set. Zero is
    /// rejected — a corpus has no zero-width record.
    #[arg(long, value_name = "BYTES", default_value_t = DEFAULT_REPORT_RECORD_BYTES, value_parser = parse_record_bytes)]
    record_bytes: usize,

    /// Positional arguments.
    ///
    /// * default mode: `<creature.json> <data_dir>` (two values).
    /// * `--creature-stdin` mode: `<data_dir>` (one value).
    #[arg(num_args = 1..=2, value_name = "ARGS")]
    args: Vec<PathBuf>,
}

/// Validate `--record-bytes`: a positive record width (Issue #545).
///
/// Rejected rather than clamped so a typo'd `0` fails loud instead of silently
/// reporting a knob value nobody asked for.
fn parse_record_bytes(raw: &str) -> Result<usize, String> {
    match raw.trim().parse::<usize>() {
        Ok(0) => Err("--record-bytes must be greater than zero".to_string()),
        Ok(bytes) => Ok(bytes),
        Err(e) => Err(format!("invalid --record-bytes '{raw}': {e}")),
    }
}

/// Parse `--output-weights`: comma-separated `f32`s. Whether each weight is a
/// positive, finite number is [`Cost::weighted`]'s check, and whether there is
/// one per output is checked once the creature is loaded.
fn parse_output_weights(raw: &str) -> Result<Vec<f32>, String> {
    raw.split(',')
        .map(|w| {
            let w = w.trim();
            w.parse::<f32>()
                .map_err(|e| format!("invalid --output-weights value '{w}' in '{raw}': {e}"))
        })
        .collect()
}

/// The run's [`Cost`]: `--cost`, weighted by `--output-weights` when given.
///
/// The parsed weights are leaked once — a run has exactly one cost, and a
/// `&'static` slice keeps [`Cost`] `Copy` through every scoring path.
fn resolve_cost(kind: CostKind, output_weights: Option<&[f32]>) -> Result<Cost, String> {
    match output_weights {
        None => Ok(Cost::from(kind)),
        Some(weights) => Cost::weighted(kind, Box::leak(weights.to_vec().into_boxed_slice()))
            .map_err(|e| format!("--output-weights: {e}")),
    }
}

/// Resolve the `(creature_json, data_dir)` pair from parsed CLI args.
///
/// In stdin mode this blocks reading from `std::io::stdin` until EOF. The
/// positional argument count is validated here rather than in clap so the
/// error message can describe the chosen input mode.
fn resolve_inputs(cli: &Cli) -> Result<(String, PathBuf), String> {
    if cli.creature_stdin {
        if cli.args.len() != 1 {
            return Err(
                "With --creature-stdin, exactly one positional argument is required: <data_dir>"
                    .to_string(),
            );
        }
        let mut creature_json = String::new();
        std::io::stdin()
            .read_to_string(&mut creature_json)
            .map_err(|e| format!("Failed to read creature JSON from stdin: {e}"))?;
        if creature_json.trim().is_empty() {
            return Err("Creature JSON from stdin is empty".to_string());
        }
        Ok((creature_json, cli.args[0].clone()))
    } else {
        if cli.args.len() != 2 {
            return Err(
                "Expected arguments: <creature.json> <data_dir> (or use --creature-stdin)"
                    .to_string(),
            );
        }
        let creature_path = &cli.args[0];
        let creature_json = fs::read_to_string(creature_path).map_err(|e| {
            format!(
                "Failed to read creature file '{}': {e}",
                creature_path.display()
            )
        })?;
        Ok((creature_json, cli.args[1].clone()))
    }
}

enum RunOutput {
    // Issue #121: `ScoreResult` now also carries `cost_name: String`. The
    // total variant size crossed clippy's `large_enum_variant` threshold,
    // so box the single-creature payload — `Multi` is already a `BTreeMap`
    // (one heap pointer) and stays small.
    Single(Box<ScoreResult>),
    Multi(BTreeMap<String, ScoreResult>),
    // Issue #589: the per-creature map plus the `"ensemble"` block.
    Ensemble(BTreeMap<String, ScoreResult>, Box<ensemble::EnsembleReport>),
    // Issue #545: `--host-report` scores nothing and prints the knob diagnostic.
    // Boxed for the same reason as `Single`: Issue #549 added the
    // `file_read_workers` knob, which pushed the inline payload over clippy's
    // `large_enum_variant` threshold.
    Host(Box<HostReport>),
}

fn run(cli: &Cli) -> Result<RunOutput, String> {
    // Issue #545: the knob report is measurement only and must never abort —
    // resolved *before* GPU mode resolution or adapter selection so it works
    // identically on a GPU-less host, under `--gpu off`, and under `--gpu on`.
    if cli.host_report {
        return Ok(RunOutput::Host(Box::new(HostReport::resolve(
            cli.record_bytes,
        ))));
    }

    // Issue #289: `resolve_mode` returns the typed `GpuModeParseError`;
    // flatten it to the binary's `String` error contract at the boundary.
    let mode = gpu::resolve_mode(cli.gpu, std::env::var("NEAT_SCORER_GPU").ok().as_deref())
        .map_err(|e| e.to_string())?;

    // Issue #310: resolve the record-level sub-sampling spec once. `--sample-rate`
    // was range-validated by clap's value_parser; re-validate here so `--sample-phase`
    // is bound to the same spec (and fails loud on any inconsistency rather than
    // silently dropping the flag).
    let sample = match cli.sample_rate {
        Some(rate) => SampleSpec::new(rate, cli.sample_phase)?,
        None => SampleSpec::full(),
    };

    // `--output-weights`: the cost every path scores with, weights included.
    let cost = resolve_cost(cli.cost, cli.output_weights.as_deref())?;

    // Issue #588: resolve the perturbation request once, before any scoring.
    let perturb_spec = match cli.perturb_sigma {
        Some(sigma) => {
            if cli.race_stdio || cli.cohort || cli.ensemble.is_some() {
                return Err(
                    "--perturb-sigma cannot be combined with --race-stdio, --cohort or --ensemble"
                        .to_string(),
                );
            }
            if mode == GpuMode::On {
                return Err(
                    "--perturb-sigma scores its copies on the CPU; it cannot be combined with --gpu on"
                        .to_string(),
                );
            }
            Some(perturb::PerturbSpec::new(
                sigma,
                cli.perturb_seeds,
                cli.perturb_seed_base,
            )?)
        }
        None => None,
    };

    // Issue #648: GPU/cost/racing decisions live in `gpu_plan`.
    gpu_plan::validate_flag_combinations(mode, cost, cli.race_stdio, cli.creature_stdin)?;
    gpu_plan::validate_cohort_flags(mode, cli.cohort, cli.race_stdio, cli.creature_stdin)?;
    gpu_plan::validate_ensemble_flags(
        mode,
        cli.ensemble.is_some(),
        cli.cohort,
        cli.race_stdio,
        cli.creature_stdin,
    )?;
    let up_front_gpu = gpu_plan::select_up_front(mode)?;

    if cli.creature_stdin {
        let (creature_json, data_path) = resolve_inputs(cli)?;
        // Issue #83: single-creature path stays on CPU under every mode
        // (#81 closed as a negative result — no GPU kernel ships for this
        // path). The reported `gpuBackend` reflects what actually ran, so
        // it is `cpu-fallback` here regardless of `--gpu`.
        let mut result = score_from_json(
            &creature_json,
            &data_path,
            GpuBackendLabel::CpuFallback,
            cost,
            &sample,
        )?;
        if let Some(spec) = &perturb_spec {
            attach_single_perturbation(
                &mut result,
                &creature_json,
                None,
                &data_path,
                cost,
                &sample,
                spec,
            )?;
        }
        return Ok(RunOutput::Single(Box::new(result)));
    }

    if cli.args.len() != 2 {
        return Err("Expected arguments: <creature.json|creatures_dir> <data_dir> (or use --creature-stdin)".to_string());
    }

    let creature_path = &cli.args[0];
    let data_path = &cli.args[1];
    if cli.race_stdio && !creature_path.is_dir() {
        return Err(format!(
            "--race-stdio requires a creatures directory; '{}' is not a directory",
            creature_path.display()
        ));
    }
    if cli.ensemble.is_some() {
        if !creature_path.is_dir() {
            return Err(format!(
                "--ensemble requires a creatures directory; '{}' is not a directory",
                creature_path.display()
            ));
        }
        let (results, report) = ensemble::score_from_creature_dir_ensemble(
            creature_path,
            data_path,
            cost,
            &sample,
            cli.ensemble_top_k,
        )?;
        return Ok(RunOutput::Ensemble(results, Box::new(report)));
    }
    if cli.cohort {
        if !creature_path.is_dir() {
            return Err(format!(
                "--cohort requires a creatures directory; '{}' is not a directory",
                creature_path.display()
            ));
        }
        match cohort::score_from_creature_dir_cohort(creature_path, data_path, cost, &sample)? {
            cohort::CohortRun::Hosted { results, stats } => {
                eprintln!("{stats}");
                return Ok(RunOutput::Multi(results));
            }
            cohort::CohortRun::Unhostable(reason) => {
                eprintln!(
                    "{} fallback to directory mode: {reason}",
                    cohort::COHORT_LOG_PREFIX
                );
            }
        }
    }
    if creature_path.is_dir() {
        // NEAT-AI#3928: racing owns the whole directory sweep — it runs on the
        // CPU path with the caller's policy in the loop, so it is resolved
        // before any GPU routing.
        if cli.race_stdio {
            return run_racing_directory(creature_path, data_path, cost, &sample)
                .map(RunOutput::Multi);
        }
        let mut results = run_creature_directory(cli, mode, cost, up_front_gpu, &sample)?;
        if let Some(spec) = &perturb_spec {
            attach_directory_perturbations(
                &mut results,
                creature_path,
                data_path,
                cost,
                &sample,
                spec,
            )?;
        }
        Ok(RunOutput::Multi(results))
    } else {
        let creature_json = fs::read_to_string(creature_path).map_err(|e| {
            format!(
                "Failed to read creature file '{}': {e}",
                creature_path.display()
            )
        })?;
        // See note in the `--creature-stdin` branch — single-creature path
        // always reports `cpu-fallback`.
        let mut result = score_from_json(
            &creature_json,
            data_path,
            GpuBackendLabel::CpuFallback,
            cost,
            &sample,
        )?;
        if let Some(spec) = &perturb_spec {
            attach_single_perturbation(
                &mut result,
                &creature_json,
                Some(creature_path),
                data_path,
                cost,
                &sample,
                spec,
            )?;
        }
        Ok(RunOutput::Single(Box::new(result)))
    }
}

/// Issue #588: score the perturbed copies of one creature and attach the
/// summary to its (unchanged) result.
fn attach_single_perturbation(
    result: &mut ScoreResult,
    creature_json: &str,
    path: Option<&Path>,
    data_path: &Path,
    cost: Cost,
    sample: &SampleSpec,
    spec: &perturb::PerturbSpec,
) -> Result<(), String> {
    let creature = neat_core::creature::parse_creature_json(creature_json)
        .map_err(|e| format!("Failed parsing creature for perturbation: {e}"))?;
    let target = perturb::PerturbTarget {
        key: "creature".to_string(),
        path: path.map_or_else(|| PathBuf::from("<stdin>"), Path::to_path_buf),
        creature,
    };
    let mut summaries =
        perturb::score_perturbations(std::slice::from_ref(&target), data_path, cost, sample, spec)?;
    result.perturbation = summaries.remove("creature");
    Ok(())
}

/// Issue #588: score the perturbed copies of every creature in the directory
/// and attach each summary to that creature's (unchanged) result.
fn attach_directory_perturbations(
    results: &mut BTreeMap<String, ScoreResult>,
    creatures_dir: &Path,
    data_path: &Path,
    cost: Cost,
    sample: &SampleSpec,
    spec: &perturb::PerturbSpec,
) -> Result<(), String> {
    let targets = perturb::targets_from_dir(creatures_dir)?;
    let mut summaries = perturb::score_perturbations(&targets, data_path, cost, sample, spec)?;
    for (key, result) in results.iter_mut() {
        result.perturbation = summaries.remove(key);
    }
    Ok(())
}

/// Score a creatures directory (`cli.args[0]`) on the GPU the plan picks, or
/// on the CPU pipeline for every fallback (Issues #82, #83, #180, #583).
fn run_creature_directory(
    cli: &Cli,
    mode: GpuMode,
    cost: Cost,
    up_front_gpu: Option<gpu_plan::GpuSelection>,
    sample: &SampleSpec,
) -> Result<BTreeMap<String, ScoreResult>, String> {
    let creature_path = &cli.args[0];
    let data_path = &cli.args[1];
    let plan = gpu_plan::plan_directory(mode, cost, creature_path);
    for note in &plan.notes {
        eprintln!("{note}");
    }
    // CPU directory mode — the destination for every fallback below and for a
    // mode that never wanted GPU. Reports `cpu-fallback` so `gpuBackend`
    // reflects what actually ran (Issue #83).
    let run_cpu_directory = || {
        score_from_creature_dir_sampled(
            creature_path,
            data_path,
            GpuBackendLabel::CpuFallback,
            cost,
            sample,
        )
    };
    if !plan.want_gpu {
        return run_cpu_directory();
    }
    let Some((backend, ctx)) = gpu_plan::resolve_directory_gpu(mode, up_front_gpu, creature_path)
    else {
        return run_cpu_directory();
    };
    // Issue #583: a `wgpu` device lost mid-run panics inside `Device::poll`, so
    // no `Result` from the runner can report it. The guard catches that unwind
    // (and the Issue #273 recoverable readback errors) and applies one policy:
    // `auto` logs once and degrades to CPU — valid JSON, exit 0 — while `on`
    // returns a diagnostic the caller exits non-zero with, never a panic.
    // `inflight_chunks: 2` enables CPU↔GPU pipelining.
    gpu::device_loss::run_with_device_loss_fallback(
        mode,
        || {
            score_from_creature_dir_gpu_sampled(
                creature_path,
                data_path,
                backend,
                ctx,
                2,
                cost,
                sample,
            )
        },
        run_cpu_directory,
    )
}

/// Score a creatures directory with the caller's racing policy in the loop
/// (NEAT-AI#3928).
///
/// Each scored chunk is published on stdout and one verdict is read back from
/// stdin by [`RacingStdio`]; a protocol fault becomes this function's `Err`, so
/// the binary exits non-zero with the reason rather than returning a result the
/// caller's policy never agreed to.
fn run_racing_directory(
    creatures_dir: &Path,
    data_path: &Path,
    cost: Cost,
    sample: &SampleSpec,
) -> Result<BTreeMap<String, ScoreResult>, String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut driver = RacingStdio::new(stdin.lock(), stdout.lock());
    let scored = multi_score::score_from_creature_dir_sampled_with_early_exit(
        creatures_dir,
        data_path,
        // The early-exit hook is CPU-only, so the reported backend is the same
        // `cpu-fallback` label every other CPU directory sweep carries.
        GpuBackendLabel::CpuFallback,
        cost,
        sample,
        |partials| driver.on_chunk(partials),
    );
    // A protocol fault wins over the scoring outcome: the sweep it aborted
    // produced partial scores for creatures the caller never abandoned.
    if let Some(failure) = driver.failure() {
        return Err(failure.to_string());
    }
    scored
}

fn score_from_json(
    creature_json: &str,
    data_path: &Path,
    // Issue #470 vestigial-parameter sweep: always `CpuFallback` today because
    // Issue #81 closed single-creature GPU as a negative result. Kept because
    // it is read into `ScoreResult::gpu_backend` (the `gpuBackend` JSON field)
    // and keeps one reporting seam shared with the directory paths, so a future
    // single-creature kernel flips the label in one place.
    gpu_backend: GpuBackendLabel,
    // Issue #121 — resolved cost selector. Dispatched through the fused
    // streaming path for `forwardOnly` creatures and through a per-record
    // `accumulate_cost_sum` call for recurrent creatures.
    cost: Cost,
    // Issue #310 — record-level sub-sampling spec; applies to both the fused
    // forward-only path and the per-record recurrent path so the flag never
    // silently no-ops for a single creature.
    sample: &SampleSpec,
) -> Result<ScoreResult, String> {
    let started = Instant::now();
    let creature = parse_creature_json(creature_json).map_err(|e| e.to_string())?;

    // Issue #571: `input` / `output` are the authoritative observation width
    // (never derivable from `neurons`); reject `< 1` before compiling and
    // before any training file is opened.
    validate_creature_width(&creature).map_err(|e| e.to_string())?;

    let compile_started = Instant::now();
    let mut network = compile_creature(&creature).map_err(|e| e.to_string())?;
    let mut compile_time_secs = compile_started.elapsed().as_secs_f64();
    let num_outputs = creature.output;

    if !data_path.is_dir() {
        return Err(format!(
            "Training data path '{}' is not a directory",
            data_path.display()
        ));
    }

    let bin_files = find_bin_files(data_path)
        .map_err(|e| format!("Failed to read training data directory: {e}"))?;
    if bin_files.is_empty() {
        return Err(format!(
            "No .bin files found in training data directory '{}'",
            data_path.display()
        ));
    }

    let config = TrainingDataConfig {
        num_inputs: creature.input,
        num_outputs: creature.output,
    };

    let record_bytes = config.bytes_per_record();
    // Issue #476 — refuse a corpus whose files are not each a whole number of
    // records, before any streaming starts. The continuous-stream reader would
    // otherwise splice a record across the file boundary and shift every
    // record after it.
    assert_records_aligned(&bin_files, record_bytes)?;

    let use_fused_stream = creature.forward_only;
    // Issue #529: the fused reader splits the corpus across `file_read_workers`
    // concurrent `.bin` readers, each with its own share of the activation
    // budget. Resolved here (same inputs, no side effects) purely for the JSON
    // diagnostics — `stream_score` resolves it again internally.
    let file_read_workers = use_fused_stream.then(|| {
        stream_score::resolved_file_read_workers(&bin_files, record_bytes, AUTO_FILE_READ_WORKERS)
    });
    let activation_threads =
        file_read_workers.map(stream_score::activation_workers_per_file_worker);
    // Issue #549: the read-chunk default is sized for the aggregate
    // `readers × chunk` footprint, so it needs that reader count. The
    // non-fused record-iterator path reads through one stream.
    let fused_read_target_bytes = training_read_target_bytes_from_env_for_readers(
        record_bytes,
        file_read_workers.unwrap_or(1),
    );
    let fused_read_buf_len =
        stream_score::effective_fused_read_buf_len(record_bytes, fused_read_target_bytes);

    let training_read_backend = if use_fused_stream {
        training_read_backend_label().to_string()
    } else {
        "record_iterator".to_string()
    };

    let (total_error, record_count, parallel_activation_batches, max_activation_batch_records) =
        if use_fused_stream {
            let (loss_sum, count, parallel_batches, max_batch, clone_secs) =
                stream_score::accumulate_cost_sum_forward_only_fused_sampled(
                    cost,
                    &bin_files,
                    &config,
                    &mut network,
                    *sample,
                )?;
            if count == 0 {
                return Err("No training records found".to_string());
            }
            // Per-worker clones run inside the fused accumulator; bundle them into compile time.
            compile_time_secs += clone_secs;
            (loss_sum, count, parallel_batches, max_batch)
        } else {
            // Recurrent / non-forward-only path. Issue #121: dispatch the
            // requested cost on a per-record packed buffer so every supported
            // CostKind works here too. The `forward_only = false` arg to
            // `accumulate_cost_sum` makes the underlying helper reset the
            // network state per record, matching the explicit `reset_state()`
            // the old MSE-only loop used to call.
            let mut iter = TrainingDataIterator::new(data_path, config.clone())
                .map_err(|e| format!("Failed to open training data iterator: {e}"))?;
            let mut total_error = 0.0_f64;
            let mut record_count: usize = 0;
            let mut packed: Vec<f32> = Vec::with_capacity(creature.input + num_outputs);
            // Issue #310: the same deterministic stride drops records here too so
            // `--sample-rate` is honoured (not silently ignored) for recurrent
            // creatures. The network state is reset per scored record below.
            let mut sampler = sample.sampler();

            while let Some(record) = iter
                .next_record()
                .map_err(|e| format!("Failed reading training record: {e}"))?
            {
                if !sampler.keep_next() {
                    continue;
                }
                packed.clear();
                packed.extend_from_slice(&record.inputs);
                packed.extend_from_slice(&record.outputs);
                total_error += cost::accumulate_cost_sum(
                    cost,
                    &mut network,
                    &packed,
                    creature.input,
                    num_outputs,
                    false,
                )?;
                record_count += 1;
            }

            if record_count == 0 {
                return Err("No training records found".to_string());
            }
            (total_error, record_count, 0_usize, 0_usize)
        };

    // Issue #339: route through the shared finaliser so RMSE gets its host-side
    // `sqrt` here, identically to the two directory-mode sites in `multi_score`.
    let avg_error = cost.finalise_mean(total_error, record_count);

    // Issue #289: the scoring API now returns the typed `ScoringError`; flatten
    // to the binary's `String` error contract at the boundary.
    let components = compute_score_components(&creature).map_err(|e| e.to_string())?;
    let hidden_neurons = components.hidden_neuron_count;
    let synapse_count = components.synapse_count;

    let complexity_penalty =
        scoring::complexity_penalty(&components, GROWTH_COST).map_err(|e| e.to_string())?;

    let score = calculate_score(
        avg_error,
        &components,
        GROWTH_COST,
        creature.semantic_version.as_deref(),
    )
    .map_err(|e| e.to_string())?;

    Ok(ScoreResult {
        score,
        error: avg_error,
        complexity_penalty,
        record_count,
        hidden_neurons,
        synapse_count,
        forward_only: creature.forward_only,
        training_read_backend,
        gpu_backend,
        read_buf_len: use_fused_stream.then_some(fused_read_buf_len),
        file_read_workers: file_read_workers.and_then(|n| (n > 1).then_some(n)),
        activation_threads: activation_threads.and_then(|n| (n > 1).then_some(n)),
        parallel_activation_batches: activation_threads
            .and_then(|n| (n > 1).then_some(parallel_activation_batches)),
        max_activation_batch_records: activation_threads
            .and_then(|n| (n > 1).then_some(max_activation_batch_records)),
        time_taken_secs: started.elapsed().as_secs_f64(),
        compile_time_secs: Some(compile_time_secs),
        gpu_kernel: None,
        gpu_inflight_chunks: None,
        gpu_dispatch_count: None,
        cost_name: cost.as_str().to_string(),
        // Issue #310: report the effective rate only when sub-sampling ran.
        sample_rate: (!sample.is_full()).then_some(sample.rate()),
        output_weights: cost.output_weights(),
        perturbation: None,
    })
}

/// Entry point for the `rust_scorer` binary: parse argv, score, print JSON.
///
/// Exits the process with status `1` (after an `Error: ...` line on stderr) when
/// scoring or serialisation fails, so the CLI contract is unchanged from when
/// this lived in `src/main.rs`.
pub fn main() {
    // Issue #591: arm the termination-signal diagnostics before any work, so a
    // cap kill mid-batch names itself instead of dying silently. A handler that
    // could not be installed is reported rather than swallowed.
    let unarmed = signal_exit::install();
    if !unarmed.is_empty() {
        eprintln!(
            "[signal] warning: no termination diagnostic armed for {} — a kill by one of these will exit silently ({})",
            unarmed.join(", "),
            std::io::Error::last_os_error()
        );
    }

    let cli = Cli::parse();

    // Issue #201: route serialisation failures through the same
    // `eprintln!("Error: ...")` + `exit(1)` path as scoring errors, instead of
    // panicking via `expect`. `serde_json` errors on non-finite floats, so a
    // malformed result must exit cleanly rather than abort the process.
    let output = run(&cli).and_then(|out| match out {
        RunOutput::Single(result) => serde_json::to_string_pretty(&result)
            .map_err(|e| format!("Failed to serialise result to JSON: {e}")),
        RunOutput::Multi(result_map) => serde_json::to_string_pretty(&result_map)
            .map_err(|e| format!("Failed to serialise multi-creature result to JSON: {e}")),
        RunOutput::Ensemble(result_map, report) => serde_json::to_value(&result_map)
            .and_then(|mut v| {
                let block = serde_json::to_value(&report)?;
                if let Some(map) = v.as_object_mut() {
                    map.insert(ensemble::ENSEMBLE_KEY.to_string(), block);
                }
                serde_json::to_string_pretty(&v)
            })
            .map_err(|e| format!("Failed to serialise ensemble result to JSON: {e}")),
        RunOutput::Host(report) => report.to_json(),
    });

    match output {
        Ok(json) => println!("{json}"),
        Err(e) => {
            eprintln!("Error: {e}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run_single(cli: &Cli) -> Result<ScoreResult, String> {
        match run(cli)? {
            RunOutput::Single(result) => Ok(*result),
            RunOutput::Multi(_) | RunOutput::Ensemble(..) => {
                Err("Expected single-creature output".to_string())
            }
            RunOutput::Host(_) => Err("Expected single-creature output".to_string()),
        }
    }

    use std::io::Write;
    use std::path::PathBuf;
    use tempfile::TempDir;

    /// Helper: create a minimal creature JSON string. Defaults to
    /// `forwardOnly:true`, matching the feed-forward scoring path most tests
    /// exercise.
    fn make_creature_json(
        num_inputs: usize,
        num_outputs: usize,
        hidden_neurons: &[(&str, &str, f64)], // (uuid, squash, bias)
        synapses: &[(&str, &str, f64)],       // (from, to, weight)
        version: Option<&str>,
    ) -> String {
        make_creature_json_with_forward_only(
            num_inputs,
            num_outputs,
            hidden_neurons,
            synapses,
            version,
            true,
        )
    }

    /// Helper: create a minimal creature JSON string with an explicit
    /// `forwardOnly` flag. Issue #206: setting `forward_only=false` drives the
    /// recurrent single-creature branch of `score_from_json`, which uses the
    /// per-record `TrainingDataIterator` and reports the `record_iterator`
    /// read backend.
    fn make_creature_json_with_forward_only(
        num_inputs: usize,
        num_outputs: usize,
        hidden_neurons: &[(&str, &str, f64)], // (uuid, squash, bias)
        synapses: &[(&str, &str, f64)],       // (from, to, weight)
        version: Option<&str>,
        forward_only: bool,
    ) -> String {
        let mut neurons = Vec::new();

        for &(uuid, squash, bias) in hidden_neurons {
            neurons.push(format!(
                r#"{{"type":"hidden","uuid":"{uuid}","bias":{bias},"squash":"{squash}"}}"#
            ));
        }

        for i in 0..num_outputs {
            neurons.push(format!(
                r#"{{"type":"output","uuid":"output-{i}","bias":0.0,"squash":"IDENTITY"}}"#
            ));
        }

        let mut syn_strs = Vec::new();
        for &(from, to, weight) in synapses {
            syn_strs.push(format!(
                r#"{{"fromUUID":"{from}","toUUID":"{to}","weight":{weight}}}"#
            ));
        }

        let version_str = match version {
            Some(v) => format!(r#","semanticVersion":"{v}""#),
            None => String::new(),
        };

        format!(
            r#"{{"input":{num_inputs},"output":{num_outputs},"forwardOnly":{forward_only},"neurons":[{}],"synapses":[{}]{version_str}}}"#,
            neurons.join(","),
            syn_strs.join(","),
        )
    }

    /// Helper: write training records as binary files.
    fn write_training_data(
        dir: &std::path::Path,
        records: &[(Vec<f32>, Vec<f32>)], // (inputs, outputs)
    ) {
        let mut file = fs::File::create(dir.join("0.bin")).unwrap();
        for (inputs, outputs) in records {
            for &v in inputs.iter().chain(outputs.iter()) {
                file.write_all(&v.to_le_bytes()).unwrap();
            }
        }
    }

    /// Construct a default-mode `Cli` with the two positional args, matching the
    /// pre-issue-#15 contract (kept stable for these tests).
    fn cli_for(creature: &std::path::Path, data: &std::path::Path) -> Cli {
        Cli {
            creature_stdin: false,
            gpu: None,
            cost: CostKind::default(),
            output_weights: None,
            sample_rate: None,
            sample_phase: 0,
            race_stdio: false,
            cohort: false,
            perturb_sigma: None,
            perturb_seeds: 8,
            perturb_seed_base: 0,
            ensemble: None,
            ensemble_top_k: None,
            host_report: false,
            record_bytes: DEFAULT_REPORT_RECORD_BYTES,
            args: vec![creature.to_path_buf(), data.to_path_buf()],
        }
    }

    #[test]
    fn test_identity_network_zero_error() {
        // A simple network: input-0 -> output-0 with weight=1, bias=0
        // When given input=X, output should be X, so error against target=X is 0
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        let json = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], Some("4.0.0"));
        fs::write(&creature_path, &json).unwrap();

        // Training data: input=0.5, expected output=0.5
        write_training_data(&data_dir, &[(vec![0.5], vec![0.5])]);

        let cli = cli_for(&creature_path, &data_dir);

        let result = run_single(&cli).unwrap();
        assert!(
            result.error.abs() < 1e-6,
            "Expected near-zero error, got {}",
            result.error
        );
        assert!(
            (result.score - 1.0).abs() < 1e-6,
            "Expected score near 1.0, got {}",
            result.score
        );
        assert_eq!(result.record_count, 1);
    }

    #[test]
    fn test_score_with_hidden_neuron() {
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        let json = make_creature_json(
            1,
            1,
            &[("hidden-0", "TANH", 0.0)],
            &[("input-0", "hidden-0", 1.0), ("hidden-0", "output-0", 1.0)],
            Some("4.0.0"),
        );
        fs::write(&creature_path, &json).unwrap();

        // Input=0 => tanh(0) = 0 => output = 0
        write_training_data(&data_dir, &[(vec![0.0], vec![0.0])]);

        let cli = cli_for(&creature_path, &data_dir);

        let result = run_single(&cli).unwrap();
        assert!(
            result.error.abs() < 1e-6,
            "Expected near-zero error, got {}",
            result.error
        );
        assert_eq!(result.hidden_neurons, 1);
        assert_eq!(result.synapse_count, 2);
        assert!(result.complexity_penalty > 0.0);
    }

    #[test]
    fn test_multiple_records() {
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        // Identity network: output = input
        let json = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], Some("4.0.0"));
        fs::write(&creature_path, &json).unwrap();

        // Multiple records with some error
        write_training_data(
            &data_dir,
            &[
                (vec![1.0], vec![1.0]), // perfect
                (vec![0.0], vec![0.0]), // perfect
                (vec![0.5], vec![0.5]), // perfect
            ],
        );

        let cli = cli_for(&creature_path, &data_dir);

        let result = run_single(&cli).unwrap();
        assert_eq!(result.record_count, 3);
        assert!(result.error.abs() < 1e-6);
    }

    /// Issue #206: the recurrent (`forwardOnly:false`) single-creature branch
    /// of `score_from_json` must score correctly and report the
    /// `record_iterator` read backend. Every other test uses the default
    /// `forwardOnly:true` helper, so without this the `else` branch (distinct
    /// packed-buffer assembly + per-record state reset) had no coverage.
    #[test]
    fn test_recurrent_single_creature_uses_record_iterator_backend() {
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        // Identity network scored in recurrent mode (forwardOnly:false).
        let json = make_creature_json_with_forward_only(
            1,
            1,
            &[],
            &[("input-0", "output-0", 1.0)],
            Some("4.0.0"),
            false,
        );
        fs::write(&creature_path, &json).unwrap();
        write_training_data(&data_dir, &[(vec![1.0], vec![1.0]), (vec![0.5], vec![0.5])]);

        let result = run_single(&cli_for(&creature_path, &data_dir)).unwrap();

        // Numeric result: identity network has zero error and score ~1.0.
        assert!(
            result.error.abs() < 1e-6,
            "Expected near-zero error, got {}",
            result.error
        );
        assert!(
            (result.score - 1.0).abs() < 1e-6,
            "Expected score near 1.0, got {}",
            result.score
        );
        assert_eq!(result.record_count, 2);

        // Backend label and flag must reflect the recurrent branch.
        assert!(
            !result.forward_only,
            "recurrent creature must report forward_only=false"
        );
        assert_eq!(
            result.training_read_backend, "record_iterator",
            "recurrent branch must report the record_iterator backend, got {}",
            result.training_read_backend
        );
        // The fused-stream-only fields stay unset on the recurrent path.
        assert!(result.read_buf_len.is_none());
        assert!(result.activation_threads.is_none());
    }

    /// Issue #206: for a purely feed-forward (no recurrent synapses) network,
    /// the recurrent and forward-only paths reset state per record and so must
    /// produce the same numeric score — a parity sanity check across the two
    /// top-level single-creature scoring modes.
    #[test]
    fn test_recurrent_matches_forward_only_for_feed_forward_network() {
        let tmp = TempDir::new().unwrap();
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();
        write_training_data(
            &data_dir,
            &[(vec![0.25], vec![0.0]), (vec![0.75], vec![1.0])],
        );

        let hidden = [("hidden-0", "TANH", 0.1)];
        let synapses = [("input-0", "hidden-0", 1.3), ("hidden-0", "output-0", 0.9)];

        let forward_json =
            make_creature_json_with_forward_only(1, 1, &hidden, &synapses, Some("4.0.0"), true);
        let recurrent_json =
            make_creature_json_with_forward_only(1, 1, &hidden, &synapses, Some("4.0.0"), false);

        let forward = score_from_json(
            &forward_json,
            &data_dir,
            GpuBackendLabel::CpuFallback,
            CostKind::default().into(),
            &SampleSpec::full(),
        )
        .unwrap();
        let recurrent = score_from_json(
            &recurrent_json,
            &data_dir,
            GpuBackendLabel::CpuFallback,
            CostKind::default().into(),
            &SampleSpec::full(),
        )
        .unwrap();

        assert!(forward.forward_only);
        assert!(!recurrent.forward_only);
        assert_eq!(recurrent.training_read_backend, "record_iterator");

        // Same error and score across both modes for a feed-forward network.
        assert!(
            (forward.error - recurrent.error).abs() < 1e-9,
            "error mismatch: forward={} recurrent={}",
            forward.error,
            recurrent.error
        );
        assert!(
            (forward.score - recurrent.score).abs() < 1e-9,
            "score mismatch: forward={} recurrent={}",
            forward.score,
            recurrent.score
        );
        assert_eq!(forward.record_count, recurrent.record_count);
    }

    #[test]
    fn test_missing_creature_file() {
        let cli = cli_for(
            &PathBuf::from("/nonexistent/path/creature.json"),
            &PathBuf::from("/tmp"),
        );

        let result = run_single(&cli);
        assert!(result.is_err());
    }

    #[test]
    fn test_version_penalty_in_score() {
        let tmp = TempDir::new().unwrap();
        let creature_path_v4 = tmp.path().join("creature_v4.json");
        let creature_path_v3 = tmp.path().join("creature_v3.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        let json_v4 = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], Some("4.0.0"));
        let json_v3 = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], Some("3.0.0"));
        fs::write(&creature_path_v4, &json_v4).unwrap();
        fs::write(&creature_path_v3, &json_v3).unwrap();
        write_training_data(&data_dir, &[(vec![0.5], vec![0.5])]);

        let cli_v4 = cli_for(&creature_path_v4, &data_dir);
        let cli_v3 = cli_for(&creature_path_v3, &data_dir);

        let result_v4 = run_single(&cli_v4).unwrap();
        let result_v3 = run_single(&cli_v3).unwrap();

        // v3 should have a 1e-6 version penalty
        assert!(
            (result_v4.score - result_v3.score - 1e-6).abs() < 1e-10,
            "Version penalty difference should be 1e-6, v4={}, v3={}",
            result_v4.score,
            result_v3.score
        );
    }

    #[test]
    fn test_empty_data_directory() {
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        let json = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], None);
        fs::write(&creature_path, &json).unwrap();

        let cli = cli_for(&creature_path, &data_dir);

        let result = run_single(&cli);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("No .bin files"));
    }

    #[test]
    fn test_json_output_format() {
        let result = ScoreResult {
            score: 0.85,
            error: 0.12,
            complexity_penalty: 0.03,
            record_count: 5000,
            hidden_neurons: 150,
            synapse_count: 2000,
            forward_only: true,
            training_read_backend: "native_pipelined".to_string(),
            gpu_backend: GpuBackendLabel::CpuFallback,
            read_buf_len: Some(2_097_152),
            file_read_workers: None,
            activation_threads: Some(8),
            parallel_activation_batches: Some(1204),
            max_activation_batch_records: Some(2609),
            time_taken_secs: 1.25,
            compile_time_secs: Some(0.01),
            gpu_kernel: None,
            gpu_inflight_chunks: None,
            gpu_dispatch_count: None,
            cost_name: "MSE".to_string(),
            sample_rate: None,
            output_weights: None,
            perturbation: None,
        };
        let json = serde_json::to_string_pretty(&result).unwrap();
        // Verify camelCase keys in output
        assert!(json.contains("\"score\""));
        assert!(json.contains("\"error\""));
        assert!(json.contains("\"complexityPenalty\""));
        assert!(json.contains("\"recordCount\""));
        assert!(json.contains("\"hiddenNeurons\""));
        assert!(json.contains("\"synapseCount\""));
        assert!(json.contains("\"timeTaken\""));
        assert!(json.contains("\"forwardOnly\""));
        assert!(json.contains("\"trainingReadBackend\""));
        assert!(json.contains("\"gpuBackend\""));
        assert!(
            json.contains("\"cpu-fallback\""),
            "expected gpuBackend serialised as cpu-fallback, got: {json}"
        );
        assert!(json.contains("\"readBufLen\""));
        assert!(json.contains("\"activationThreads\""));
        assert!(json.contains("\"parallelActivationBatches\""));
        assert!(json.contains("\"maxActivationBatchRecords\""));
        assert!(json.contains("\"compileTimeSecs\""));
        // Issue #121: costName must be serialised so the TS bridge can
        // confirm the resolved cost.
        assert!(
            json.contains("\"costName\""),
            "expected costName in JSON, got: {json}"
        );
        assert!(json.contains("\"MSE\""), "expected costName value 'MSE'");
    }

    /// Issue #199: the serialised JSON `complexityPenalty` field must equal the
    /// penalty value baked into `score` by `calculate_score`. With a v4 creature
    /// the version penalty is zero, so `score == 1 - error - complexityPenalty`
    /// holds exactly when both use the one shared formula.
    #[test]
    fn test_complexity_penalty_json_matches_score() {
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        // Hidden neuron + weights > 1 so the complexity penalty is non-zero.
        let json = make_creature_json(
            1,
            1,
            &[("hidden-0", "TANH", 0.5)],
            &[("input-0", "hidden-0", 1.5), ("hidden-0", "output-0", 2.0)],
            Some("4.0.0"),
        );
        fs::write(&creature_path, &json).unwrap();
        write_training_data(&data_dir, &[(vec![0.5], vec![0.5])]);

        let result = run_single(&cli_for(&creature_path, &data_dir)).unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&result).unwrap()).unwrap();
        let json_cp = value["complexityPenalty"]
            .as_f64()
            .expect("complexityPenalty must serialise as a number");

        assert!(json_cp > 0.0, "expected a non-zero penalty, got {json_cp}");
        assert!(
            (result.score - (1.0 - result.error - json_cp)).abs() < 1e-12,
            "JSON complexityPenalty {json_cp} disagrees with score {} (error {})",
            result.score,
            result.error
        );
    }

    /// Stdin mode must yield the same `ScoreResult` as the default file mode.
    /// Exercised via `score_from_json` — the same core the stdin path uses in
    /// `run`, bypassing the real `std::io::stdin` which cannot be injected in
    /// a unit test.
    #[test]
    fn test_stdin_mode_matches_file_mode() {
        let tmp = TempDir::new().unwrap();
        let creature_path = tmp.path().join("creature.json");
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();

        let json = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], Some("4.0.0"));
        fs::write(&creature_path, &json).unwrap();
        write_training_data(&data_dir, &[(vec![0.5], vec![0.5])]);

        let file_result = run_single(&cli_for(&creature_path, &data_dir)).unwrap();
        let stdin_result = score_from_json(
            &json,
            &data_dir,
            GpuBackendLabel::CpuFallback,
            CostKind::default().into(),
            &SampleSpec::full(),
        )
        .unwrap();

        assert!((file_result.score - stdin_result.score).abs() < 1e-12);
        assert!((file_result.error - stdin_result.error).abs() < 1e-12);
        assert_eq!(file_result.record_count, stdin_result.record_count);
        assert_eq!(file_result.hidden_neurons, stdin_result.hidden_neurons);
        assert_eq!(file_result.synapse_count, stdin_result.synapse_count);
    }

    /// `--creature-stdin` with two positional args must be rejected before any
    /// stdin read (reading would block a unit test indefinitely).
    #[test]
    fn test_stdin_mode_rejects_extra_positional_args() {
        let cli = Cli {
            creature_stdin: true,
            gpu: None,
            cost: CostKind::default(),
            output_weights: None,
            sample_rate: None,
            sample_phase: 0,
            race_stdio: false,
            cohort: false,
            perturb_sigma: None,
            perturb_seeds: 8,
            perturb_seed_base: 0,
            ensemble: None,
            ensemble_top_k: None,
            host_report: false,
            record_bytes: DEFAULT_REPORT_RECORD_BYTES,
            args: vec![PathBuf::from("/tmp/creature.json"), PathBuf::from("/tmp")],
        };
        let err = resolve_inputs(&cli).expect_err("extra positional args should fail");
        assert!(
            err.contains("--creature-stdin"),
            "error should mention the flag, got: {err}"
        );
    }

    /// Default (file) mode must keep its two-positional contract.
    #[test]
    fn test_default_mode_requires_two_positional_args() {
        let cli = Cli {
            creature_stdin: false,
            gpu: None,
            cost: CostKind::default(),
            output_weights: None,
            sample_rate: None,
            sample_phase: 0,
            race_stdio: false,
            cohort: false,
            perturb_sigma: None,
            perturb_seeds: 8,
            perturb_seed_base: 0,
            ensemble: None,
            ensemble_top_k: None,
            host_report: false,
            record_bytes: DEFAULT_REPORT_RECORD_BYTES,
            args: vec![PathBuf::from("/tmp")],
        };
        let err = resolve_inputs(&cli).expect_err("single positional arg should fail");
        assert!(
            err.contains("<creature.json>") && err.contains("<data_dir>"),
            "error should describe the positional contract, got: {err}"
        );
    }

    /// `score_from_json` with an invalid JSON payload must error with a parse
    /// failure rather than panic — the stdin path reads arbitrary user input
    /// and must not crash the binary.
    #[test]
    fn test_score_from_json_rejects_invalid_json() {
        let tmp = TempDir::new().unwrap();
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();
        let err = score_from_json(
            "not json",
            &data_dir,
            GpuBackendLabel::CpuFallback,
            CostKind::default().into(),
            &SampleSpec::full(),
        )
        .expect_err("invalid JSON should fail");
        assert!(!err.is_empty());
    }

    /// Issue #571: `input: 0` / `output: 0` are rejected on the single-creature
    /// path with the shared wording, before the data directory is touched —
    /// the data path here does not exist, so any read attempt would surface a
    /// different error.
    #[test]
    fn test_score_from_json_rejects_zero_input_and_output_before_reading_data() {
        let tmp = TempDir::new().unwrap();
        let missing_data = tmp.path().join("no-such-data-dir");
        for (inputs, outputs, expected) in [
            (0, 1, "Must have at least one input neurons was: 0"),
            (1, 0, "Must have at least one output neurons was: 0"),
        ] {
            for forward_only in [true, false] {
                let json = make_creature_json_with_forward_only(
                    inputs,
                    outputs,
                    &[],
                    &[("input-0", "output-0", 1.0)],
                    Some("4.0.0"),
                    forward_only,
                );
                let err = score_from_json(
                    &json,
                    &missing_data,
                    GpuBackendLabel::CpuFallback,
                    CostKind::default().into(),
                    &SampleSpec::full(),
                )
                .expect_err("widthless creature must be rejected");
                assert!(
                    err.contains(expected),
                    "forward_only={forward_only}: expected `{expected}`, got `{err}`"
                );
                assert!(
                    !err.contains("is not a directory"),
                    "guard must fire before the data path is read, got `{err}`"
                );
            }
        }
    }

    /// Clap must accept `--creature-stdin` with a single positional arg and
    /// two positional args without the flag, both parsing cleanly.
    #[test]
    fn test_cli_parsing_both_modes() {
        use clap::Parser;

        let parsed = Cli::try_parse_from(["rust_scorer", "--creature-stdin", "/tmp/data"]).unwrap();
        assert!(parsed.creature_stdin);
        assert_eq!(parsed.args, vec![PathBuf::from("/tmp/data")]);

        let parsed =
            Cli::try_parse_from(["rust_scorer", "/tmp/creature.json", "/tmp/data"]).unwrap();
        assert!(!parsed.creature_stdin);
        assert_eq!(
            parsed.args,
            vec![
                PathBuf::from("/tmp/creature.json"),
                PathBuf::from("/tmp/data"),
            ]
        );
    }

    /// `--gpu` must accept `auto`, `on`, and `off`, and reject anything else
    /// at the clap layer (Issue #80).
    #[test]
    fn test_cli_parses_gpu_flag_values() {
        use clap::Parser;
        let parsed = Cli::try_parse_from([
            "rust_scorer",
            "--gpu",
            "off",
            "/tmp/creature.json",
            "/tmp/data",
        ])
        .unwrap();
        assert_eq!(parsed.gpu, Some(GpuMode::Off));

        let parsed = Cli::try_parse_from([
            "rust_scorer",
            "--gpu",
            "auto",
            "/tmp/creature.json",
            "/tmp/data",
        ])
        .unwrap();
        assert_eq!(parsed.gpu, Some(GpuMode::Auto));

        let parsed = Cli::try_parse_from([
            "rust_scorer",
            "--gpu",
            "on",
            "/tmp/creature.json",
            "/tmp/data",
        ])
        .unwrap();
        assert_eq!(parsed.gpu, Some(GpuMode::On));

        // No `--gpu` -> None (env var fallback handled by `gpu::resolve_mode`).
        let parsed =
            Cli::try_parse_from(["rust_scorer", "/tmp/creature.json", "/tmp/data"]).unwrap();
        assert_eq!(parsed.gpu, None);

        // Bogus value rejected.
        assert!(
            Cli::try_parse_from([
                "rust_scorer",
                "--gpu",
                "yolo",
                "/tmp/creature.json",
                "/tmp/data",
            ])
            .is_err()
        );
    }

    /// With `--gpu off`, `score_from_json` must report
    /// `gpu_backend = CpuFallback` in the result. This is the unit-level
    /// counterpart to the integration test in `tests/scorer_smoke.rs`.
    #[test]
    fn test_score_from_json_off_yields_cpu_fallback() {
        let tmp = TempDir::new().unwrap();
        let data_dir = tmp.path().join("data");
        fs::create_dir(&data_dir).unwrap();
        let json = make_creature_json(1, 1, &[], &[("input-0", "output-0", 1.0)], Some("4.0.0"));
        write_training_data(&data_dir, &[(vec![0.5], vec![0.5])]);

        let result = score_from_json(
            &json,
            &data_dir,
            GpuBackendLabel::CpuFallback,
            CostKind::default().into(),
            &SampleSpec::full(),
        )
        .unwrap();
        assert_eq!(result.gpu_backend, GpuBackendLabel::CpuFallback);
    }

    /// Issue #120: clap must accept every TS `BUILT_IN_COST_NAMES` value
    /// via `--cost` and store the corresponding `CostKind`.
    #[test]
    fn test_cli_parses_every_built_in_cost_name() {
        use clap::Parser;

        let cases = [
            ("MSE", CostKind::Mse),
            ("MAE", CostKind::Mae),
            ("MAPE", CostKind::Mape),
            ("MSLE", CostKind::Msle),
            ("HINGE", CostKind::Hinge),
            ("CROSS_ENTROPY", CostKind::CrossEntropy),
            ("CATEGORICAL_ERROR", CostKind::CategoricalError),
        ];
        for (name, expected) in cases {
            let parsed = Cli::try_parse_from([
                "rust_scorer",
                "--cost",
                name,
                "/tmp/creature.json",
                "/tmp/data",
            ])
            .unwrap_or_else(|e| panic!("clap rejected --cost {name}: {e}"));
            assert_eq!(parsed.cost, expected);
        }
    }

    /// Issue #339/#340: `--cost RMSE` must parse to `CostKind::Rmse`. RMSE is
    /// now a first-class upstream `BUILT_IN_COST_NAMES` value (synced under
    /// Issue #340, `stSoftwareAU/NEAT-AI#3341`); it is asserted separately from
    /// the "every built-in" contract test above because that test still tracks
    /// the historical seven-name clap contract.
    #[test]
    fn test_cli_parses_rmse() {
        use clap::Parser;
        let parsed = Cli::try_parse_from([
            "rust_scorer",
            "--cost",
            "RMSE",
            "/tmp/creature.json",
            "/tmp/data",
        ])
        .expect("clap must accept --cost RMSE");
        assert_eq!(parsed.cost, CostKind::Rmse);
    }

    /// Issue #339/#316: `--gpu on --cost {RMSE,MAE}` must clear the up-front
    /// guard that hard-errors non-GPU-supported costs. The guard in
    /// `gpu_plan::validate_flag_combinations` fires only when
    /// `!cli.cost.gpu_supported()`; MSE, RMSE and MAE are GPU-supported (RMSE
    /// reuses the MSE squared-error sum, MAE accumulates absolute error on the
    /// shared forward pass), so they clear the guard while the CPU-only costs
    /// still trip it.
    #[test]
    fn test_gpu_on_accepts_mse_rmse_and_mae() {
        assert!(CostKind::Mse.gpu_supported());
        assert!(CostKind::Rmse.gpu_supported());
        assert!(CostKind::Mae.gpu_supported());
        for cost in [
            CostKind::Mape,
            CostKind::Msle,
            CostKind::Hinge,
            CostKind::CrossEntropy,
            CostKind::CategoricalError,
        ] {
            assert!(
                !cost.gpu_supported(),
                "{} must still trip the --gpu on guard",
                cost.as_str()
            );
        }
    }

    /// Issue #120: omitting `--cost` must default to MSE so historical
    /// scoring behaviour is preserved.
    #[test]
    fn test_cli_default_cost_is_mse() {
        use clap::Parser;
        let parsed =
            Cli::try_parse_from(["rust_scorer", "/tmp/creature.json", "/tmp/data"]).unwrap();
        assert_eq!(parsed.cost, CostKind::Mse);
    }

    /// Issue #123: `--help` must enumerate every supported cost name so a
    /// user can discover the contract without leaving the CLI. Renders the
    /// long help (which includes `Possible values:`) and checks the full
    /// `BUILT_IN_COST_NAMES` set is present.
    #[test]
    fn test_help_enumerates_every_built_in_cost_name() {
        use clap::CommandFactory;
        let mut cmd = Cli::command();
        let help = cmd.render_long_help().to_string();
        for name in [
            "MSE",
            "MAE",
            "MAPE",
            "MSLE",
            "HINGE",
            "CROSS_ENTROPY",
            "CATEGORICAL_ERROR",
        ] {
            assert!(
                help.contains(name),
                "rendered --help must enumerate cost '{name}', got:\n{help}"
            );
        }
        assert!(
            help.contains("--cost"),
            "rendered --help must mention --cost flag, got:\n{help}"
        );
    }

    /// Issue #123/#316: `--help` must note the GPU cost constraint so users
    /// picking a CPU-only cost understand they will run on the CPU pipeline.
    /// The GPU kernels host MSE, RMSE and MAE; the remaining costs fall back.
    #[test]
    fn test_help_notes_gpu_cost_constraint() {
        use clap::CommandFactory;
        let mut cmd = Cli::command();
        let help = cmd.render_long_help().to_string();
        // The doc comment on the `--cost` flag must mention GPU support and the
        // hosted costs; phrasing kept loose so future kernel work can update the
        // wording without breaking the contract.
        let lower = help.to_lowercase();
        assert!(
            lower.contains("gpu")
                && lower.contains("mae")
                && lower.contains("rmse")
                && lower.contains("fall back"),
            "rendered --help must note the GPU cost support (MSE/RMSE/MAE + CPU fallback), got:\n{help}"
        );
    }

    /// Issue #123: `--help` must point users at the README so the
    /// long-form documentation (per-cost examples, dispatch behaviour) is
    /// discoverable from the CLI.
    #[test]
    fn test_help_links_to_readme() {
        use clap::CommandFactory;
        let mut cmd = Cli::command();
        let help = cmd.render_long_help().to_string();
        assert!(
            help.contains("README"),
            "rendered --help must reference the README, got:\n{help}"
        );
    }

    /// Issue #545: `--host-report` must parse with **no** positional arguments
    /// (it scores nothing) and must resolve a report without touching `wgpu`.
    #[test]
    fn test_host_report_parses_without_positional_args() {
        use clap::Parser;
        let parsed = Cli::try_parse_from(["rust_scorer", "--host-report"])
            .expect("--host-report must parse on its own");
        assert!(parsed.host_report);
        assert!(parsed.args.is_empty());
        assert_eq!(parsed.record_bytes, DEFAULT_REPORT_RECORD_BYTES);

        match run(&parsed).expect("--host-report must not fail") {
            RunOutput::Host(report) => {
                assert!(report.logical_cpus >= 1);
                assert_eq!(report.record_bytes, DEFAULT_REPORT_RECORD_BYTES);
                assert!(report.knobs.max_worker_count.value >= 1);
                assert!(report.to_json().expect("serialises").contains("\"knobs\""));
            }
            _ => panic!("--host-report must yield the host report output"),
        }
    }

    /// Issue #545: the report must resolve identically under every `--gpu`
    /// mode, including `on` (which would otherwise demand an adapter).
    #[test]
    fn test_host_report_ignores_gpu_mode() {
        use clap::Parser;
        let mut reports = Vec::new();
        for mode in ["auto", "on", "off"] {
            let parsed = Cli::try_parse_from(["rust_scorer", "--host-report", "--gpu", mode])
                .expect("flag combination must parse");
            match run(&parsed).expect("--host-report must never abort") {
                RunOutput::Host(report) => reports.push(report),
                _ => panic!("--host-report must yield the host report output"),
            }
        }
        assert!(
            reports.windows(2).all(|w| w[0] == w[1]),
            "the report must not vary with --gpu mode: {reports:?}"
        );
    }

    /// Issue #545: `--record-bytes` selects the width the read knob is resolved
    /// for; zero is rejected rather than silently clamped.
    #[test]
    fn test_record_bytes_flag_validation() {
        use clap::Parser;
        let parsed =
            Cli::try_parse_from(["rust_scorer", "--host-report", "--record-bytes", "40"]).unwrap();
        assert_eq!(parsed.record_bytes, 40);

        let err = Cli::try_parse_from(["rust_scorer", "--host-report", "--record-bytes", "0"])
            .expect_err("zero must be rejected");
        assert!(
            err.to_string().contains("greater than zero"),
            "error must explain the constraint, got: {err}"
        );
        assert!(
            Cli::try_parse_from(["rust_scorer", "--host-report", "--record-bytes", "wide"])
                .is_err(),
            "a non-numeric width must be rejected"
        );
    }

    /// Issue #120: unknown cost names must be rejected at the clap layer
    /// with a non-zero exit. The error message must mention the supported
    /// set so users can recover.
    #[test]
    fn test_cli_rejects_unknown_cost_name() {
        use clap::Parser;
        let err = Cli::try_parse_from([
            "rust_scorer",
            "--cost",
            "FOO",
            "/tmp/creature.json",
            "/tmp/data",
        ])
        .expect_err("unknown cost must be rejected");
        let rendered = err.to_string();
        // clap renders an error like "invalid value 'FOO' for '--cost <NAME>'
        // [possible values: MSE, MAE, ...]".
        assert!(
            rendered.contains("FOO"),
            "error must echo bad value, got: {rendered}"
        );
        assert!(
            rendered.contains("MSE") && rendered.contains("CROSS_ENTROPY"),
            "error must list supported costs, got: {rendered}"
        );
    }
}
