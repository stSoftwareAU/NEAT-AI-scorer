//! Compaction parity bench — Issue #690.
//!
//! Builds one full-corpus synthetic workload: the plain [`layered_creature`]
//! base plus `--variants` [`compactable_layered`] creatures (each a different
//! seed). Every creature is compacted natively with `neat_core::compact_creature`
//! (timed), the originals and the candidates are written to two directories,
//! and both are scored through directory mode (CPU, MSE, full corpus)
//! `--repeats` times, alternating. Scoring itself never compacts anything: the
//! scorer only *calls* core's API here, in this evidence harness.
//!
//! ```text
//! cargo build --release -p rust_scorer --bin compaction_bench
//! BENCH_SCORING_BYTES=200000000 ./target/release/compaction_bench --mode safe
//! ```
//!
//! Output on stdout is one JSON line per creature
//! (`{"creature","outcome","rules","compactMs","comparison"}`) and then one
//! summary line (`"summary": true`). In `safe` mode the process exits non-zero
//! when any pair is outside [`SAFE_COMPACTION_REL_ERROR_TOLERANCE`] or its
//! accounting is inconsistent; in `aggressive` mode only an accounting
//! inconsistency fails, because aggressive pruning is speculative by design.
//!
//! `--emit-dir DIR` keeps `originals/*.json` and `compacted/*.json` for
//! external (for example WASM) checks. DIR must not exist yet or must be an
//! empty directory; anything else is refused before a byte is written or
//! deleted, so the bench can never clobber a user's files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;
use neat_core::compact_aggressive_prune::AGGRESSIVE_PRUNE_WEIGHT_THRESHOLD;
use neat_core::creature::{CreatureExport, parse_creature_json};
use neat_core::{CompactMode, CompactOptions, CompactOutcome, compact_creature};

use rust_scorer::bench_support::median_ms;
use rust_scorer::cohort_fixture::{LayeredShape, corpus, layered_creature, to_le_bytes};
use rust_scorer::compaction_parity::{
    SAFE_COMPACTION_REL_ERROR_TOLERANCE, compactable_layered, compare_pair, within_safe_tolerance,
};
use rust_scorer::cost::CostKind;
use rust_scorer::gpu::GpuBackendLabel;
use rust_scorer::multi_score::score_from_creature_dir_sampled;
use rust_scorer::sampling::SampleSpec;

#[derive(Parser, Debug)]
#[command(name = "compaction_bench")]
struct Cli {
    /// Creature shape: `production` (Issue #683's production scale) or `small`.
    #[arg(long, default_value = "production")]
    shape: String,

    /// Corpus size in bytes; falls back to `BENCH_SCORING_BYTES`, then 200 MB.
    #[arg(long)]
    bytes: Option<usize>,

    /// Compactable variants (each a different seed), besides the plain base.
    #[arg(long, default_value_t = 8)]
    variants: usize,

    /// Compaction mode: `safe` or `aggressive`.
    #[arg(long, default_value = "safe")]
    mode: String,

    /// Timed repetitions of each directory (alternating); the median is reported.
    #[arg(long, default_value_t = 3)]
    repeats: usize,

    /// Fixture seed.
    #[arg(long, default_value_t = 690)]
    seed: u64,

    /// Keep `originals/*.json` and `compacted/*.json` under this directory.
    #[arg(long)]
    emit_dir: Option<PathBuf>,
}

fn run(cli: &Cli) -> Result<bool, String> {
    let mode = match cli.mode.as_str() {
        "safe" => CompactMode::Safe,
        "aggressive" => CompactMode::Aggressive {
            weight_threshold: AGGRESSIVE_PRUNE_WEIGHT_THRESHOLD,
            frozen_synapses: Vec::new(),
        },
        other => return Err(format!("unknown --mode '{other}' (safe or aggressive)")),
    };
    let make_shape = |seed: u64| match cli.shape.as_str() {
        "production" => Ok(LayeredShape::production_scale(seed)),
        "small" => Ok(LayeredShape::small(seed)),
        other => Err(format!("unknown --shape '{other}' (production or small)")),
    };
    let shape = make_shape(cli.seed)?;
    let bytes = cli
        .bytes
        .or_else(|| std::env::var("BENCH_SCORING_BYTES").ok()?.parse().ok())
        .unwrap_or(200_000_000);
    let record_bytes = (shape.inputs + shape.outputs) * 4;
    let n_records = (bytes / record_bytes).max(1);

    // Default branch: a fresh, exclusively created private (0700) directory with a
    // random name, owned by `scratch` until it is dropped. Nothing pre-existing
    // is ever reused, written through or deleted.
    let mut scratch = None;
    let root = match &cli.emit_dir {
        Some(dir) => {
            check_emit_dir(dir)?;
            dir.clone()
        }
        None => {
            let dir = tempfile::Builder::new()
                .prefix("compaction_bench-")
                .tempdir()
                .map_err(|e| format!("could not create a private temp dir: {e}"))?;
            let path = dir.path().to_path_buf();
            scratch = Some(dir);
            path
        }
    };
    let result = run_in(cli, &root, &mode, &make_shape, n_records, bytes);
    if let Some(dir) = scratch
        && let Err(e) = dir.close()
    {
        eprintln!(
            "[compaction_bench] warning: could not remove temp dir {}: {e}",
            root.display()
        );
    }
    result
}

