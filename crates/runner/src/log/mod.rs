// SPDX-License-Identifier: Apache-2.0
//! The host's input for each frame of a run, in memory and as text (plan §7.2, a replay).
//!
//! An [`InputLog`] is the list the golden helpers and [`crate::replay`] feed the machine, one
//! [`Input`] per frame. It reads and writes the version 1 text format of
//! `docs/contributing/input-log.md` through `ninge_core::input_log`, so a log a frontend recorded
//! replays here, and a log built here can be written for a replay later.

use ninge_core::input_log::{self, Arrivals, InputLogError, LogHeader};
use ninge_core::{Input, Machine};

/// The host's input for each frame of a run: entry `n` is set before the run's frame `n + 1`
/// (counting from 1) and a frame past the end gets [`Input::default`] (nothing held, hinge open).
/// One [`Input`] per frame is a complete input log: the same ROM and the same log give the same
/// frames and savestate bytes (`docs/hw/keypad.md`, "Where the bits come from").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputLog {
    inputs: Vec<Input>,
    /// What arrived from the network, for a run that had one.
    arrivals: Arrivals,
}

/// A log read from text: what it belongs to, its frames, and whether a cut-off last line was
/// dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadLog {
    /// The program and save memory the log was recorded for.
    pub header: LogHeader,
    /// The log's frames.
    pub log: InputLog,
    /// Whether the last line had no newline and was dropped (a log cut off mid-write).
    pub dropped_partial_line: bool,
}

impl InputLog {
    /// A log of `inputs`, one for each frame from the first.
    pub fn new(inputs: Vec<Input>) -> Self {
        Self {
            inputs,
            arrivals: Arrivals::new(),
        }
    }

    /// The log with these frames arriving from the network.
    #[must_use]
    pub fn with_arrivals(self, arrivals: Arrivals) -> Self {
        Self { arrivals, ..self }
    }

    /// The Ethernet frames that arrive before the frame with 0-based index `frame`.
    pub fn arrived_before(&self, frame: u64) -> &[Vec<u8>] {
        u32::try_from(frame + 1)
            .ok()
            .and_then(|number| self.arrivals.get(&number))
            .map_or(&[], Vec::as_slice)
    }

    /// Runs the next frame of `machine` as the log has it: what arrives before it, then its input.
    pub fn run_frame(&self, machine: &mut Machine) {
        let frame = machine.frame_count();
        self.arrived_before(frame)
            .iter()
            .for_each(|arrived| machine.receive_network_frame(arrived));
        machine.run_frame(self.input_for(frame));
    }

    /// The input for the frame with 0-based index `frame`.
    pub fn input_for(&self, frame: u64) -> Input {
        usize::try_from(frame)
            .ok()
            .and_then(|index| self.inputs.get(index))
            .copied()
            .unwrap_or_default()
    }

    /// How many frames the log holds.
    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    /// Whether the log holds no frame.
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    /// Reads a log from its text form.
    ///
    /// # Errors
    /// The first line the format refuses, or a text with no header.
    pub fn from_text(text: &str) -> Result<ReadLog, InputLogError> {
        let parsed = input_log::parse(text)?;
        Ok(ReadLog {
            header: parsed.header,
            log: Self::new(parsed.frames).with_arrivals(parsed.arrivals),
            dropped_partial_line: parsed.dropped_partial_line,
        })
    }

    /// The text form of the log under `header`: the header line, then one line for each frame,
    /// numbered from 1.
    pub fn to_text(&self, header: &LogHeader) -> String {
        std::iter::once(input_log::encode_header(header))
            .chain(
                self.inputs
                    .iter()
                    .zip(1u32..)
                    .zip(0u64..)
                    .map(|((input, number), index)| {
                        input_log::encode_frame(number, input, self.arrived_before(index))
                    }),
            )
            .collect()
    }
}

#[cfg(test)]
mod tests;
