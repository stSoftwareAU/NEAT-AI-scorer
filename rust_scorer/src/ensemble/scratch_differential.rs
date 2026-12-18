//! Issue #707 differential tests — the reused-scratch accumulator against the
//! pre-change one, bit for bit; plus the allocation-count check.
//!
//! The oracle is `LegacyEnsembleStats`, a verbatim copy of the accumulator as
//! it stood before Issue #707 (`ensemble_bench/legacy.rs`). Both sides are
//! folded the way `score_from_creature_dir_ensemble` folds a chunk: records
//! split into Rayon partitions, one statistics value per partition, merged into
//! the running total in partition order. The counting global allocator below
//! is test-only (this module is `#[cfg(test)]`) and tallies per thread, so
//! parallel tests do not see each other's allocations.

#[path = "../bin/ensemble_bench/legacy.rs"]
mod legacy;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use legacy::LegacyEnsembleStats;
use rayon::prelude::*;

use super::EnsembleStats;
use crate::cohort_fixture::SplitMix64;

thread_local! {
    /// Allocations (`alloc`, `alloc_zeroed`, `realloc`) made on this thread.
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
}

/// Forwards every request to the system allocator, counting the allocating
/// ones on the calling thread.
struct CountingAllocator;

// SAFETY: every method forwards its arguments to `System` unchanged and
// returns its result unchanged; the only addition is a thread-local counter
// bump, which never touches allocator state and never allocates.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which is
        // forwarded verbatim to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: as for `alloc`, the layout contract is forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: `ptr` came from this allocator (which is `System`) with
        // `layout`, as `GlobalAlloc::realloc` requires; it is forwarded unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` are exactly those `System` returned and
        // was given, as `GlobalAlloc::dealloc` requires.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Count one allocation on this thread. `try_with` so that an allocation made
/// while the thread-local is being torn down is ignored rather than panicking.
fn bump() {
    let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
}

/// Number of allocations `f` makes on the calling thread.
fn allocs_during(f: impl FnOnce()) -> u64 {
    let before = ALLOCS.with(Cell::get);
    f();
    ALLOCS.with(Cell::get) - before
}

/// Input columns per record in every fixture here.
const INPUTS: usize = 4;

/// Record counts folded one after another into a single running total.
const CHUNKS: [usize; 6] = [1, 7, 64, 3, 129, 50];

/// Packed records (`[inputs…, targets…]`, `records` of them) and the outputs
/// of `members` members (`outs[a][r * outputs + j]`), all drawn from SplitMix64
/// in `[-2, 2)`, so every member differs from every other.
fn chunk(
    seed: u64,
    members: usize,
    inputs: usize,
    outputs: usize,
    records: usize,
) -> (Vec<f32>, Vec<Vec<f32>>) {
    let mut rng = SplitMix64::new(seed);
    let vpr = inputs + outputs;
    let floats: Vec<f32> = (0..records * vpr)
        .map(|_| rng.range(-2.0, 2.0) as f32)
        .collect();
    let outs: Vec<Vec<f32>> = (0..members)
        .map(|_| {
            (0..records * outputs)
                .map(|_| rng.range(-2.0, 2.0) as f32)
                .collect()
        })
        .collect();
    (floats, outs)
}

/// Folds `floats`/`outs` into `total` the way `score_from_creature_dir_ensemble`
/// does: the records are split into `min(threads, records)` contiguous ranges,
/// each folded into its own `EnsembleStats` on a pool of `threads` threads, and
/// the partials are merged into `total` in range order.
fn fold_new(
    total: &mut EnsembleStats,
    floats: &[f32],
    outs: &[Vec<f32>],
    inputs: usize,
    outputs: usize,
    threads: usize,
) {
    let members = outs.len();
    let vpr = inputs + outputs;
    let n_records = floats.len() / vpr;
    let partitions = threads.max(1).min(n_records);
    let per = n_records.div_ceil(partitions);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .unwrap();
    let partials = pool.install(|| {
        (0..partitions)
            .into_par_iter()
            .map(|t| {
                let mut part = EnsembleStats::new(members, outputs);
                for r in t * per..((t + 1) * per).min(n_records) {
                    part.add_record(&floats[r * vpr + inputs..(r + 1) * vpr], |a, j| {
                        outs[a][r * outputs + j]
                    });
                }
                part
            })
            .collect::<Vec<_>>()
    });
    for p in &partials {
        total.merge(p);
    }
}