/// Accept only a missing or empty directory (creating it when missing).
fn check_emit_dir(dir: &Path) -> Result<(), String> {
    let refuse = || {
        format!(
            "--emit-dir {} is not empty; pass a new or empty directory",
            dir.display()
        )
    };
    if dir.exists() {
        let mut entries = fs::read_dir(dir).map_err(|_| refuse())?;
        if entries.next().is_some() {
            return Err(refuse());
        }
    } else {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn run_in(
    cli: &Cli,
    root: &Path,
    mode: &CompactMode,
    make_shape: &dyn Fn(u64) -> Result<LayeredShape, String>,
    n_records: usize,
    bytes: usize,
) -> Result<bool, String> {
    let io = |e: std::io::Error| e.to_string();
    let originals = root.join("originals");
    let compacted = root.join("compacted");
    let data = root.join("data");
    for d in [&originals, &compacted, &data] {
        fs::create_dir_all(d).map_err(io)?;
    }

    let shape = make_shape(cli.seed)?;
    let per_file = n_records.div_ceil(4);
    let mut left = n_records;
    let mut f = 0;
    while left > 0 {
        let take = per_file.min(left);
        let recs = corpus(shape.inputs, shape.outputs, take, cli.seed + f);
        fs::write(data.join(format!("part-{f:02}.bin")), to_le_bytes(&recs)).map_err(io)?;
        left -= take;
        f += 1;
    }

    let options = CompactOptions {
        mode: mode.clone(),
        feedback_loop: false,
    };
    struct Row {
        name: String,
        original: CreatureExport,
        candidate: CreatureExport,
        outcome: CompactOutcome,
        rules: Vec<&'static str>,
        compact_ms: f64,
        provenance_version: &'static str,
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut specs = vec![("base".to_string(), layered_creature(&shape))];
    for v in 0..cli.variants {
        let seed = cli.seed + 1 + v as u64;
        specs.push((
            format!("variant-{v:02}"),
            compactable_layered(&make_shape(seed)?, seed),
        ));
    }
    for (name, spec) in specs {
        let original = parse_creature_json(&spec.to_json()).map_err(|e| format!("{name}: {e}"))?;
        let t = Instant::now();
        let report = compact_creature(&original, &options).map_err(|e| format!("{name}: {e}"))?;
        let compact_ms = t.elapsed().as_secs_f64() * 1e3;
        fs::write(
            originals.join(format!("{name}.json")),
            serde_json::to_string(&original).map_err(|e| e.to_string())?,
        )
        .map_err(io)?;
        fs::write(
            compacted.join(format!("{name}.json")),
            serde_json::to_string(&report.creature).map_err(|e| e.to_string())?,
        )
        .map_err(io)?;
        rows.push(Row {
            name,
            original,
            candidate: report.creature,
            outcome: report.outcome,
            rules: report.steps.iter().map(|s| s.rule.name()).collect(),
            compact_ms,
            provenance_version: report.provenance.crate_version,
        });
    }
    eprintln!(
        "{} creatures, corpus {n_records} records ({bytes} B), mode {}",
        rows.len(),
        cli.mode
    );

    let score = |dir: &Path| {
        let t = Instant::now();
        let r = score_from_creature_dir_sampled(
            dir,
            &data,
            GpuBackendLabel::CpuFallback,
            CostKind::Mse.into(),
            &SampleSpec::full(),
        );
        (r, t.elapsed().as_secs_f64() * 1e3)
    };
    let mut original_ms = Vec::with_capacity(cli.repeats);
    let mut compacted_ms = Vec::with_capacity(cli.repeats);
    let mut scored = None;
    for _ in 0..cli.repeats {
        let (o, o_ms) = score(&originals);
        let (c, c_ms) = score(&compacted);
        original_ms.push(o_ms);
        compacted_ms.push(c_ms);
        scored = Some((o?, c?));
    }
    let (orig_scores, cand_scores) = scored.expect("at least one repeat");

    let mut max_rel = 0.0_f64;
    let mut all_within = true;
    let mut changed = 0;
    let mut accounting_error = None;
    for row in &rows {
        let comparison = compare_pair(
            &row.original,
            &orig_scores[&row.name],
            &row.candidate,
            &cand_scores[&row.name],
        );
        let comparison = match comparison {
            Ok(c) => c,
            Err(e) => {
                accounting_error.get_or_insert(format!("{}: {e}", row.name));
                continue;
            }
        };
        max_rel = max_rel.max(comparison.error_rel_delta);
        all_within &= within_safe_tolerance(&comparison);
        changed += usize::from(row.outcome == CompactOutcome::Changed);
        println!(
            "{}",
            serde_json::json!({
                "creature": row.name,
                "outcome": match row.outcome {
                    CompactOutcome::Changed => "changed",
                    CompactOutcome::NoOp => "noOp",
                },
                "rules": row.rules,
                "compactMs": row.compact_ms,
                "comparison": comparison,
            })
        );
    }
    if let Some(e) = accounting_error {
        return Err(format!("accounting check failed: {e}"));
    }
    let o_median = median_ms(&mut original_ms);
    let c_median = median_ms(&mut compacted_ms);
    println!(
        "{}",
        serde_json::json!({
            "summary": true,
            "neatCoreVersion": rows[0].provenance_version,
            "mode": cli.mode,
            "records": n_records,
            "bytes": bytes,
            "creatures": rows.len(),
            "changed": changed,
            "maxRelErrorDelta": max_rel,
            "withinSafeTolerance": all_within,
            "compactionMsTotal": rows.iter().map(|r| r.compact_ms).sum::<f64>(),
            "wallMs": {
                "original": { "median": o_median, "runs": original_ms },
                "compacted": { "median": c_median, "runs": compacted_ms },
            },
        })
    );
    if cli.mode == "safe" && !all_within {
        return Err(format!(
            "a safe candidate moved its error by more than {SAFE_COMPACTION_REL_ERROR_TOLERANCE:e} (max {max_rel:e})"
        ));
    }
    Ok(all_within)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.repeats == 0 {
        eprintln!("Error: --repeats must be at least 1");
        return ExitCode::FAILURE;
    }
    match run(&cli) {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
