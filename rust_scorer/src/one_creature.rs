//! One creature's error over a corpus, for a program that scores creatures
//! itself.
//!
//! The command line gives one creature the whole host: several readers, and
//! several threads for each. NEAT-AI's discovery instead scores many candidates
//! at once, one to a thread, and needs to stop them when its time is up. So
//! [`mean_error`] reads and scores on the caller's thread alone, and asks before
//! every slice of records whether to go on. The costs and the check of the
//! corpus are the ones the command line uses.

use std::path::PathBuf;

use neat_core::creature::{CreatureExport, compile_creature};
use neat_core::training_bin_stream::{TrainingReadMode, for_each_read_chunk_with_mode};
use neat_core::training_data::TrainingDataConfig;

use crate::corpus_guard::assert_records_aligned;
use crate::cost::{CostKind, check_output_weights, cost_sum};
use crate::creature_width::validate_creature_width;
use crate::sampling::RecordSampler;
use crate::stream_io::run_io_loop;

/// How much of a file one read asks for.
const READ_BYTES: usize = 512 * 1024;

/// The most records scored before asking whether to go on, so that small records
/// don't make a long slice.
const SLICE_RECORDS: usize = 4096;

/// What a creature that is not forward-only remembers from one record to the
/// next. A forward-only creature has nothing to remember.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Memory {
    /// Each record starts from a cleared state, as on the command line.
    #[default]
    Cleared,
    /// Each record starts from the state the last one left (NEAT-AI's
    /// `feedbackLoop`), so the order of the files matters.
    Kept,
}