/// `fold_new` for the pre-change accumulator: the same partitioning, pool and
/// merge order, so the two totals can only differ if the arithmetic does.
fn fold_old(
    total: &mut LegacyEnsembleStats,
    floats: &[f32],
    outs: &[Vec<f32>],
    inputs: usize,
    outputs: usize,
    threads: usize,
) {
    let members = outs.len();
    let vpr = inputs + outputs;
    let n_records = floats.len() / vpr;
    let partitions = threads.max(1).min(n_records);
    let per = n_records.div_ceil(partitions);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .unwrap();
    let partials = pool.install(|| {
        (0..partitions)
            .into_par_iter()
            .map(|t| {
                let mut part = LegacyEnsembleStats::new(members, outputs);
                for r in t * per..((t + 1) * per).min(n_records) {
                    part.add_record(&floats[r * vpr + inputs..(r + 1) * vpr], |a, j| {
                        outs[a][r * outputs + j]
                    });
                }
                part
            })
            .collect::<Vec<_>>()
    });
    for p in &partials {
        total.merge(p);
    }
}

/// Asserts that the reused-scratch statistics equal the pre-change ones, field
/// by field, with every `f64` compared through `to_bits`.
fn assert_same(new: &EnsembleStats, old: &LegacyEnsembleStats, ctx: &str) {
    assert_eq!(new.members, old.members, "{ctx}: members");
    assert_eq!(new.outputs, old.outputs, "{ctx}: outputs");
    assert_eq!(new.records, old.records, "{ctx}: records");
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
    assert_eq!(
        bits(&new.target_sq),
        bits(&old.target_sq),
        "{ctx}: target_sq"
    );
    assert_eq!(bits(&new.cross), bits(&old.cross), "{ctx}: cross");
    assert_eq!(bits(&new.gram), bits(&old.gram), "{ctx}: gram");
}

/// The pre-change statistics as an `EnsembleStats`, so the shared `report`
/// arithmetic can be run on the oracle's numbers.
fn as_stats(old: &LegacyEnsembleStats) -> EnsembleStats {
    EnsembleStats {
        members: old.members,
        outputs: old.outputs,
        records: old.records,
        target_sq: old.target_sq.clone(),
        cross: old.cross.clone(),
        gram: old.gram.clone(),
        scratch: vec![0.0; old.members],
    }
}

/// Asserts that `report` agrees between the reused-scratch statistics and the
/// pre-change ones for every `top_k` shape: all members, `Some(0)`, each
/// `Some(1..=m)` and `Some(m + 1)`. Successful reports must match on every
/// field, floats by bit pattern; errors must match as strings.
fn assert_reports_same(
    new: &EnsembleStats,
    old: &LegacyEnsembleStats,
    member_errors: &[(String, f64)],
) {
    let m = old.members;
    let oracle = as_stats(old);
    let mut tops: Vec<Option<usize>> = vec![None, Some(0), Some(m + 1)];
    tops.extend((1..=m).map(Some));
    for top_k in tops {
        match (
            new.report(member_errors, top_k),
            oracle.report(member_errors, top_k),
        ) {
            (Ok(g), Ok(w)) => {
                assert_eq!(g.method, w.method, "top_k={top_k:?}: method");
                assert_eq!(g.members, w.members, "top_k={top_k:?}: members");
                assert_eq!(g.member_keys, w.member_keys, "top_k={top_k:?}: member_keys");
                assert_eq!(
                    g.beats_best_member, w.beats_best_member,
                    "top_k={top_k:?}: beats_best_member"
                );
                let floats = [
                    (
                        "mean_member_error",
                        g.mean_member_error,
                        w.mean_member_error,
                    ),
                    ("ensemble_error", g.ensemble_error, w.ensemble_error),
                    ("ambiguity", g.ambiguity, w.ambiguity),
                    (
                        "best_member_error",
                        g.best_member_error,
                        w.best_member_error,
                    ),
                ];
                for (name, x, y) in floats {
                    assert_eq!(x.to_bits(), y.to_bits(), "top_k={top_k:?}: {name}");
                }
            }
            (Err(g), Err(w)) => assert_eq!(g, w, "top_k={top_k:?}: error text"),
            (g, w) => panic!("top_k={top_k:?}: reused-scratch {g:?} but pre-change {w:?}"),
        }
    }
}

