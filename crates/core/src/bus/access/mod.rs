// SPDX-License-Identifier: Apache-2.0
//! How long the ARM7's bus accesses take (`docs/hw/memory-timing.md`): the cycles of each fetch and
//! each data access, by the memory it reaches, its width, and whether it follows the one before.

use serde::{Deserialize, Serialize};

/// Master cycles in one bus cycle (`docs/hw/scheduler.md`, "One master clock").
const BUS_CYCLE: u64 = 2;
/// Opcode fetches from main RAM start anew at every multiple of this many bytes, 32 words
/// (`memory-timing.md`, "ARM7").
// TODO(hw-unverified): the length is the model's reading of one measured total
// (`memory-timing.md`, "Unverified").
const MAIN_FETCH_RUN: u32 = 128;

/// More master cycles than any one ARM7 instruction takes: a block transfer of all 16 registers that
/// loads R15 makes three fetches and 16 data accesses, all from main RAM at worst.
pub(crate) const MAX_ARM7_STEP: u64 = 256;

/// The memories with times of their own; every other address takes one cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    /// Main RAM, on a 16-bit bus.
    Main,
    /// VRAM, on a 16-bit bus.
    Vram,
    /// WRAM, the BIOS and the I/O registers, on a 32-bit bus.
    // TODO(hw-unverified): the GBA slot is timed like these (`memory-timing.md`, "Unverified").
    Other,
}

impl Region {
    const fn of(addr: u32) -> Self {
        match addr >> 24 {
            0x02 => Self::Main,
            0x06 => Self::Vram,
            _ => Self::Other,
        }
    }
}

/// Bus cycles of one ARM7 opcode fetch of a word (`word`) or a halfword.
const fn fetch_cycles(region: Region, word: bool, sequential: bool) -> u64 {
    match (region, word, sequential) {
        (Region::Main, true, false) => 9,
        (Region::Main, false, false) => 8,
        (Region::Main | Region::Vram, true, _) => 2,
        _ => 1,
    }
}

/// Bus cycles of one ARM7 data access of a word (`word`), or of a halfword or a byte.
// TODO(hw-unverified): the narrow non-sequential access to main RAM, the first word from VRAM,
// and writes, which are timed as reads (`memory-timing.md`, "Unverified").
const fn data_cycles(region: Region, word: bool, sequential: bool) -> u64 {
    match (region, word, sequential) {
        (Region::Main, true, false) => 7,
        (Region::Main, false, false) => 6,
        (Region::Main | Region::Vram, true, _) => 2,
        _ => 1,
    }
}

/// What the ARM7's accesses have cost in the instruction it is running, and where its next opcode
/// comes from if nothing breaks the sequence. Plain data; the machine keeps it between
/// instructions, because an instruction's first fetch may continue the last one's. Only that part is
/// saved, and only that part is kept ([`Arm7Timing::between_instructions`]): the rest starts anew
/// with each instruction.
// TODO(hw-unverified): the ARM7 never waits for an ARM9 that is on main RAM (`memory-timing.md`,
// "Unverified").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Arm7Timing {
    /// The address that continues the opcode fetches; `None` after a data access.
    next_fetch: Option<u32>,
    /// The address that continues the instruction's data accesses.
    #[serde(skip)]
    next_data: Option<u32>,
    /// Bus cycles of the instruction so far.
    #[serde(skip)]
    cycles: u64,
}

impl Arm7Timing {
    /// A new instruction begins: nothing has been spent, and its first data access continues none.
    // TODO(hw-unverified): a data access never continues the last instruction's (`memory-timing.md`,
    // "Unverified").
    pub(crate) fn begin(&mut self) {
        self.next_data = None;
        self.cycles = 0;
    }

    /// What lasts past the instruction: where the next opcode fetch goes on. The machine keeps this
    /// and nothing of the instruction's own count, so a machine holds no unsaved value and one that
    /// was saved and loaded equals the one that was saved.
    pub(crate) const fn between_instructions(self) -> Self {
        Self {
            next_fetch: self.next_fetch,
            next_data: None,
            cycles: 0,
        }
    }

    /// The PC was written: the next fetch is a first one, even at the address that would follow.
    pub(crate) fn branch(&mut self) {
        self.next_fetch = None;
    }

    /// An opcode of `size` bytes is fetched from `addr`.
    pub(crate) fn fetch(&mut self, addr: u32, size: u32) {
        let addr = addr & !(size - 1);
        let region = Region::of(addr);
        let sequential = self.next_fetch == Some(addr) && !addr.is_multiple_of(MAIN_FETCH_RUN);
        self.cycles += fetch_cycles(region, size == 4, sequential);
        self.next_fetch = Some(addr.wrapping_add(size));
    }

    /// `size` bytes of data are read or written at `addr`.
    pub(crate) fn data(&mut self, addr: u32, size: u32) {
        let addr = addr & !(size - 1);
        let sequential = self.next_data == Some(addr);
        self.cycles += data_cycles(Region::of(addr), size == 4, sequential);
        self.next_data = Some(addr.wrapping_add(size));
        // One bus: the data access comes between two fetches.
        // TODO(hw-unverified): that the next fetch is then a first one (`memory-timing.md`,
        // "Unverified").
        self.next_fetch = None;
    }

    /// Master cycles the instruction's accesses took.
    pub(crate) const fn spent(&self) -> u64 {
        self.cycles * BUS_CYCLE
    }
}

#[cfg(test)]
mod tests;
