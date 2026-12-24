// SPDX-License-Identifier: Apache-2.0
//! How long the CPUs' bus accesses take (`docs/hw/memory-timing.md`): the cycles of each fetch and
//! each data access, by the memory it reaches, its width, whether it follows the one before and, on
//! the ARM9, whether a cache serves it.

use crate::cpu::{CacheRegisters, Cp15, REGIONS};
use serde::{Deserialize, Serialize};

/// Master cycles in one bus cycle (`docs/hw/scheduler.md`, "One master clock").
const BUS_CYCLE: u64 = 2;
/// Opcode fetches from main RAM start anew at every multiple of this many bytes, 32 words
/// (`memory-timing.md`, "ARM7").
// TODO(hw-unverified): the length is the model's reading of one measured total
// (`memory-timing.md`, "Unverified").
const MAIN_FETCH_RUN: u32 = 128;

/// More master cycles than any one ARM7 instruction takes: a block transfer of all 16 registers that
/// loads R15 makes three fetches from main RAM and 16 data accesses, at worst to the wireless block
/// with its longest waits.
pub(crate) const MAX_ARM7_STEP: u64 = 1024;

/// More master cycles than any one ARM9 instruction takes, a wait for the geometry FIFO apart: 16
/// words of data and three fetches, all from main RAM with no cache.
pub(crate) const MAX_ARM9_STEP: u64 = 256;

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

/// The wireless block on the ARM7's bus: 64 KiB, the upper half its second window.
const WIRELESS: u32 = 0x0480_0000;
const WIRELESS_WINDOW_1: u32 = 0x8000;

/// Whether `addr` is in the wireless block, whose times are its own.
pub(crate) const fn is_wireless(addr: u32) -> bool {
    addr & 0xFFFF_0000 == WIRELESS
}

/// Bus cycles of a first and a following halfword access to the wireless block at `addr`
/// (`wireless.md`, "Power and wait states").
// TODO(hw-unverified): a DMA transfer and an opcode fetch do not go through these waits
// (`wireless.md`, "Unverified").
const fn wireless_cycles(addr: u32, wait: u8) -> (u64, u64) {
    let (first, following) = if addr & WIRELESS_WINDOW_1 == 0 {
        (wait & 3, if wait & 1 << 2 == 0 { 6 } else { 4 })
    } else {
        ((wait >> 3) & 3, if wait & 1 << 5 == 0 { 10 } else { 4 })
    };
    let first = match first {
        0 => 10,
        1 => 8,
        2 => 6,
        _ => 18,
    };
    (first, following)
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

    /// `size` bytes of data are read or written at `addr` in the wireless block, whose waits WIFIWAITCNT
    /// (`wait`) sets. Its bus is a halfword wide, so a word is two accesses.
    pub(crate) fn wireless_data(&mut self, addr: u32, size: u32, wait: u8) {
        let addr = addr & !(size - 1);
        let sequential = self.next_data == Some(addr);
        let (first, following) = wireless_cycles(addr, wait);
        self.cycles += if sequential { following } else { first };
        if size == 4 {
            self.cycles += following;
        }
        self.next_data = Some(addr.wrapping_add(size));
        self.next_fetch = None;
    }

    /// Master cycles the instruction's accesses took.
    pub(crate) const fn spent(&self) -> u64 {
        self.cycles * BUS_CYCLE
    }
}

/// What of an address the ARM9 does not wait for: opcode fetches, data reads and data writes.
pub(crate) const CODE: u8 = 1 << 0;
pub(crate) const READ: u8 = 1 << 1;
pub(crate) const WRITE: u8 = 1 << 2;
/// A page is the smallest protection region, 4 KiB: all of it is served alike.
pub(crate) const PAGE_BITS: u32 = 12;

// TODO(hw-unverified): every cached access is a hit and the write buffer never fills
// (`memory-timing.md`, "Unverified").
/// Which addresses the ARM9 reaches through its caches or its write buffer
/// (`docs/hw/memory-timing.md`, "ARM9"): CP15's registers as a bus view last read them, so it is no
/// state. Making one costs a copy; a lookup goes through the regions, so the view remembers pages.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CacheMap(CacheRegisters);

impl CacheMap {
    /// The regions as `cp15` has them.
    pub(crate) fn from_cp15(cp15: &Cp15) -> Self {
        Self(cp15.cache_registers())
    }

    /// Nothing is cached.
    pub(crate) const NONE: Self = Self(CacheRegisters::OFF);

