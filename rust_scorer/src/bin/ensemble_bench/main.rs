//! Ensemble accumulation and end-to-end throughput bench — Issue #707.
//!
//! Issue #707 stops [`EnsembleStats::add_record`] from allocating a fresh
//! `m`-element `Vec<f64>` for every record: each partition now reuses one
//! scratch buffer. This bench measures that change two ways.
//!
//! * `accumulation` — the statistics fold on its own. Targets and member
//!   outputs are generated up front, so the timed region is only the
//!   per-partition `add_record` loop and the in-order merge, run on the rayon
//!   pool exactly as the production fold partitions a corpus. The pre-change
//!   accumulator ([`legacy::LegacyEnsembleStats`], a verbatim copy in this
//!   directory) and the reused-scratch [`EnsembleStats`] run over the same data,
//!   alternating which goes first each round.
//! * `end-to-end` — [`score_from_creature_dir_ensemble`] (`--ensemble mean`) over
//!   a synthetic creature directory and a multi-file corpus, activation included.
//!   Each row also reports the ensemble error and its `f64` bit pattern, so two
//!   builds can be checked to produce identical results.
//!
//! Every variant reports the median, min, max, sample standard deviation and a
//! distribution-free 95 % confidence interval of the median, together with the
//! allocation count, bytes requested and peak live bytes of the last repeat,
//! from a counting global allocator.
//!
//! The "before" end-to-end figures come from copying this directory
//! (`rust_scorer/src/bin/ensemble_bench/`) and its `[[bin]]` stanza into a
//! worktree of the base commit, so this file uses only APIs that already exist
//! there. Timings are indicative and never a CI gate; results are recorded in
//! `docs/performance-baseline.md`.
//!
//! ```text
//! cargo build --release -p rust_scorer --bin ensemble_bench
//! ./target/release/ensemble_bench --mode accumulation
//! ./target/release/ensemble_bench --mode end-to-end
//! ```
//!
//! Output is one JSON object per line on stdout; progress goes to stderr. The
//! end-to-end runs write their corpus to a temporary directory, so the 10 M
//! record run needs about 0.6 GB of free space there. Fail-loud: any error is
//! printed to stderr and the process exits non-zero.

mod legacy;

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use clap::{Parser, ValueEnum};
use rayon::prelude::*;
use serde_json::{Value, json};

use legacy::LegacyEnsembleStats;
use rust_scorer::bench_support::{median_ci95, median_ms};
use rust_scorer::cohort_fixture::{
    LayeredShape, SplitMix64, corpus, layered_creature, to_le_bytes,
};
use rust_scorer::cost::CostKind;
use rust_scorer::ensemble::{EnsembleStats, score_from_creature_dir_ensemble};
use rust_scorer::sampling::SampleSpec;

/// Input floats per record in the accumulation fixture (the targets follow them).
const INPUTS: usize = 4;

/// Records per corpus file in end-to-end mode, so 10 M records never need one
/// giant buffer.
const FILE_RECORDS: usize = 1_000_000;

/// Global allocator that counts allocations and tracks live and peak bytes.
struct CountingAllocator;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);

fn note_alloc(size: usize) {
    ALLOCS.fetch_add(1, Relaxed);
    ALLOC_BYTES.fetch_add(size, Relaxed);
    let live = LIVE_BYTES.fetch_add(size, Relaxed) + size;
    PEAK_LIVE_BYTES.fetch_max(live, Relaxed);
}