/// The mean error of `creature` over every record of `bin_files`, read in the
/// order given, or `None` when `go_on` answered `false` before the end.
///
/// `output_weights` are as for [`crate::cost::Cost::weighted`]. The error can be
/// infinite or NaN when the creature's outputs are.
///
/// # Errors
///
/// When the creature can't be compiled, a file is missing or doesn't hold a whole
/// number of records, there are no records at all, or the weights don't fit the
/// cost or the creature's outputs.
///
/// # Examples
///
/// ```
/// use neat_core::creature::parse_creature_json;
/// use rust_scorer::cost::CostKind;
/// use rust_scorer::one_creature::{Memory, mean_error};
///
/// let creature = parse_creature_json(
///     r#"{"input":1,"output":1,"forwardOnly":true,
///         "neurons":[{"type":"output","uuid":"output-0","bias":0,"squash":"IDENTITY"}],
///         "synapses":[{"fromUUID":"input-0","toUUID":"output-0","weight":1}]}"#,
/// )
/// .unwrap();
/// let folder = tempfile::tempdir().unwrap();
/// let file = folder.path().join("0.bin");
/// // Two records of one input and one target. The outputs are 1 and 2.
/// let records: Vec<u8> = [1.0_f32, 1.0, 2.0, 4.0].iter().flat_map(|v| v.to_le_bytes()).collect();
/// std::fs::write(&file, records).unwrap();
///
/// let files = [file];
/// let error = mean_error(&creature, &files, CostKind::Mse, None, Memory::Cleared, &mut || true);
/// assert_eq!(error, Ok(Some(2.0)));
/// let stopped = mean_error(&creature, &files, CostKind::Mse, None, Memory::Cleared, &mut || false);
/// assert_eq!(stopped, Ok(None));
/// ```
pub fn mean_error(
    creature: &CreatureExport,
    bin_files: &[PathBuf],
    cost: CostKind,
    output_weights: Option<&[f32]>,
    memory: Memory,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Option<f64>, String> {
    validate_creature_width(creature).map_err(|e| e.to_string())?;
    if let Some(weights) = output_weights {
        check_output_weights(cost, weights)?;
    }
    let config = TrainingDataConfig {
        num_inputs: creature.input,
        num_outputs: creature.output,
    };
    let record_bytes = config.bytes_per_record();
    assert_records_aligned(bin_files, record_bytes)?;
    let mut network = compile_creature(creature).map_err(|e| e.to_string())?;

    // neat-core clears the state before each record unless told that the creature
    // is forward-only. Told so, it may score records side by side, which only a
    // forward-only creature allows; a slice of one record is scored on its own
    // and starts from what the network holds.
    let as_forward_only = creature.forward_only || memory == Memory::Kept;
    let values_per_record = config.num_inputs + config.num_outputs;
    let mut sum = 0.0_f64;
    let mut records = 0_usize;
    let mut stopped = false;
    let mut score_slice = |floats: &mut Vec<f32>, n: usize| -> Result<(), String> {
        if !go_on() {
            stopped = true;
            return Err("stopped".to_string());
        }
        let step = if creature.forward_only { n } else { 1 };
        for slice in floats.chunks(step * values_per_record) {
            sum += cost_sum(
                cost,
                output_weights,
                &mut network,
                slice,
                config.num_inputs,
                config.num_outputs,
                as_forward_only,
            )?;
        }
        records += n;
        Ok(())
    };

    let mut pending: Vec<u8> = Vec::new();
    let mut head = 0_usize;
    let mut floats: Vec<f32> = Vec::new();
    let mut every_record = RecordSampler::full();
    let read_bytes = (READ_BYTES / record_bytes).clamp(1, SLICE_RECORDS) * record_bytes;
    let read = for_each_read_chunk_with_mode(
        bin_files,
        read_bytes,
        TrainingReadMode::SingleBufferSequential,
        |chunk| {
            run_io_loop(
                chunk,
                &mut pending,
                &mut head,
                &mut floats,
                record_bytes,
                &mut every_record,
                &mut score_slice,
            )
        },
    );
    if stopped {
        return Ok(None);
    }
    read?;
    if head != pending.len() {
        return Err("A training file changed while it was read: it ends inside a record".into());
    }
    if records == 0 {
        return Err("No training records found".to_string());
    }
    Ok(Some(cost.finalise_mean(sum, records)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use neat_core::creature::parse_creature_json;

    /// `output = 0.5 * input + 0.25 * the last output`, whose last part reads 0
    /// when the state is cleared.
    const REMEMBERS: &str = r#"{"input":1,"output":1,"forwardOnly":false,"neurons":[
        {"type":"hidden","uuid":"hidden-0","bias":0,"squash":"IDENTITY"},
        {"type":"output","uuid":"output-0","bias":0,"squash":"IDENTITY"}],
        "synapses":[{"fromUUID":"input-0","toUUID":"hidden-0","weight":0.5},
        {"fromUUID":"output-0","toUUID":"hidden-0","weight":0.25},
        {"fromUUID":"hidden-0","toUUID":"output-0","weight":1}]}"#;

    /// Two outputs, `input` and `2 * input`.
    const TWO_OUTPUTS: &str = r#"{"input":1,"output":2,"forwardOnly":true,"neurons":[
        {"type":"output","uuid":"output-0","bias":0,"squash":"IDENTITY"},
        {"type":"output","uuid":"output-1","bias":0,"squash":"IDENTITY"}],
        "synapses":[{"fromUUID":"input-0","toUUID":"output-0","weight":1},
        {"fromUUID":"input-0","toUUID":"output-1","weight":2}]}"#;

    fn creature(text: &str) -> CreatureExport {
        parse_creature_json(text).expect("a creature")
    }

    /// A folder of files, each holding the values given.
    fn corpus(files: &[&[f32]]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let folder = tempfile::tempdir().expect("a folder");
        let paths = files
            .iter()
            .enumerate()
            .map(|(index, values)| {
                let path = folder.path().join(format!("{index}.bin"));
                let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
                std::fs::write(&path, bytes).expect("a file");
                path
            })
            .collect();
        (folder, paths)
    }

    fn error(text: &str, files: &[PathBuf], memory: Memory) -> Result<Option<f64>, String> {
        mean_error(
            &creature(text),
            files,
            CostKind::Mse,
            None,
            memory,
            &mut || true,
        )
    }

    #[test]
    fn a_cleared_creature_scores_each_record_on_its_own() {
        let (_folder, files) = corpus(&[&[1.0, 0.0, 2.0, 0.0], &[4.0, 0.0]]);
        // Outputs 0.5, 1 and 2.
        let expected = (0.25 + 1.0 + 4.0) / 3.0;
        assert_eq!(
            error(REMEMBERS, &files, Memory::Cleared),
            Ok(Some(expected))
        );
    }

    #[test]
    fn a_kept_state_crosses_records_and_files_in_the_order_given() {
        let (_folder, mut files) = corpus(&[&[1.0, 0.0, 2.0, 0.0], &[4.0, 0.0]]);
        // Outputs 0.5, 1.125 and 2.28125.
        let forwards = (0.25 + 1.125 * 1.125 + 2.28125 * 2.28125) / 3.0;
        assert_eq!(error(REMEMBERS, &files, Memory::Kept), Ok(Some(forwards)));
        files.reverse();
        // Outputs 2, 1 and 1.25.
        let backwards = (4.0 + 1.0 + 1.5625) / 3.0;
        assert_eq!(error(REMEMBERS, &files, Memory::Kept), Ok(Some(backwards)));
    }

    #[test]
    fn a_kept_state_changes_nothing_for_a_forward_only_creature() {
        let values: Vec<f32> = (0..300).map(|i| i as f32 * 0.125).collect();
        let (_folder, files) = corpus(&[&values]);
        let cleared = error(TWO_OUTPUTS, &files, Memory::Cleared);
        assert!(matches!(cleared, Ok(Some(_))));
        assert_eq!(error(TWO_OUTPUTS, &files, Memory::Kept), cleared);
    }

    #[test]
    fn output_weights_and_the_root_are_those_of_the_cost() {
        // Outputs 2 and 4 against targets 0 and 0.
        let (_folder, files) = corpus(&[&[2.0, 0.0, 0.0]]);
        let of = |cost, weights: Option<&[f32]>| {
            let creature = creature(TWO_OUTPUTS);
            mean_error(
                &creature,
                &files,
                cost,
                weights,
                Memory::Cleared,
                &mut || true,
            )
        };
        assert_eq!(of(CostKind::Mse, None), Ok(Some(10.0)));
        assert_eq!(of(CostKind::Mse, Some(&[1.0, 0.25])), Ok(Some(4.0)));
        assert_eq!(of(CostKind::Rmse, Some(&[1.0, 0.25])), Ok(Some(2.0)));
        let wrong_cost = of(CostKind::Mae, Some(&[1.0, 0.25])).unwrap_err();
        assert!(wrong_cost.contains("MSE or RMSE"), "{wrong_cost}");
        let wrong_count = of(CostKind::Mse, Some(&[1.0])).unwrap_err();
        assert!(
            wrong_count.contains("1") && wrong_count.contains("2"),
            "{wrong_count}"
        );
        assert!(of(CostKind::Mse, Some(&[1.0, -1.0])).is_err());
    }

    #[test]
    fn it_stops_between_slices_when_told_to() {
        let values = vec![1.0_f32; 2 * (3 * SLICE_RECORDS + 1)];
        let (_folder, files) = corpus(&[&values]);
        let mut asked = 0;
        let mut twice = || {
            asked += 1;
            asked < 3
        };
        let creature = creature(REMEMBERS);
        let answer = mean_error(
            &creature,
            &files,
            CostKind::Mse,
            None,
            Memory::Cleared,
            &mut twice,
        );
        assert_eq!(answer, Ok(None));
        assert_eq!(
            asked, 3,
            "it asks once for each slice, and not again after a no"
        );
    }

    #[test]
    fn a_corpus_it_cannot_score_is_an_error_that_says_why() {
        let (folder, files) = corpus(&[&[1.0, 0.0], &[1.0, 0.0, 3.0]]);
        let torn = error(REMEMBERS, &files, Memory::Cleared).unwrap_err();
        assert!(torn.contains("1.bin"), "{torn}");
        let missing = [folder.path().join("7.bin")];
        let missing = error(REMEMBERS, &missing, Memory::Cleared).unwrap_err();
        assert!(missing.contains("7.bin"), "{missing}");
        let (_empty, files) = corpus(&[&[]]);
        let none = error(REMEMBERS, &files, Memory::Cleared).unwrap_err();
        assert!(none.contains("No training records"), "{none}");
    }
}
