//! Cost-function selector for `rust_scorer` (Issues #120, #121).
//!
//! Adds a `--cost <NAME>` CLI flag that accepts the NEAT-AI built-in cost
//! names exactly as they appear in the TypeScript `BUILT_IN_COST_NAMES`
//! tuple (see `NEAT-AI/src/Costs.ts`), including `RMSE` — synced into that
//! tuple under Issue #340 (`stSoftwareAU/NEAT-AI#3341`) so `costName: "RMSE"`
//! validates upstream and flows through `NeatOptions.costName` unchanged. The
//! flag defaults to `MSE`, which preserves the current scoring behaviour.
//! Issue #121 wires the selector
//! through to the per-chunk dispatch helper [`accumulate_cost_sum`] so the
//! fused/streaming CPU paths in `stream_score.rs` and `multi_score.rs`
//! actually compute the requested loss.
//!
//! KISS: there is **no** environment-variable override. Unknown values are
//! rejected at the clap layer with a non-zero exit and a stderr message
//! listing the supported set.
//!
//! Issue #502: parsing is clap's [`ValueEnum`] derive and nothing else. The
//! hand-rolled `CostKind::from_cli` parser (and its `InvalidCostName` error)
//! became dead after the Issue #475 restructure wired `--cost` to
//! `#[arg(long, value_enum, …)]`, and has been removed — the tests that pinned
//! the upstream cost-name parity now exercise `CostKind::from_str`, the parser
//! production actually uses.
//!
//! Output weights: [`Cost`] pairs a [`CostKind`] with optional per-output
//! weights (`--output-weights`). Weighted `MSE`/`RMSE` multiply each output's
//! squared error by its weight before the mean over outputs, for creatures
//! whose outputs sit on very different scales (one forecast per horizon). The
//! maths is neat-core's [`neat_core::weighted_mse_sum_batch_packed`]; the GPU
//! kernels have no per-output weights, so a weighted cost always runs on CPU.

use std::fmt;

#[cfg(feature = "cli")]
use clap::ValueEnum;
use neat_core::network::CompiledNetwork;

/// Built-in NEAT-AI cost function selector.
///
/// The rendered names must match the TypeScript `BUILT_IN_COST_NAMES`
/// strings exactly so callers can pass `costName` through unchanged from
/// the upstream config (`NeatOptions.costName`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "cli", derive(ValueEnum))]
pub enum CostKind {
    /// Mean Squared Error — current (and default) scoring path.
    #[default]
    #[cfg_attr(feature = "cli", value(name = "MSE"))]
    Mse,
    /// Root Mean Squared Error (Issue #339). Reuses the MSE squared-error
    /// sum unchanged and differs only in a host-side `sqrt` at finalisation
    /// (see [`CostKind::finalise_mean`]), so it runs on the GPU MSE kernel at
    /// full MSE speed with no new kernel. `sqrt` is monotonic, so the creature
    /// ordering matches [`CostKind::Mse`]; the reported score differs — it is
    /// in the target's own units.
    #[cfg_attr(feature = "cli", value(name = "RMSE"))]
    Rmse,
    /// Mean Absolute Error.
    #[cfg_attr(feature = "cli", value(name = "MAE"))]
    Mae,
    /// Mean Absolute Percentage Error.
    #[cfg_attr(feature = "cli", value(name = "MAPE"))]
    Mape,
    /// Mean Squared Logarithmic Error.
    #[cfg_attr(feature = "cli", value(name = "MSLE"))]
    Msle,
    /// Hinge loss (margin classifiers).
    #[cfg_attr(feature = "cli", value(name = "HINGE"))]
    Hinge,
    /// Cross-entropy (probabilistic classifiers).
    #[cfg_attr(feature = "cli", value(name = "CROSS_ENTROPY"))]
    CrossEntropy,
    /// Categorical error (multi-class top-1 mismatch).
    #[cfg_attr(feature = "cli", value(name = "CATEGORICAL_ERROR"))]
    CategoricalError,
}

impl CostKind {
    /// Every built-in cost, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::Mse,
        Self::Rmse,
        Self::Mae,
        Self::Mape,
        Self::Msle,
        Self::Hinge,
        Self::CrossEntropy,
        Self::CategoricalError,
    ];

    /// The cost called `name`, or `None` when no built-in cost has that name.
    ///
    /// For callers of the library, which have the name NEAT-AI's options carry
    /// (`costName`). The command line parses `--cost` with clap instead.
    ///
    /// # Examples
    ///
    /// ```
    /// use rust_scorer::cost::CostKind;
    /// assert_eq!(CostKind::from_name("MAPE"), Some(CostKind::Mape));
    /// assert_eq!(CostKind::from_name("mape"), None);
    /// ```
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// Stable serialised label as a `&'static str`. Matches the TypeScript
    /// `BUILT_IN_COST_NAMES` strings exactly. Used both by tests/benches and
    /// by Issue #121's `costName` JSON field on `ScoreResult`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rust_scorer::cost::CostKind;
    /// assert_eq!(CostKind::Mse.as_str(), "MSE");
    /// assert_eq!(CostKind::CrossEntropy.as_str(), "CROSS_ENTROPY");
    /// ```
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mse => "MSE",
            Self::Rmse => "RMSE",
            Self::Mae => "MAE",
            Self::Mape => "MAPE",
            Self::Msle => "MSLE",
            Self::Hinge => "HINGE",
            Self::CrossEntropy => "CROSS_ENTROPY",
            Self::CategoricalError => "CATEGORICAL_ERROR",
        }
    }
}