    /// What of the page `addr` is in is served without the bus, as [`CODE`], [`READ`] and [`WRITE`]
    /// bits: the highest enabled region that holds it decides, and nothing is while the protection
    /// unit is off.
    pub(crate) fn served(&self, addr: u32) -> u8 {
        if !self.0.enabled() {
            return 0;
        }
        let holds = |index: usize| {
            self.0.region(index).is_some_and(|(base, size_bits)| {
                u64::from(addr ^ base) >> size_bits.max(PAGE_BITS) == 0
            })
        };
        let Some(index) = (0..REGIONS).rev().find(|&index| holds(index)) else {
            return 0;
        };
        let (code, read, write) = self.0.served(index);
        (u8::from(code) * CODE) | (u8::from(read) * READ) | (u8::from(write) * WRITE)
    }
}

// TODO(hw-unverified): GBATEK's numbers, except the GBA slot's, here and in `arm9_data_cycles` (`memory-timing.md`,
// "Unverified").
/// Master cycles of one ARM9 opcode fetch of a word on the bus: never a following one.
const fn arm9_fetch_cycles(addr: u32) -> u64 {
    match addr >> 24 {
        0x02 => 18,
        0x05 | 0x06 => 10,
        _ => 8,
    }
}

/// Master cycles of one ARM9 data access on the bus.
const fn arm9_data_cycles(addr: u32, word: bool, sequential: bool) -> u64 {
    match (addr >> 24, word, sequential) {
        (0x02, true, false) => 20,
        (0x02, false, false) => 18,
        (0x05 | 0x06, true, false) => 10,
        (0x02 | 0x05 | 0x06, true, true) => 4,
        (_, _, false) => 8,
        (_, _, true) => 2,
    }
}

// TODO(hw-unverified): an opcode fetch and a data access never overlap, a branch waits for two
// fetches, a Thumb opcode that runs alone costs half a word's fetch, and an access is not rounded to
// the bus clock (`memory-timing.md`, "Unverified").
/// What the ARM9's accesses have cost in the instruction it is running, in master cycles. Nothing of
/// it lasts past the instruction, so it is not state.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Arm9Timing {
    /// The address that continues the instruction's data accesses on the bus.
    next_data: Option<u32>,
    cycles: u64,
}

impl Arm9Timing {
    /// An opcode of `size` bytes is fetched over the bus.
    pub(crate) fn fetch(&mut self, addr: u32, size: u32) {
        // Two Thumb opcodes come in one fetch of a word, so each is half of it.
        self.cycles += arm9_fetch_cycles(addr) * u64::from(size) / 4;
    }

    /// One word or less of data in a TCM, a cache or the write buffer.
    pub(crate) fn free_data(&mut self) {
        self.cycles += 1;
    }

    /// `size` bytes of data are read or written at `addr` over the bus.
    pub(crate) fn data(&mut self, addr: u32, size: u32) {
        let addr = addr & !(size - 1);
        self.cycles += arm9_data_cycles(addr, size == 4, self.next_data == Some(addr));
        self.next_data = Some(addr.wrapping_add(size));
    }

    /// Master cycles the instruction's accesses took.
    pub(crate) const fn spent(&self) -> u64 {
        self.cycles
    }
}

/// Bus cycles a DMA takes before and after its units.
const DMA_SETUP: u64 = 2;

/// Master cycles a DMA of `count` units (words when `word`, halfwords otherwise) takes, from the
/// memory at `source` to the one at `destination` (`docs/hw/dma.md`, "How long a transfer takes"). A
/// transfer that leaves the memory it starts in is timed as if it did not.
// TODO(hw-unverified): all but main RAM to main RAM (`dma.md`, "Unverified").
pub(crate) fn dma_cycles(arm9: bool, source: u32, destination: u32, count: u32, word: bool) -> u64 {
    // The ARM9's palette RAM is on a 16-bit bus as VRAM is.
    let region = |addr: u32| match addr >> 24 {
        0x05 if arm9 => Region::Vram,
        _ => Region::of(addr),
    };
    let (source, destination) = (region(source), region(destination));
    // Both in main RAM: each access breaks the run of the other side, so none is a following one.
    let broken = source == Region::Main && destination == Region::Main;
    let side = |region: Region| {
        let (first, next) = match (region, word) {
            (Region::Main, true) => (9, 2),
            (Region::Main, false) => (8, 1),
            // The ARM9 waits 3 cycles more for a first access.
            (Region::Vram, true) => (2 + 3 * u64::from(arm9), 2),
            (Region::Vram, false) | (Region::Other, _) => (1 + 3 * u64::from(arm9), 1),
        };
        let following = u64::from(count.saturating_sub(1));
        first + following * if broken { first } else { next }
    };
    (DMA_SETUP + side(source) + side(destination)) * BUS_CYCLE
}

#[cfg(test)]
mod tests;