// SAFETY: every method forwards to the System allocator with the caller's
// pointer and layout unchanged. The only added work is relaxed atomic counters,
// which cannot affect the validity of the memory handed back.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            note_alloc(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            note_alloc(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            ALLOC_BYTES.fetch_add(new_size, Relaxed);
            if new_size >= layout.size() {
                let grown = new_size - layout.size();
                let live = LIVE_BYTES.fetch_add(grown, Relaxed) + grown;
                PEAK_LIVE_BYTES.fetch_max(live, Relaxed);
            } else {
                LIVE_BYTES.fetch_sub(layout.size() - new_size, Relaxed);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Runs `f` and returns its value with the wall time in milliseconds, the
/// allocations it performed, the bytes they requested and the peak live bytes
/// above the level at entry.
fn measure<T>(f: impl FnOnce() -> T) -> (T, f64, usize, usize, usize) {
    let start_live = LIVE_BYTES.load(Relaxed);
    PEAK_LIVE_BYTES.store(start_live, Relaxed);
    ALLOCS.store(0, Relaxed);
    ALLOC_BYTES.store(0, Relaxed);
    let started = Instant::now();
    let value = f();
    let elapsed_ms = started.elapsed().as_secs_f64() * 1e3;
    let allocs = ALLOCS.load(Relaxed);
    let alloc_bytes = ALLOC_BYTES.load(Relaxed);
    let peak = PEAK_LIVE_BYTES.load(Relaxed).saturating_sub(start_live);
    (value, elapsed_ms, allocs, alloc_bytes, peak)
}

/// Allocation footprint of one timed run.
#[derive(Clone, Copy)]
struct Footprint {
    allocs: usize,
    alloc_bytes: usize,
    peak_live_bytes: usize,
}

/// Times `f` (dropping its result outside the timed region) and returns the
/// wall time with the footprint of that run.
fn timed_fold<T>(f: impl FnOnce() -> T) -> (f64, Footprint) {
    let (value, ms, allocs, alloc_bytes, peak_live_bytes) = measure(|| std::hint::black_box(f()));
    drop(value);
    (
        ms,
        Footprint {
            allocs,
            alloc_bytes,
            peak_live_bytes,
        },
    )
}

/// Summary of one variant's repeat timings, in milliseconds.
struct Timing {
    median: f64,
    min: f64,
    max: f64,
    stddev: f64,
    ci95: Option<(f64, f64)>,
}

/// Sorts `times` in place (via [`median_ms`]) and summarises them.
fn summarise(times: &mut [f64]) -> Timing {
    let median = median_ms(times);
    let n = times.len() as f64;
    let mean = times.iter().sum::<f64>() / n;
    let stddev = if times.len() > 1 {
        (times.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
    } else {
        0.0
    };
    Timing {
        median,
        min: times[0],
        max: times[times.len() - 1],
        stddev,
        ci95: median_ci95(times).map(|(lo, hi, _)| (lo, hi)),
    }
}

fn ci95_json(ci: Option<(f64, f64)>) -> Value {
    ci.map_or(Value::Null, |(lo, hi)| json!([lo, hi]))
}

fn stats_json(t: &Timing, records: usize, fp: Footprint) -> Value {
    json!({
        "median_ms": t.median,
        "min_ms": t.min,
        "max_ms": t.max,
        "stddev_ms": t.stddev,
        "ci95_ms": ci95_json(t.ci95),
        "records_per_sec": records as f64 / (t.median / 1e3),
        "allocs": fp.allocs,
        "alloc_bytes": fp.alloc_bytes,
        "peak_live_bytes": fp.peak_live_bytes,
    })
}

/// Packed records plus member outputs, generated once per `(members, records)`.
struct Fixture {
    outputs: usize,
    /// `records * (INPUTS + outputs)` floats; each record's targets follow its inputs.
    packed: Vec<f32>,
    /// `outs[a][r * outputs + j]`: member `a`'s output `j` for record `r`.
    outs: Vec<Vec<f32>>,
}

impl Fixture {
    fn new(members: usize, records: usize, outputs: usize, seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let stride = INPUTS + outputs;
        let mut packed = Vec::with_capacity(records * stride);
        for _ in 0..records * stride {
            packed.push(rng.range(-1.0, 1.0) as f32);
        }
        let mut outs = Vec::with_capacity(members);
        for _ in 0..members {
            let mut member = Vec::with_capacity(records * outputs);
            for _ in 0..records * outputs {
                member.push(rng.unit() as f32);
            }
            outs.push(member);
        }
        Self {
            outputs,
            packed,
            outs,
        }
    }

    fn records(&self) -> usize {
        self.packed.len() / (INPUTS + self.outputs)
    }

    fn targets(&self, r: usize) -> &[f32] {
        let stride = INPUTS + self.outputs;
        &self.packed[r * stride + INPUTS..(r + 1) * stride]
    }
}

/// The production partitioned fold with the pre-change accumulator.
fn fold_legacy(fx: &Fixture, threads: usize) -> LegacyEnsembleStats {
    let (n, m, outputs) = (fx.records(), fx.outs.len(), fx.outputs);
    let per = n.div_ceil(threads);
    let parts: Vec<LegacyEnsembleStats> = (0..threads)
        .into_par_iter()
        .map(|t| {
            let mut part = LegacyEnsembleStats::new(m, outputs);
            for r in (t * per).min(n)..((t + 1) * per).min(n) {
                part.add_record(fx.targets(r), |a, j| fx.outs[a][r * outputs + j]);
            }
            part
        })
        .collect();
    let mut total = LegacyEnsembleStats::new(m, outputs);
    for part in &parts {
        total.merge(part);
    }
    total
}

/// The production partitioned fold with the reused-scratch accumulator.
fn fold_reused(fx: &Fixture, threads: usize) -> EnsembleStats {
    let (n, m, outputs) = (fx.records(), fx.outs.len(), fx.outputs);
    let per = n.div_ceil(threads);
    let parts: Vec<EnsembleStats> = (0..threads)
        .into_par_iter()
        .map(|t| {
            let mut part = EnsembleStats::new(m, outputs);
            for r in (t * per).min(n)..((t + 1) * per).min(n) {
                part.add_record(fx.targets(r), |a, j| fx.outs[a][r * outputs + j]);
            }
            part
        })
        .collect();
    let mut total = EnsembleStats::new(m, outputs);
    for part in &parts {
        total.merge(part);
    }
    total
}

/// One `(members, records)` row of accumulation mode.
fn accumulation_row(cli: &Cli, m: usize, n: usize, threads: usize) -> Value {
    let threads = threads.max(1).min(n);
    eprintln!(
        "[accumulation] members={m} records={n} outputs={} threads={threads}",
        cli.outputs
    );
    let fx = Fixture::new(m, n, cli.outputs, cli.seed);

    let mut legacy_ms = Vec::with_capacity(cli.repeats);
    let mut reused_ms = Vec::with_capacity(cli.repeats);
    let mut legacy_fp = None;
    let mut reused_fp = None;
    for round in 0..cli.repeats {
        // Alternate which variant goes first so neither always pays for a cold
        // cache or a freshly grown heap.
        if round % 2 == 0 {
            let (ms, fp) = timed_fold(|| fold_legacy(&fx, threads));
            legacy_ms.push(ms);
            legacy_fp = Some(fp);
            let (ms, fp) = timed_fold(|| fold_reused(&fx, threads));
            reused_ms.push(ms);
            reused_fp = Some(fp);
        } else {
            let (ms, fp) = timed_fold(|| fold_reused(&fx, threads));
            reused_ms.push(ms);
            reused_fp = Some(fp);
            let (ms, fp) = timed_fold(|| fold_legacy(&fx, threads));
            legacy_ms.push(ms);
            legacy_fp = Some(fp);
        }
    }
    // `repeats >= 1` is validated up front, so both footprints are set.
    let (legacy_fp, reused_fp) = (
        legacy_fp.expect("repeats >= 1"),
        reused_fp.expect("repeats >= 1"),
    );
    let legacy_t = summarise(&mut legacy_ms);
    let reused_t = summarise(&mut reused_ms);

    json!({
        "bench": "accumulation",
        "members": m,
        "records": n,
        "outputs": cli.outputs,
        "threads": threads,
        "repeats": cli.repeats,
        "legacy": stats_json(&legacy_t, n, legacy_fp),
        "reused": stats_json(&reused_t, n, reused_fp),
        "median_speedup": legacy_t.median / reused_t.median,
    })
}

/// Writes `m` creatures and an `n`-record corpus into a fresh temporary
/// directory, then times `--ensemble mean` over them. Returns the row.
fn end_to_end_row(cli: &Cli, m: usize, n: usize) -> Result<Value, String> {
    eprintln!("[end-to-end] members={m} records={n}");
    let shape = LayeredShape::small(cli.seed);
    let dir = tempfile::TempDir::new().map_err(|e| format!("temporary directory: {e}"))?;
    let creatures = dir.path().join("creatures");
    let data = dir.path().join("data");
    fs::create_dir_all(&creatures).map_err(|e| format!("{}: {e}", creatures.display()))?;
    fs::create_dir_all(&data).map_err(|e| format!("{}: {e}", data.display()))?;

    for a in 0..m {
        let member = LayeredShape::small(cli.seed + a as u64);
        let path = creatures.join(format!("m{a:02}.json"));
        fs::write(&path, layered_creature(&member).to_json())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }

    let mut left = n;
    let mut file = 0_u64;
    while left > 0 {
        let take = left.min(FILE_RECORDS);
        let records = corpus(shape.inputs, shape.outputs, take, cli.seed + file);
        let path = data.join(format!("part-{file:02}.bin"));
        fs::write(&path, to_le_bytes(&records)).map_err(|e| format!("{}: {e}", path.display()))?;
        left -= take;
        file += 1;
    }

    let score = |dir_path: &Path, data_path: &Path| {
        score_from_creature_dir_ensemble(
            dir_path,
            data_path,
            CostKind::Mse.into(),
            &SampleSpec::full(),
            None,
        )
    };
    // Untimed warm-up; fails loud before any timing is taken.
    score(&creatures, &data).map_err(|e| format!("warm-up scoring failed: {e}"))?;

    let mut times = Vec::with_capacity(cli.repeats);
    let mut last = None;
    for _ in 0..cli.repeats {
        let (result, ms, allocs, alloc_bytes, peak_live_bytes) =
            measure(|| score(&creatures, &data));
        let (_, report) = result.map_err(|e| format!("timed scoring failed: {e}"))?;
        times.push(ms);
        last = Some((
            Footprint {
                allocs,
                alloc_bytes,
                peak_live_bytes,
            },
            report.ensemble_error,
        ));
    }
    let (fp, ensemble_error) = last.ok_or("--repeats must be at least 1")?;
    let t = summarise(&mut times);

    Ok(json!({
        "bench": "end_to_end",
        "members": m,
        "records": n,
        "repeats": cli.repeats,
        "median_ms": t.median,
        "min_ms": t.min,
        "max_ms": t.max,
        "stddev_ms": t.stddev,
        "ci95_ms": ci95_json(t.ci95),
        "records_per_sec": n as f64 / (t.median / 1e3),
        "allocs": fp.allocs,
        "alloc_bytes": fp.alloc_bytes,
        "peak_live_bytes": fp.peak_live_bytes,
        "ensemble_error": ensemble_error,
        "ensemble_error_bits": format!("{:016x}", ensemble_error.to_bits()),
    }))
}

/// Process-level facts: architecture, parallelism and peak RSS where readable.
fn host_row() -> Value {
    let vm_hwm_line = if cfg!(target_os = "linux") {
        fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find(|line| line.starts_with("VmHWM:"))
                    .map(|line| line.trim().to_string())
            })
    } else {
        None
    };
    json!({
        "bench": "host",
        "arch": std::env::consts::ARCH,
        "available_parallelism": std::thread::available_parallelism().ok().map(|n| n.get()),
        "vm_hwm_line": vm_hwm_line,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Mode {
    /// The statistics fold alone, legacy against reused scratch.
    Accumulation,
    /// `--ensemble mean` over a synthetic directory and corpus.
    EndToEnd,
    /// Both.
    All,
}

#[derive(Parser, Debug)]
#[command(name = "ensemble_bench")]
struct Cli {
    /// What to time: `accumulation`, `end-to-end` or `all`.
    #[arg(long, value_enum, default_value_t = Mode::All)]
    mode: Mode,

    /// Comma-separated member counts for the sweep.
    #[arg(long, value_delimiter = ',', default_value = "1,4,8,16,32")]
    members: Vec<usize>,

    /// Comma-separated record counts for the sweep.
    #[arg(
        long,
        value_delimiter = ',',
        default_value = "1000,10000,100000,1000000"
    )]
    records: Vec<usize>,

    /// Records in the extra small-ensemble run; `0` disables it.
    #[arg(long, default_value_t = 10_000_000)]
    large_records: usize,

    /// Members in the extra small-ensemble run.
    #[arg(long, default_value_t = 4)]
    large_members: usize,

    /// Outputs per record (accumulation mode).
    #[arg(long, default_value_t = 1)]
    outputs: usize,

    /// Timed repetitions per variant; at least 6 are needed for a 95 % interval.
    #[arg(long, default_value_t = 7)]
    repeats: usize,

    /// Partitions for the accumulation fold; defaults to the rayon pool size.
    #[arg(long)]
    threads: Option<usize>,

    /// Fixture seed.
    #[arg(long, default_value_t = 707)]
    seed: u64,
}

fn validate(cli: &Cli) -> Result<(), String> {
    if cli.repeats == 0 {
        return Err("--repeats must be at least 1".into());
    }
    if cli.outputs == 0 {
        return Err("--outputs must be at least 1".into());
    }
    if cli.members.is_empty() || cli.members.contains(&0) {
        return Err("--members must be a non-empty list of counts of at least 1".into());
    }
    if cli.records.is_empty() || cli.records.contains(&0) {
        return Err("--records must be a non-empty list of counts of at least 1".into());
    }
    if cli.large_records > 0 && cli.large_members == 0 {
        return Err("--large-members must be at least 1 when --large-records is non-zero".into());
    }
    Ok(())
}

/// Every `(members, records)` pair of the sweep, then the large run if enabled.
fn configs(cli: &Cli) -> Vec<(usize, usize)> {
    let mut pairs: Vec<(usize, usize)> = cli
        .members
        .iter()
        .flat_map(|&m| cli.records.iter().map(move |&n| (m, n)))
        .collect();
    if cli.large_records > 0 {
        pairs.push((cli.large_members, cli.large_records));
    }
    pairs
}

fn run(cli: &Cli) -> Result<(), String> {
    validate(cli)?;
    let threads = cli
        .threads
        .unwrap_or_else(rayon::current_num_threads)
        .max(1);
    let pairs = configs(cli);
    if matches!(cli.mode, Mode::Accumulation | Mode::All) {
        for &(m, n) in &pairs {
            println!("{}", accumulation_row(cli, m, n, threads));
        }
    }
    if matches!(cli.mode, Mode::EndToEnd | Mode::All) {
        for &(m, n) in &pairs {
            println!("{}", end_to_end_row(cli, m, n)?);
        }
    }
    println!("{}", host_row());
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