impl CostKind {
    /// Issue #121 / #339 / #316: which costs the batched + scratch GPU kernels
    /// can service. [`CostKind::Mse`], [`CostKind::Rmse`] and [`CostKind::Mae`]
    /// today. MSE and RMSE share the squared-error sum (RMSE only adds a
    /// host-side `sqrt` at finalisation, see [`CostKind::finalise_mean`]); MAE
    /// (Issue #316) reuses the same forward pass and accumulates the absolute
    /// error per record instead, selected inside the kernel via
    /// [`CostKind::gpu_error_code`]. Every other cost forces a CPU fallback (or
    /// a hard error under `--gpu on`).
    ///
    /// # Examples
    ///
    /// ```
    /// use rust_scorer::cost::CostKind;
    /// assert!(CostKind::Mse.gpu_supported());
    /// assert!(CostKind::Rmse.gpu_supported());
    /// assert!(CostKind::Mae.gpu_supported());
    /// assert!(!CostKind::Mape.gpu_supported());
    /// ```
    pub const fn gpu_supported(self) -> bool {
        matches!(self, Self::Mse | Self::Rmse | Self::Mae)
    }

    /// Per-record error mode the GPU kernels apply, encoded for the shader
    /// `Header.cost_kind` field (Issue #316).
    ///
    /// The batched and scratch kernels run one shared forward pass and then
    /// reduce a per-record loss. `0` accumulates the **squared** error — used by
    /// [`CostKind::Mse`] and [`CostKind::Rmse`], which share the squared-error
    /// sum. `1` accumulates the **absolute** error — used by [`CostKind::Mae`].
    /// Every other (non-GPU) cost maps to `0` but never reaches the GPU runner,
    /// which is gated by [`CostKind::gpu_supported`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rust_scorer::cost::CostKind;
    /// assert_eq!(CostKind::Mse.gpu_error_code(), 0);
    /// assert_eq!(CostKind::Rmse.gpu_error_code(), 0);
    /// assert_eq!(CostKind::Mae.gpu_error_code(), 1);
    /// ```
    pub const fn gpu_error_code(self) -> u32 {
        match self {
            Self::Mae => 1,
            _ => 0,
        }
    }

    /// Finalise an accumulated per-record error sum into the mean loss the
    /// scorer reports (Issue #339).
    ///
    /// Every scoring site accumulates the un-normalised loss sum over records
    /// (see [`accumulate_cost_sum`]) and then divides by the record count.
    /// [`CostKind::Rmse`] additionally takes the square root of that mean — it
    /// reuses the MSE squared-error sum unchanged and differs only in this
    /// host-side finalisation. Centralising the division (and the optional
    /// `sqrt`) keeps the three finalisation sites — the single-creature path in
    /// `cli.rs` and the CPU and GPU creature-directory paths in
    /// `multi_score.rs` — in lock-step so RMSE cannot silently report MSE-scale
    /// numbers on one path.
    ///
    /// `record_count` must be non-zero; every call site rejects a zero-record
    /// creature before finalising, so this helper does not re-guard the divide.
    ///
    /// # Examples
    ///
    /// ```
    /// use rust_scorer::cost::CostKind;
    /// // MSE reports the plain mean; RMSE reports its square root.
    /// assert_eq!(CostKind::Mse.finalise_mean(8.0, 2), 4.0);
    /// assert_eq!(CostKind::Rmse.finalise_mean(8.0, 2), 2.0);
    /// ```
    pub fn finalise_mean(self, error_sum: f64, record_count: usize) -> f64 {
        let mean = error_sum / record_count as f64;
        match self {
            Self::Rmse => mean.sqrt(),
            _ => mean,
        }
    }
}

/// The cost a run scores with: a [`CostKind`] plus optional per-output
/// weights.
///
/// Every scoring path threads this `Copy` value instead of a bare
/// [`CostKind`], so output weights reach the per-chunk dispatch
/// ([`accumulate_cost_sum`]) on every path without global state. Weights are
/// `&'static` because a run's cost is fixed for its whole life: the CLI leaks
/// the parsed list once.
///
/// # Examples
///
/// ```
/// use rust_scorer::cost::{Cost, CostKind};
/// static WEIGHTS: [f32; 2] = [2.0, 0.25];
/// let plain = Cost::from(CostKind::Mse);
/// let weighted = Cost::weighted(CostKind::Mse, &WEIGHTS).unwrap();
/// assert_eq!(weighted.as_str(), plain.as_str());
/// assert!(plain.gpu_supported() && !weighted.gpu_supported());
/// assert!(Cost::weighted(CostKind::Mae, &WEIGHTS).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cost {
    kind: CostKind,
    output_weights: Option<&'static [f32]>,
}

impl From<CostKind> for Cost {
    fn from(kind: CostKind) -> Self {
        Self {
            kind,
            output_weights: None,
        }
    }
}

impl Cost {
    /// `kind` with one weight per output.
    ///
    /// # Errors
    ///
    /// When `kind` is not [`CostKind::Mse`] or [`CostKind::Rmse`] (weights
    /// scale squared error), or a weight is not a positive, finite number.
    /// Whether there is one weight per output is checked once the creature's
    /// output count is known, by [`accumulate_cost_sum`].
    pub fn weighted(kind: CostKind, output_weights: &'static [f32]) -> Result<Self, String> {
        check_output_weights(kind, output_weights)?;
        Ok(Self {
            kind,
            output_weights: Some(output_weights),
        })
    }

    /// The cost function.
    pub const fn kind(self) -> CostKind {
        self.kind
    }

    /// The per-output weights, when set.
    pub const fn output_weights(self) -> Option<&'static [f32]> {
        self.output_weights
    }

    /// The cost's name ([`CostKind::as_str`]); weights do not change it.
    pub const fn as_str(self) -> &'static str {
        self.kind.as_str()
    }

    /// Whether the GPU kernels can score this cost: [`CostKind::gpu_supported`]
    /// and no output weights (the kernels have none).
    pub const fn gpu_supported(self) -> bool {
        self.kind.gpu_supported() && self.output_weights.is_none()
    }

    /// See [`CostKind::gpu_error_code`].
    pub const fn gpu_error_code(self) -> u32 {
        self.kind.gpu_error_code()
    }

    /// See [`CostKind::finalise_mean`]; weights do not change finalisation.
    pub fn finalise_mean(self, error_sum: f64, record_count: usize) -> f64 {
        self.kind.finalise_mean(error_sum, record_count)
    }
}

