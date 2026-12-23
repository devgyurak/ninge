// SPDX-License-Identifier: Apache-2.0
//! CpuSet and CpuFastSet (`docs/hw/hle-swi.md`, "The copy, math and decompression SWIs").
//! Memory is reached through the calling CPU's bus view, so a write to an I/O register or VRAM is
//! what an instruction's write would be.

use crate::cpu::Bus;

/// `R2` bits 0-20: the unit count.
const COUNT_MASK: u32 = 0x1F_FFFF;
/// `R2` bit 24: fill instead of copy. Bit 26: 32-bit units instead of 16-bit.
const FILL: u32 = 1 << 24;
const WIDE: u32 = 1 << 26;
/// The end of the ARM7's BIOS area, which starts at address 0 (`hle-swi.md`, "The BIOS area").
const ARM7_BIOS_END: u32 = 0x4000;

/// Whether the ARM7 BIOS refuses the copy: its source starts or ends in the BIOS area. `unit` is
/// the unit size in bytes. The ARM9 BIOS has no such check (`hle-swi.md`, "The copy, math and
/// decompression SWIs").
// TODO(hw-unverified): the end is one past the last unit, and a fill is checked over its whole count
// although it reads one unit (`hle-swi.md`, "Unverified").
fn refused<const ARM9: bool>(src: u32, count: u32, unit: u32) -> bool {
    !ARM9 && (src < ARM7_BIOS_END || src.wrapping_add(count * unit) < ARM7_BIOS_END)
}

/// CpuSet: `count` halfwords or words copied from `src` to `dst`, or one unit read at `src` and
/// written `count` times. A count of 0 does nothing.
// TODO(hw-unverified): the count of 0, the ignored control bits, the addresses aligned down to the
// unit and the registers left as they were are the model's (`hle-swi.md`, "Unverified").
pub(super) fn cpu_set<const ARM9: bool, B: Bus>(bus: &mut B, src: u32, dst: u32, control: u32) {
    let count = control & COUNT_MASK;
    let unit = if control & WIDE != 0 { 4 } else { 2 };
    if refused::<ARM9>(src, count, unit) {
        return;
    }
    match (control & FILL != 0, control & WIDE != 0) {
        (false, false) => copy16(bus, src & !1, dst & !1, count),
        (false, true) => copy32(bus, src & !3, dst & !3, count),
        (true, false) => fill16(bus, src & !1, dst & !1, count),
        (true, true) => fill32(bus, src & !3, dst & !3, count),
    }
}

/// CpuFastSet: words only, exactly `count` of them. The DS moves the words left over after its
/// 32-byte blocks one by one, where the GBA rounded the count up.
// TODO(hw-unverified): the count of 0, the ignored control bits and the alignment are the model's
// (`hle-swi.md`, "Unverified").
pub(super) fn cpu_fast_set<const ARM9: bool, B: Bus>(
    bus: &mut B,
    src: u32,
    dst: u32,
    control: u32,
) {
    let count = control & COUNT_MASK;
    if refused::<ARM9>(src, count, 4) {
        return;
    }
    match control & FILL != 0 {
        false => copy32(bus, src & !3, dst & !3, count),
        true => fill32(bus, src & !3, dst & !3, count),
    }
}

fn copy16<B: Bus>(bus: &mut B, src: u32, dst: u32, count: u32) {
    (0..count).for_each(|i| {
        let unit = bus.read16(src.wrapping_add(2 * i));
        bus.write16(dst.wrapping_add(2 * i), unit);
    });
}

fn copy32<B: Bus>(bus: &mut B, src: u32, dst: u32, count: u32) {
    (0..count).for_each(|i| {
        let unit = bus.read32(src.wrapping_add(4 * i));
        bus.write32(dst.wrapping_add(4 * i), unit);
    });
}

fn fill16<B: Bus>(bus: &mut B, src: u32, dst: u32, count: u32) {
    if count != 0 {
        let unit = bus.read16(src);
        (0..count).for_each(|i| bus.write16(dst.wrapping_add(2 * i), unit));
    }
}

fn fill32<B: Bus>(bus: &mut B, src: u32, dst: u32, count: u32) {
    if count != 0 {
        let unit = bus.read32(src);
        (0..count).for_each(|i| bus.write32(dst.wrapping_add(4 * i), unit));
    }
}
