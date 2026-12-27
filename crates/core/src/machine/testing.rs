// SPDX-License-Identifier: Apache-2.0
//! Test fixture: bus access on a whole `Machine`, the way a CPU step reaches it. The views split-borrow
//! the machine's fields, so a register write schedules its timers like a real instruction's does.

use crate::bus::{Arm7View, Arm9View, TcmConfig};
use crate::cpu::ARM9_INSTRUCTION_COST;
use crate::machine::Machine;

impl Machine {
    /// Turns the ARM9's caches on for every address, so that each of its instructions takes one
    /// master cycle (`docs/hw/memory-timing.md`, "ARM9"): the tests about events and clocks count in
    /// instructions.
    pub(crate) fn cache_everything(&mut self) {
        // Region 0 is all 4 GiB; its opcodes, data and writes are all served without the bus.
        self.arm9.write_cp15(6, 0, 0, 0x3F);
        self.arm9.write_cp15(2, 0, 0, 1);
        self.arm9.write_cp15(2, 0, 1, 1);
        self.arm9.write_cp15(3, 0, 0, 1);
        let control = self.arm9.cp15().control();
        self.arm9
            .write_cp15(1, 0, 0, control | 1 << 12 | 1 << 2 | 1);
    }

    /// As [`Machine::cache_everything`], but the registers are reached over the bus, as in a program: a
    /// region over the I/O area, 16 MiB at 04000000h, is not cached.
    pub(crate) fn cache_everything_but_io(&mut self) {
        self.arm9.write_cp15(6, 1, 0, 0x0400_0000 | 23 << 1 | 1);
        self.cache_everything();
    }

    /// The ARM9's bus at the master clock, with the TCM as CP15 has it.
    pub(crate) fn bus9(&mut self) -> Arm9View<'_> {
        let tcm = TcmConfig::from_cp15(self.arm9.cp15());
        let mut view = Arm9View::new(
            &mut self.memory,
            &mut self.io,
            &mut self.scheduler,
            &self.rom,
            tcm,
        );
        let now = view.clock();
        view.begin_step(now, now.saturating_add(ARM9_INSTRUCTION_COST));
        view
    }

    /// The ARM7's bus at its own clock `now`.
    pub(crate) fn bus7(&mut self, now: u64) -> Arm7View<'_> {
        Arm7View::new(
            &mut self.memory,
            &mut self.io,
            &mut self.scheduler,
            &self.rom,
            now,
        )
    }
}