/// Refuse output weights that `kind` can't use or that are not positive, finite
/// numbers. Their count is checked by [`cost_sum`], which knows the outputs.
pub(crate) fn check_output_weights(kind: CostKind, output_weights: &[f32]) -> Result<(), String> {
    if !matches!(kind, CostKind::Mse | CostKind::Rmse) {
        return Err(format!(
            "output weights need cost MSE or RMSE; got {}",
            kind.as_str()
        ));
    }
    if output_weights.is_empty() {
        return Err("output weights need at least one weight".to_string());
    }
    neat_core::validate_output_weights(output_weights, output_weights.len())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The cost's name, plus "with output weights" when weighted — for messages.
impl fmt::Display for Cost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())?;
        if self.output_weights.is_some() {
            f.write_str(" with output weights")?;
        }
        Ok(())
    }
}

/// Issue #121 — per-chunk cost dispatch.
///
/// Routes a packed `[inputs..., targets...]` chunk to the matching
/// `*_sum_batch_packed` helper in `neat_core::loss`. The fused streaming
/// path and the multi-creature directory path both call into this single
/// dispatch site so adding a future cost is a one-line change here.
///
/// Returns `Ok(sum)` — the un-normalised loss sum over every record in
/// `chunk`. As of Issue #134 every built-in cost name dispatches; the
/// `Result` return type is retained so future costs that need to surface
/// a setup error (e.g. a kernel-only cost on the CPU path) can do so
/// without churning every call site.
///
/// Returns `Err` when `chunk`'s float length is not a whole multiple of the
/// `input_size + num_outputs` record stride (a malformed packed chunk), or
/// when `cost` carries output weights that are not one per output.
///
/// With output weights ([`Cost::weighted`]) the sum is neat-core's
/// [`neat_core::weighted_mse_sum_batch_packed`]. This is the one place every
/// scoring path learns the creature's output count against the weights, so
/// a wrong count fails here — on the first chunk — whichever path runs.
///
/// # Examples
///
/// ```
/// use rust_scorer::cost::{CostKind, accumulate_cost_sum};
/// use neat_core::creature::{CreatureExport, NeuronExport, SynapseExport, compile_creature};
///
/// // A trivial forward-only creature: one input wired straight to one output.
/// let creature = CreatureExport {
///     input: 1,
///     output: 1,
///     neurons: vec![NeuronExport {
///         id: None,
///         neuron_type: "output".to_string(),
///         uuid: "output-0".to_string(),
///         bias: 0.0,
///         squash: Some("IDENTITY".to_string()),
///         ..Default::default()
///     }],
///     synapses: vec![SynapseExport {
///         from_uuid: "input-0".to_string(),
///         to_uuid: "output-0".to_string(),
///         weight: 1.0,
///         synapse_type: None,
///         ..Default::default()
///     }],
///     semantic_version: Some("4.0.0".to_string()),
///     forward_only: true,
///     memetic: None,
/// };
/// let mut network = compile_creature(&creature).unwrap();
///
/// // One packed record `[input, target]`; MSE sum is finite and non-negative.
/// let sum = accumulate_cost_sum(CostKind::Mse.into(), &mut network, &[0.5, 0.5], 1, 1, true).unwrap();
/// assert!(sum.is_finite() && sum >= 0.0);
///
/// // A chunk length that is not a whole multiple of the 2-value stride errors.
/// assert!(accumulate_cost_sum(CostKind::Mse.into(), &mut network, &[0.5], 1, 1, true).is_err());
/// ```
pub fn accumulate_cost_sum(
    cost: Cost,
    network: &mut CompiledNetwork,
    chunk: &[f32],
    input_size: usize,
    num_outputs: usize,
    forward_only: bool,
) -> Result<f64, String> {
    cost_sum(
        cost.kind(),
        cost.output_weights(),
        network,
        chunk,
        input_size,
        num_outputs,
        forward_only,
    )
}