/// Each member's own error over the whole fixture: the mean over records and
/// outputs of `f64::from(t - o)²`, with the `f32` difference taken first, keyed
/// `m00`, `m01`, … as the fixtures in this module name them.
fn member_errors(
    floats: &[f32],
    outs: &[Vec<f32>],
    inputs: usize,
    outputs: usize,
) -> Vec<(String, f64)> {
    let vpr = inputs + outputs;
    let n_records = floats.len() / vpr;
    outs.iter()
        .enumerate()
        .map(|(a, o)| {
            let mut sum = 0.0_f64;
            for r in 0..n_records {
                for j in 0..outputs {
                    let t = floats[r * vpr + inputs + j];
                    sum += f64::from(t - o[r * outputs + j]).powi(2);
                }
            }
            (format!("m{a:02}"), sum / (n_records * outputs) as f64)
        })
        .collect()
}

/// The reused-scratch accumulator folds the same records to the same bits as
/// the pre-change one, across member counts, output counts, partition counts
/// and uneven chunk sizes, and its reports match after every chunk's worth of
/// records.
#[test]
fn reused_scratch_matches_the_pre_change_accumulator_bit_for_bit() {
    for members in [1, 2, 5, 17] {
        for outputs in [1, 3] {
            for threads in [1, 3, 8] {
                let mut new = EnsembleStats::new(members, outputs);
                let mut old = LegacyEnsembleStats::new(members, outputs);
                let mut all_floats: Vec<f32> = Vec::new();
                let mut all_outs: Vec<Vec<f32>> = vec![Vec::new(); members];
                for (i, &records) in CHUNKS.iter().enumerate() {
                    let seed = (members as u64) * 100_000
                        + (outputs as u64) * 10_000
                        + (threads as u64) * 1_000
                        + i as u64;
                    let (floats, outs) = chunk(seed, members, INPUTS, outputs, records);
                    fold_new(&mut new, &floats, &outs, INPUTS, outputs, threads);
                    fold_old(&mut old, &floats, &outs, INPUTS, outputs, threads);
                    assert_same(
                        &new,
                        &old,
                        &format!("members={members} outputs={outputs} threads={threads} chunk={i}"),
                    );
                    all_floats.extend_from_slice(&floats);
                    for (acc, o) in all_outs.iter_mut().zip(&outs) {
                        acc.extend_from_slice(o);
                    }
                }
                let errs = member_errors(&all_floats, &all_outs, INPUTS, outputs);
                assert_reports_same(&new, &old, &errs);
            }
        }
    }
}

