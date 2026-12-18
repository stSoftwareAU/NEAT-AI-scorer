//! Pre-change ensemble accumulator — Issue #707.
//!
//! A verbatim copy of `EnsembleStats::new` / `add_record` / `merge` as they
//! stood before Issue #707, when `add_record` built a fresh `m`-element
//! `Vec<f64>` for every record. `ensemble_bench` times it against the
//! reused-scratch accumulator, and the differential tests in
//! `rust_scorer/src/ensemble/scratch_differential.rs` include it as their
//! oracle. Do not optimise it: its value is that it is the old arithmetic.

// Each includer uses a different subset (the bench never reads the fields).
#![allow(dead_code)]

/// Pre-change sufficient statistics of squared error for every member subset.
#[derive(Debug, Clone)]
pub struct LegacyEnsembleStats {
    /// Number of members.
    pub members: usize,
    /// Number of outputs per record.
    pub outputs: usize,
    /// Number of records folded so far.
    pub records: usize,
    /// `target_sq[j] = Σ t_j²`.
    pub target_sq: Vec<f64>,
    /// `cross[j * members + a] = Σ t_j · o_{a,j}`.
    pub cross: Vec<f64>,
    /// `gram[(j * members + a) * members + b] = Σ o_{a,j} · o_{b,j}`.
    pub gram: Vec<f64>,
}

impl LegacyEnsembleStats {
    /// Empty statistics for `members` members with `outputs` outputs.
    #[must_use]
    pub fn new(members: usize, outputs: usize) -> Self {
        Self {
            members,
            outputs,
            records: 0,
            target_sq: vec![0.0; outputs],
            cross: vec![0.0; outputs * members],
            gram: vec![0.0; outputs * members * members],
        }
    }

    /// Fold one record: `targets[j]` and `output(a, j)` for member `a`.
    pub fn add_record(&mut self, targets: &[f32], output: impl Fn(usize, usize) -> f32) {
        let m = self.members;
        let mut o = vec![0.0_f64; m];
        for (j, &t) in targets.iter().enumerate().take(self.outputs) {
            let t = f64::from(t);
            self.target_sq[j] += t * t;
            for (a, slot) in o.iter_mut().enumerate() {
                *slot = f64::from(output(a, j));
            }
            let cross = &mut self.cross[j * m..(j + 1) * m];
            for (c, &oa) in cross.iter_mut().zip(&o) {
                *c += t * oa;
            }
            let gram = &mut self.gram[j * m * m..(j + 1) * m * m];
            for (a, &oa) in o.iter().enumerate() {
                let row = &mut gram[a * m..(a + 1) * m];
                for (g, &ob) in row.iter_mut().zip(&o) {
                    *g += oa * ob;
                }
            }
        }
        self.records += 1;
    }

    /// Merge statistics gathered over a disjoint set of records.
    pub fn merge(&mut self, other: &Self) {
        assert_eq!((self.members, self.outputs), (other.members, other.outputs));
        self.records += other.records;
        for (a, b) in self.target_sq.iter_mut().zip(&other.target_sq) {
            *a += b;
        }
        for (a, b) in self.cross.iter_mut().zip(&other.cross) {
            *a += b;
        }
        for (a, b) in self.gram.iter_mut().zip(&other.gram) {
            *a += b;
        }
    }
}