/// [`accumulate_cost_sum`] for weights that need not live as long as the
/// program, which is what a caller of the library has.
pub(crate) fn cost_sum(
    kind: CostKind,
    output_weights: Option<&[f32]>,
    network: &mut CompiledNetwork,
    chunk: &[f32],
    input_size: usize,
    num_outputs: usize,
    forward_only: bool,
) -> Result<f64, String> {
    use neat_core::loss;
    // Issue #571: an observation width below one is never accepted — the
    // stride would be meaningless and the loss helpers would silently score
    // nothing (or everything as targets).
    crate::creature_width::validate_observation_width(input_size, num_outputs)
        .map_err(|e| e.to_string())?;
    // Issue #200: reject malformed chunks whose float length is not a whole
    // number of packed records. The upstream `*_sum_batch_packed` helpers
    // silently truncate a trailing partial record, so a content-dependent
    // size mismatch would otherwise pass unnoticed. Surfacing a structured
    // `Err` here lets the parallel per-chunk dispatch propagate the failure
    // instead of relying on a panic (`.expect`) when such a case appears.
    let values_per_record = input_size + num_outputs;
    if values_per_record > 0 && chunk.len() % values_per_record != 0 {
        return Err(format!(
            "Malformed record chunk: {} float(s) is not a whole multiple of the {}-value record stride",
            chunk.len(),
            values_per_record
        ));
    }
    if let Some(weights) = output_weights {
        // `Cost::weighted` admits MSE and RMSE only; RMSE's `sqrt` is applied
        // at finalisation, as for the unweighted sum. neat-core refuses a
        // weight count that does not match `num_outputs`.
        return neat_core::weighted_mse_sum_batch_packed(
            network,
            chunk,
            input_size,
            num_outputs,
            forward_only,
            weights,
        )
        .map_err(|e| e.to_string());
    }
    Ok(match kind {
        // Issue #339: RMSE reuses the MSE squared-error sum unchanged — the
        // only difference is the host-side `sqrt` applied in
        // [`CostKind::finalise_mean`], never here in the per-chunk sum.
        CostKind::Mse | CostKind::Rmse => {
            loss::mse_sum_batch_packed(network, chunk, input_size, num_outputs, forward_only)
        }
        CostKind::Mae => {
            loss::mae_sum_batch_packed(network, chunk, input_size, num_outputs, forward_only)
        }
        CostKind::Mape => {
            loss::mape_sum_batch_packed(network, chunk, input_size, num_outputs, forward_only)
        }
        CostKind::Msle => {
            loss::msle_sum_batch_packed(network, chunk, input_size, num_outputs, forward_only)
        }
        CostKind::Hinge => {
            loss::hinge_sum_batch_packed(network, chunk, input_size, num_outputs, forward_only)
        }
        CostKind::CrossEntropy => loss::cross_entropy_sum_batch_packed(
            network,
            chunk,
            input_size,
            num_outputs,
            forward_only,
        ),
        CostKind::CategoricalError => loss::categorical_error_sum_batch_packed(
            network,
            chunk,
            input_size,
            num_outputs,
            forward_only,
        ),
    })
}

#[cfg(all(test, feature = "cli"))]
mod tests {
    use super::*;
    use clap::ValueEnum;

    /// The library's own list of costs is the command line's.
    #[test]
    fn every_cost_the_command_line_takes_is_found_by_its_name() {
        assert_eq!(CostKind::value_variants(), CostKind::ALL);
        for kind in CostKind::ALL {
            assert_eq!(CostKind::from_name(kind.as_str()), Some(kind));
        }
    }

    /// Every TypeScript `BUILT_IN_COST_NAMES` entry must parse via the clap
    /// `ValueEnum` parser production uses. This pins the CLI contract against
    /// the upstream cost-name set (Issue #502 moved it off the removed
    /// `from_cli` helper).
    #[test]
    fn value_enum_accepts_every_built_in_cost_name() {
        for name in [
            "MSE",
            "MAE",
            "MAPE",
            "MSLE",
            "HINGE",
            "CROSS_ENTROPY",
            "CATEGORICAL_ERROR",
        ] {
            let parsed = CostKind::from_str(name, false)
                .unwrap_or_else(|e| panic!("expected '{name}' to parse, got error: {e}"));
            assert_eq!(parsed.as_str(), name);
        }
    }

    /// Unknown cost names must be rejected, echoing the bad value. The
    /// "stderr lists the whole supported set" half of the contract lives at
    /// the clap layer and is asserted end-to-end by
    /// `tests/scorer_smoke.rs::scorer_binary_rejects_unknown_cost`.
    #[test]
    fn value_enum_rejects_unknown_cost_name() {
        let err = CostKind::from_str("FOO", false).expect_err("FOO must be rejected");
        assert!(
            err.contains("FOO"),
            "error must echo the bad value, got: {err}"
        );
    }

    /// Case-mismatched names must be rejected — the TS `BUILT_IN_COST_NAMES`
    /// strings are upper-case and the CLI contract is exact (`ignore_case =
    /// false`).
    #[test]
    fn value_enum_rejects_case_mismatch() {
        assert!(CostKind::from_str("mse", false).is_err());
        assert!(CostKind::from_str("Cross_Entropy", false).is_err());
    }

    /// Empty input is not a valid cost name.
    #[test]
    fn value_enum_rejects_empty_string() {
        assert!(CostKind::from_str("", false).is_err());
    }

    /// The default must be MSE so the historical scoring behaviour is
    /// preserved when callers omit `--cost`.
    #[test]
    fn default_is_mse() {
        assert_eq!(CostKind::default(), CostKind::Mse);
        assert_eq!(CostKind::default().as_str(), "MSE");
    }

    /// Every variant must round-trip through clap's `ValueEnum` using the
    /// rendered name (case-sensitive — `ignore_case = false`).
    #[test]
    fn clap_value_enum_round_trips_every_variant() {
        for variant in CostKind::value_variants() {
            let possible = variant
                .to_possible_value()
                .expect("every variant must have a possible value");
            let name = possible.get_name();
            let parsed = CostKind::from_str(name, false)
                .unwrap_or_else(|e| panic!("clap could not parse '{name}': {e}"));
            assert_eq!(parsed, *variant);
        }
    }

    /// Issue #121/#339/#316: MSE, RMSE and MAE are GPU-supported (RMSE reuses
    /// the MSE squared-error sum with a host-side `sqrt`; MAE reuses the shared
    /// forward pass and accumulates absolute error); every other cost must run
    /// on CPU. Locks the predicate so a regression that drops one back to CPU —
    /// or that accidentally makes another cost GPU-eligible — fails immediately.
    #[test]
    fn gpu_supported_for_mse_rmse_and_mae() {
        assert!(CostKind::Mse.gpu_supported());
        assert!(
            CostKind::Rmse.gpu_supported(),
            "RMSE must be GPU-supported: it reuses the MSE kernel (Issue #339)"
        );
        assert!(
            CostKind::Mae.gpu_supported(),
            "MAE must be GPU-supported: it reuses the shared forward pass (Issue #316)"
        );
        for v in [
            CostKind::Mape,
            CostKind::Msle,
            CostKind::Hinge,
            CostKind::CrossEntropy,
            CostKind::CategoricalError,
        ] {
            assert!(
                !v.gpu_supported(),
                "{} must not be GPU-supported until a new kernel ships",
                v.as_str()
            );
        }
    }