/// Ties in member error rank by key, identically in both accumulators: five
/// members with constant outputs whose errors are 0.25, 0.0625, 0.0625, 0.25
/// and 1.0, keyed `d`, `c`, `a`, `b`, `e`, folded over two partitions.
#[test]
fn top_k_ties_rank_by_key_identically() {
    let outputs = 1;
    let records = 4;
    let floats = vec![0.0_f32; records * (INPUTS + outputs)];
    let constants = [0.5_f32, 0.25, 0.25, 0.5, 1.0];
    let keys = ["d", "c", "a", "b", "e"];
    let outs: Vec<Vec<f32>> = constants
        .iter()
        .map(|&c| vec![c; records * outputs])
        .collect();
    // Targets are all 0.0, so each member's error is (0 − c)² in f32 first.
    let errs: Vec<(String, f64)> = keys
        .iter()
        .zip(&constants)
        .map(|(k, &c)| (k.to_string(), f64::from(0.0_f32 - c).powi(2)))
        .collect();
    assert_eq!(
        errs.iter().map(|e| e.1).collect::<Vec<_>>(),
        [0.25, 0.0625, 0.0625, 0.25, 1.0]
    );

    let mut new = EnsembleStats::new(constants.len(), outputs);
    let mut old = LegacyEnsembleStats::new(constants.len(), outputs);
    fold_new(&mut new, &floats, &outs, INPUTS, outputs, 2);
    fold_old(&mut old, &floats, &outs, INPUTS, outputs, 2);
    assert_same(&new, &old, "ties");
    assert_reports_same(&new, &old, &errs);

    let order =
        |top_k: Option<usize>| -> Vec<String> { new.report(&errs, top_k).unwrap().member_keys };
    assert_eq!(order(None), ["a", "c", "b", "d", "e"]);
    assert_eq!(order(Some(2)), ["a", "c"]);
    assert_eq!(order(Some(3)), ["a", "c", "b"]);
}

/// Within one partition the reused scratch row makes no allocation per record:
/// the allocations of a whole partition (`new` plus `n` records) do not change
/// between 16 and 4096 records, and the `n` `add_record` calls on a pre-built
/// accumulator allocate nothing. The pre-change accumulator is the positive
/// control: its `n` calls allocate exactly `n` times, so the counter does see
/// per-record allocations.
#[test]
fn allocations_no_longer_scale_with_records_within_a_partition() {
    const MEMBERS: usize = 5;
    const OUTPUTS: usize = 3;
    let vpr = INPUTS + OUTPUTS;
    let mut whole_partition = Vec::new();
    for records in [16_usize, 4096] {
        // Fixture data is built before anything is measured.
        let (floats, outs) = chunk(7_000 + records as u64, MEMBERS, INPUTS, OUTPUTS, records);

        let whole = allocs_during(|| {
            let mut part = EnsembleStats::new(MEMBERS, OUTPUTS);
            for r in 0..records {
                part.add_record(&floats[r * vpr + INPUTS..(r + 1) * vpr], |a, j| {
                    outs[a][r * OUTPUTS + j]
                });
            }
            std::hint::black_box(part);
        });
        whole_partition.push(whole);

        let mut prebuilt = EnsembleStats::new(MEMBERS, OUTPUTS);
        let per_record = allocs_during(|| {
            for r in 0..records {
                prebuilt.add_record(&floats[r * vpr + INPUTS..(r + 1) * vpr], |a, j| {
                    outs[a][r * OUTPUTS + j]
                });
            }
        });
        assert_eq!(
            per_record, 0,
            "records={records}: reused-scratch add_record allocated {per_record} times"
        );

        let mut legacy = LegacyEnsembleStats::new(MEMBERS, OUTPUTS);
        let legacy_per_record = allocs_during(|| {
            for r in 0..records {
                legacy.add_record(&floats[r * vpr + INPUTS..(r + 1) * vpr], |a, j| {
                    outs[a][r * OUTPUTS + j]
                });
            }
        });
        assert_eq!(
            legacy_per_record, records as u64,
            "records={records}: the pre-change control should allocate once per record"
        );
    }
    assert_eq!(
        whole_partition[0], whole_partition[1],
        "a whole partition's allocations grew with the record count: 16 records -> {}, 4096 records -> {}",
        whole_partition[0], whole_partition[1]
    );
}