    /// Issue #316: the GPU per-record error selector. MSE and RMSE share the
    /// squared-error code (0); MAE uses the absolute-error code (1). Non-GPU
    /// costs map to 0 but never reach the GPU runner.
    #[test]
    fn gpu_error_code_distinguishes_squared_and_absolute() {
        assert_eq!(CostKind::Mse.gpu_error_code(), 0);
        assert_eq!(CostKind::Rmse.gpu_error_code(), 0);
        assert_eq!(CostKind::Mae.gpu_error_code(), 1);
        // A GPU-supported cost's error code must always be a squared/absolute
        // selector the kernels understand (0 or 1).
        for v in [CostKind::Mse, CostKind::Rmse, CostKind::Mae] {
            assert!(v.gpu_error_code() <= 1);
        }
    }

    /// Issue #339: `finalise_mean` divides the accumulated error sum by the
    /// record count and applies a `sqrt` for — and only for — RMSE. This is
    /// the host-side finalisation that turns the shared MSE squared-error sum
    /// into an RMSE score, so it must be exact for RMSE and a plain mean for
    /// every other cost.
    #[test]
    fn finalise_mean_applies_sqrt_only_for_rmse() {
        // sum=8 over 2 records → mean 4.0; RMSE = sqrt(4) = 2.0.
        assert_eq!(CostKind::Mse.finalise_mean(8.0, 2), 4.0);
        assert_eq!(CostKind::Rmse.finalise_mean(8.0, 2), 2.0);
        // Every non-RMSE cost reports the plain mean (no sqrt).
        for v in [
            CostKind::Mse,
            CostKind::Mae,
            CostKind::Mape,
            CostKind::Msle,
            CostKind::Hinge,
            CostKind::CrossEntropy,
            CostKind::CategoricalError,
        ] {
            assert_eq!(
                v.finalise_mean(9.0, 3),
                3.0,
                "{} must report the plain mean without a sqrt",
                v.as_str()
            );
        }
        // RMSE is exactly the sqrt of the MSE finalisation over the same sum.
        let sum = 12.5_f64;
        let count = 5;
        let mse = CostKind::Mse.finalise_mean(sum, count);
        let rmse = CostKind::Rmse.finalise_mean(sum, count);
        assert!((rmse - mse.sqrt()).abs() < 1e-12);
    }

    /// Issue #339: RMSE must reuse the MSE squared-error sum unchanged — the
    /// `sqrt` lives only in `finalise_mean`, never in the per-chunk dispatch.
    /// So `accumulate_cost_sum` for RMSE must equal the MSE sum bit-for-bit.
    #[test]
    fn accumulate_cost_sum_rmse_matches_mse_sum() {
        use neat_core::creature::{compile_creature, parse_creature_json};
        let json = r#"{"input":1,"output":1,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0}
        ]}"#;
        let creature = parse_creature_json(json).unwrap();
        // |diff| = 1.5 per record so the squared-error sum is non-trivial.
        let chunk = vec![2.0_f32, 0.5_f32, -1.0_f32, 0.5_f32];

        let mut net_mse = compile_creature(&creature).unwrap();
        let mse =
            accumulate_cost_sum(CostKind::Mse.into(), &mut net_mse, &chunk, 1, 1, true).unwrap();
        let mut net_rmse = compile_creature(&creature).unwrap();
        let rmse =
            accumulate_cost_sum(CostKind::Rmse.into(), &mut net_rmse, &chunk, 1, 1, true).unwrap();
        assert_eq!(
            mse, rmse,
            "RMSE must reuse the MSE squared-error sum unchanged (mse={mse}, rmse={rmse})"
        );
        assert!(
            mse > 0.0,
            "expected a positive squared-error sum, got {mse}"
        );
    }

    /// Issue #339/#340: RMSE parses via the clap `ValueEnum` parser and renders
    /// back as `RMSE`.
    /// As of Issue #340 (`stSoftwareAU/NEAT-AI#3341`) `RMSE` is a first-class
    /// upstream `BUILT_IN_COST_NAMES` value; the dedicated
    /// [`cost_kind_stays_in_sync_with_upstream_built_in_cost_names`] drift test
    /// pins that both lists carry it.
    #[test]
    fn value_enum_accepts_rmse() {
        assert_eq!(CostKind::from_str("RMSE", false).unwrap(), CostKind::Rmse);
        assert_eq!(CostKind::Rmse.as_str(), "RMSE");
        // Case-sensitive, like the other names.
        assert!(CostKind::from_str("rmse", false).is_err());
    }

    /// Issue #340: the rust `CostKind` list is kept in sync with the upstream
    /// NEAT-AI TypeScript `BUILT_IN_COST_NAMES` tuple (`NEAT-AI/src/Costs.ts`).
    ///
    /// `UPSTREAM_BUILT_IN_COST_NAMES` below is a **verbatim mirror** of that
    /// tuple, in the same order, after RMSE was added upstream under
    /// `stSoftwareAU/NEAT-AI#3341`. The test fails `cargo test` the moment the
    /// two lists drift — e.g. if `RMSE` (or any other built-in) is present on
    /// one side but dropped on the other: every mirrored name must parse via
    /// the clap `ValueEnum` parser and render back byte-for-byte, so removing
    /// the matching `CostKind` variant breaks the build.
    ///
    /// The rust side is a **superset**: `CATEGORICAL_ERROR` is a scorer/
    /// neat-core cost that is not in the upstream TS tuple, so this test only
    /// asserts every upstream name maps to a variant (not the reverse).
    #[test]
    fn cost_kind_stays_in_sync_with_upstream_built_in_cost_names() {
        // Verbatim mirror of `BUILT_IN_COST_NAMES` in `NEAT-AI/src/Costs.ts`.
        // Keep this ordered exactly like the upstream tuple.
        const UPSTREAM_BUILT_IN_COST_NAMES: &[&str] = &[
            "CROSS_ENTROPY",
            "MSE",
            "RMSE",
            "MAE",
            "MAPE",
            "MSLE",
            "HINGE",
        ];

        // RMSE is the value Issue #340 synced across the boundary — assert it
        // explicitly so a future edit that drops it from the mirror is loud.
        assert!(
            UPSTREAM_BUILT_IN_COST_NAMES.contains(&"RMSE"),
            "RMSE must be mirrored from the upstream BUILT_IN_COST_NAMES tuple (Issue #340)"
        );

        for name in UPSTREAM_BUILT_IN_COST_NAMES {
            let parsed = CostKind::from_str(name, false).unwrap_or_else(|e| {
                panic!("upstream cost '{name}' must map to a CostKind variant: {e}")
            });
            assert_eq!(
                &parsed.as_str(),
                name,
                "CostKind::{parsed:?} must render back as the upstream name '{name}'"
            );
        }
    }

    /// Issue #134: now that `categorical_error_sum_batch_packed` has
    /// landed in `neat-core` (NEAT-AI-core#88), `CATEGORICAL_ERROR`
    /// dispatches through `accumulate_cost_sum` and must return the
    /// same value as the direct helper call. Locks the dispatch wiring
    /// so a future regression to the old "blocked" branch fails loudly.
    #[test]
    fn accumulate_cost_sum_categorical_error_matches_direct_helper() {
        use neat_core::creature::{compile_creature, parse_creature_json};
        use neat_core::loss::categorical_error_sum_batch_packed;
        // 1-input, 2-output IDENTITY creature so argmax over the outputs
        // is the index of the larger input — exercises a real
        // misclassification path (single-output argmax is degenerate).
        let json = r#"{"input":2,"output":2,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"},
            {"type":"output","uuid":"output-1","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0},
            {"fromUUID":"input-1","toUUID":"output-1","weight":1.0}
        ]}"#;
        let creature = parse_creature_json(json).unwrap();
        // [in0, in1, t0, t1] per record. 2 wrong, 1 correct.
        let chunk = vec![
            0.8_f32, 0.2, 1.0, 0.0, // pred=0, true=0 → 0
            0.6, 0.4, 0.0, 1.0, // pred=0, true=1 → 1
            0.4, 0.6, 1.0, 0.0, // pred=1, true=0 → 1
        ];

        let mut net_direct = compile_creature(&creature).unwrap();
        let direct = categorical_error_sum_batch_packed(&mut net_direct, &chunk, 2, 2, true);
        let mut net_dispatch = compile_creature(&creature).unwrap();
        let via_dispatch = accumulate_cost_sum(
            CostKind::CategoricalError.into(),
            &mut net_dispatch,
            &chunk,
            2,
            2,
            true,
        )
        .expect("categorical_error must dispatch after NEAT-AI-core#88");
        // CATEGORICAL_ERROR is integer-valued — exact equality.
        assert_eq!(
            direct, via_dispatch,
            "dispatch must match direct categorical_error_sum_batch_packed (direct={direct}, dispatch={via_dispatch})"
        );
        assert_eq!(
            via_dispatch, 2.0,
            "expected 2 misclassifications, got {via_dispatch}"
        );
    }

    /// Issue #200: a malformed chunk whose float length is not a whole
    /// multiple of the record stride must return a structured `Err` rather
    /// than silently truncating or panicking. This is the per-chunk error
    /// path that the parallel dispatch loops now propagate via `?`/`collect`
    /// instead of `.expect`.
    #[test]
    fn accumulate_cost_sum_rejects_malformed_chunk() {
        use neat_core::creature::{compile_creature, parse_creature_json};
        let json = r#"{"input":1,"output":1,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0}
        ]}"#;
        let creature = parse_creature_json(json).unwrap();
        let mut net = compile_creature(&creature).unwrap();
        // Stride is 2 (1 input + 1 output); 3 floats is one-and-a-half records.
        let chunk = vec![0.5_f32, 0.5_f32, 0.25_f32];
        let err = accumulate_cost_sum(CostKind::Mse.into(), &mut net, &chunk, 1, 1, true)
            .expect_err("misaligned chunk must be rejected");
        assert!(
            err.contains("Malformed record chunk"),
            "error must name the malformed chunk, got: {err}"
        );
    }

    /// Issue #200: an error returned by `accumulate_cost_sum` inside a Rayon
    /// parallel closure must surface as a clean `Err` (via `collect` into a
    /// `Result`) instead of aborting the process with a panic. This locks the
    /// propagation mechanism used by the per-chunk dispatch in `multi_score`
    /// and `stream_score`.
    #[test]
    fn accumulate_cost_sum_error_propagates_through_rayon() {
        use neat_core::creature::{compile_creature, parse_creature_json};
        use rayon::prelude::*;
        let json = r#"{"input":1,"output":1,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0}
        ]}"#;
        let creature = parse_creature_json(json).unwrap();
        let mut nets = vec![
            compile_creature(&creature).unwrap(),
            compile_creature(&creature).unwrap(),
        ];
        // Worker 0 gets a valid aligned slice; worker 1 gets a malformed one.
        let slices: Vec<&[f32]> = vec![&[0.5_f32, 0.5_f32], &[0.25_f32]];
        let collected: Result<Vec<f64>, String> = nets
            .par_iter_mut()
            .zip(slices)
            .map(|(net, slice)| accumulate_cost_sum(CostKind::Mse.into(), net, slice, 1, 1, true))
            .collect();
        let err = collected.expect_err("malformed slice must propagate as Err, not panic");
        assert!(
            err.contains("Malformed record chunk"),
            "propagated error must name the malformed chunk, got: {err}"
        );
    }

    /// Issue #121: dispatching `MSE` via `accumulate_cost_sum` must match
    /// what `mse_sum_batch_packed` would have produced from the previous
    /// hard-coded call site, so the existing MSE-only behaviour is
    /// numerically preserved.
    #[test]
    fn accumulate_cost_sum_mse_matches_direct_helper() {
        use neat_core::creature::{compile_creature, parse_creature_json};
        use neat_core::loss::mse_sum_batch_packed;
        let json = r#"{"input":1,"output":1,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0}
        ]}"#;
        let creature = parse_creature_json(json).unwrap();
        // Two records, [inputs, targets] packed: predict input == target after
        // identity activation, so MSE here is 0.
        let chunk = vec![0.5_f32, 0.5_f32, -0.25_f32, -0.25_f32];

        let mut net_a = compile_creature(&creature).unwrap();
        let direct = mse_sum_batch_packed(&mut net_a, &chunk, 1, 1, true);
        let mut net_b = compile_creature(&creature).unwrap();
        let via_dispatch =
            accumulate_cost_sum(CostKind::Mse.into(), &mut net_b, &chunk, 1, 1, true).unwrap();
        assert!(
            (direct - via_dispatch).abs() < 1e-12,
            "dispatch must match direct mse_sum_batch_packed (direct={direct}, dispatch={via_dispatch})"
        );
    }

    /// Issue #121: dispatching `MAE` must call the matching helper. The
    /// identity creature plus a deliberately mismatched target produces a
    /// finite, positive sum that MSE alone cannot reproduce — so this also
    /// asserts that MSE and MAE do not collapse to the same code path.
    #[test]
    fn accumulate_cost_sum_mae_diverges_from_mse() {
        use neat_core::creature::{compile_creature, parse_creature_json};
        let json = r#"{"input":1,"output":1,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0}
        ]}"#;
        let creature = parse_creature_json(json).unwrap();
        // Inputs of 2.0 (predicted 2.0 after identity), target 0.5 → |diff|=1.5,
        // diff^2=2.25 — MAE and MSE must differ.
        let chunk = vec![2.0_f32, 0.5_f32];

        let mut net_mse = compile_creature(&creature).unwrap();
        let mse =
            accumulate_cost_sum(CostKind::Mse.into(), &mut net_mse, &chunk, 1, 1, true).unwrap();
        let mut net_mae = compile_creature(&creature).unwrap();
        let mae =
            accumulate_cost_sum(CostKind::Mae.into(), &mut net_mae, &chunk, 1, 1, true).unwrap();
        assert!(
            mse > 0.0 && mae > 0.0,
            "both should be positive: mse={mse}, mae={mae}"
        );
        assert!(
            (mse - mae).abs() > 1e-6,
            "MSE and MAE must take different code paths (mse={mse}, mae={mae})"
        );
        // MAE(0.5)=1.5, MSE(0.5)=2.25 — confirm shape rather than exact equality
        // (the helpers may normalise by num_outputs internally).
        assert!(mse > mae, "for |diff|=1.5 > 1, MSE > MAE");
    }

    /// Issue #120 explicitly forbids an environment-variable override.
    /// Encode that contract by asserting the env var is ignored: the
    /// `ValueEnum` parser takes only the raw CLI value and never reads
    /// process state, so setting `NEAT_SCORER_COST` cannot influence
    /// validation.
    #[test]
    fn value_enum_ignores_env_var_override() {
        // Safety: tests run in-process; setting an env var is benign here
        // because the parser never reads `std::env`.
        // SAFETY: single-threaded test scope, no other reader observes the var.
        unsafe {
            std::env::set_var("NEAT_SCORER_COST", "MAE");
        }
        // The parser still rejects unknown values regardless of env state.
        assert!(CostKind::from_str("FOO", false).is_err());
        // And it still returns exactly what the CLI string says.
        assert_eq!(CostKind::from_str("MSE", false).unwrap(), CostKind::Mse);
        // SAFETY: single-threaded test scope, no other reader observes the var.
        unsafe {
            std::env::remove_var("NEAT_SCORER_COST");
        }
    }

    /// A two-output identity creature: output `j` copies input `j`.
    fn two_output_identity() -> CompiledNetwork {
        use neat_core::creature::{compile_creature, parse_creature_json};
        let json = r#"{"input":2,"output":2,"forwardOnly":true,"neurons":[
            {"type":"output","uuid":"output-0","bias":0.0,"squash":"IDENTITY"},
            {"type":"output","uuid":"output-1","bias":0.0,"squash":"IDENTITY"}
        ],"synapses":[
            {"fromUUID":"input-0","toUUID":"output-0","weight":1.0},
            {"fromUUID":"input-1","toUUID":"output-1","weight":1.0}
        ]}"#;
        compile_creature(&parse_creature_json(json).unwrap()).unwrap()
    }

    /// `[in0, in1, t0, t1]` per record; errors are (1, 2) then (0.5, 3).
    const TWO_OUTPUT_CHUNK: [f32; 8] = [1.0, 2.0, 0.0, 0.0, 0.5, 1.0, 0.0, 4.0];

    /// An unweighted [`Cost`] behaves exactly like its [`CostKind`].
    #[test]
    fn cost_from_kind_delegates_to_the_kind() {
        for &kind in CostKind::value_variants() {
            let cost = Cost::from(kind);
            assert_eq!(cost.kind(), kind);
            assert_eq!(cost.output_weights(), None);
            assert_eq!(cost.as_str(), kind.as_str());
            assert_eq!(cost.to_string(), kind.as_str());
            assert_eq!(cost.gpu_supported(), kind.gpu_supported());
            assert_eq!(cost.gpu_error_code(), kind.gpu_error_code());
            assert_eq!(cost.finalise_mean(9.0, 3), kind.finalise_mean(9.0, 3));
        }
        assert_eq!(Cost::default(), Cost::from(CostKind::Mse));
    }

    /// Output weights keep the cost's name and finalisation but never run on
    /// the GPU (the kernels have no per-output weights).
    #[test]
    fn weighted_cost_keeps_name_and_runs_on_cpu_only() {
        static WEIGHTS: [f32; 2] = [2.0, 0.25];
        let mse = Cost::weighted(CostKind::Mse, &WEIGHTS).unwrap();
        assert_eq!(mse.kind(), CostKind::Mse);
        assert_eq!(mse.output_weights(), Some(&WEIGHTS[..]));
        assert_eq!(mse.as_str(), "MSE");
        assert_eq!(mse.to_string(), "MSE with output weights");
        assert!(!mse.gpu_supported());
        assert_eq!(mse.finalise_mean(8.0, 2), 4.0);

        let rmse = Cost::weighted(CostKind::Rmse, &WEIGHTS).unwrap();
        assert_eq!(rmse.as_str(), "RMSE");
        assert!(!rmse.gpu_supported());
        assert_eq!(rmse.finalise_mean(8.0, 2), 2.0);
    }

    /// Output weights weight squared error, so only MSE and RMSE take them.
    #[test]
    fn weighted_cost_refuses_costs_other_than_mse_and_rmse() {
        static WEIGHTS: [f32; 1] = [1.0];
        for &kind in CostKind::value_variants() {
            let got = Cost::weighted(kind, &WEIGHTS);
            if matches!(kind, CostKind::Mse | CostKind::Rmse) {
                assert!(got.is_ok(), "{} must take output weights", kind.as_str());
            } else {
                let err = got.expect_err("only MSE and RMSE take output weights");
                assert!(
                    err.contains(kind.as_str()) && err.contains("MSE or RMSE"),
                    "error must name the cost and the supported ones, got: {err}"
                );
            }
        }
    }

    /// A zero, negative or non-finite weight is refused up front, with
    /// neat-core's message.
    #[test]
    fn weighted_cost_refuses_weights_that_are_not_positive_and_finite() {
        static ZERO: [f32; 2] = [1.0, 0.0];
        static NEGATIVE: [f32; 1] = [-1.0];
        static NAN: [f32; 1] = [f32::NAN];
        static INFINITE: [f32; 1] = [f32::INFINITY];
        static EMPTY: [f32; 0] = [];
        for weights in [&ZERO[..], &NEGATIVE, &NAN, &INFINITE] {
            let err = Cost::weighted(CostKind::Mse, weights).expect_err("must refuse");
            assert!(err.contains("positive, finite"), "got: {err}");
        }
        assert!(Cost::weighted(CostKind::Mse, &EMPTY).is_err());
    }

    /// The weighted sum is neat-core's `weighted_mse_sum_batch_packed`, for
    /// MSE and RMSE alike (RMSE only adds the `sqrt` at finalisation).
    #[test]
    fn accumulate_cost_sum_weighted_matches_neat_core() {
        static WEIGHTS: [f32; 2] = [2.0, 0.25];
        let mut net = two_output_identity();
        let expected = neat_core::weighted_mse_sum_batch_packed(
            &mut net,
            &TWO_OUTPUT_CHUNK,
            2,
            2,
            true,
            &WEIGHTS,
        )
        .unwrap();
        // Hand-computed: (2·1 + 0.25·4)/2 + (2·0.25 + 0.25·9)/2 = 1.5 + 1.375.
        assert!((expected - 2.875).abs() < 1e-12, "got {expected}");
        for kind in [CostKind::Mse, CostKind::Rmse] {
            let cost = Cost::weighted(kind, &WEIGHTS).unwrap();
            let mut net = two_output_identity();
            let got = accumulate_cost_sum(cost, &mut net, &TWO_OUTPUT_CHUNK, 2, 2, true).unwrap();
            assert_eq!(got, expected, "{}", kind.as_str());
        }
    }

    /// With every weight 1.0 the weighted sum equals the plain MSE sum.
    #[test]
    fn accumulate_cost_sum_unit_weights_equal_plain_mse() {
        static UNIT: [f32; 2] = [1.0, 1.0];
        let mut net = two_output_identity();
        let plain = accumulate_cost_sum(
            CostKind::Mse.into(),
            &mut net,
            &TWO_OUTPUT_CHUNK,
            2,
            2,
            true,
        )
        .unwrap();
        let mut net = two_output_identity();
        let unit = Cost::weighted(CostKind::Mse, &UNIT).unwrap();
        let weighted = accumulate_cost_sum(unit, &mut net, &TWO_OUTPUT_CHUNK, 2, 2, true).unwrap();
        assert!(
            (plain - weighted).abs() < 1e-12,
            "plain={plain} weighted={weighted}"
        );
        assert!(plain > 0.0);
    }

    /// One weight per output: a count that does not match the creature's
    /// outputs fails loud with neat-core's message, never silently scored.
    #[test]
    fn accumulate_cost_sum_refuses_a_weight_count_that_does_not_match_the_outputs() {
        static THREE: [f32; 3] = [1.0, 1.0, 1.0];
        let mut net = two_output_identity();
        let cost = Cost::weighted(CostKind::Mse, &THREE).unwrap();
        let err = accumulate_cost_sum(cost, &mut net, &TWO_OUTPUT_CHUNK, 2, 2, true)
            .expect_err("wrong weight count must be refused");
        assert!(
            err.contains("3 output weights given for a creature with 2 outputs"),
            "got: {err}"
        );
    }
}
