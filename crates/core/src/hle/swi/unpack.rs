// SPDX-License-Identifier: Apache-2.0
//! BitUnPack (`docs/hw/hle-swi.md`, "The copy, math and decompression SWIs"): units of 1 to 8 bits
//! widened to units of 1 to 32 bits, written as whole words.

use crate::cpu::Bus;

/// The unpack information's last word: the offset in bits 0-30, and bit 31 to add it to zero units.
const OFFSET_MASK: u32 = 0x7FFF_FFFF;
const ZERO_FLAG: u32 = 1 << 31;

/// SWI 10h: the bytes at `src`, taken apart into units from bit 0 up, become words at `dst`. `info`
/// points at the source length in bytes (16 bits), the source and destination unit widths in bits
/// (8 bits each) and the offset word.
// TODO(hw-unverified): a width GBATEK does not list does nothing, a unit wider than its destination
// is cut, a last word that is not full is not written, the destination is aligned down, and the bit
// order holds at every width (`hle-swi.md`, "Unverified").
pub(super) fn bit_unpack<B: Bus>(bus: &mut B, src: u32, dst: u32, info: u32) {
    let length = u32::from(bus.read16(info));
    let from = u32::from(bus.read8(info.wrapping_add(2)));
    let to = u32::from(bus.read8(info.wrapping_add(3)));
    let offset = bus.read32(info.wrapping_add(4));
    if !matches!(from, 1 | 2 | 4 | 8) || !matches!(to, 1 | 2 | 4 | 8 | 16 | 32) {
        return;
    }
    let from_mask = u32::MAX >> (32 - from);
    let to_mask = u32::MAX >> (32 - to);
    let (mut word, mut filled, mut at) = (0, 0, dst & !3);
    for i in 0..length {
        let byte = u32::from(bus.read8(src.wrapping_add(i)));
        for shift in (0..8).step_by(from as usize) {
            let unit = byte >> shift & from_mask;
            let moved = match unit != 0 || offset & ZERO_FLAG != 0 {
                true => unit.wrapping_add(offset & OFFSET_MASK),
                false => 0,
            };
            word |= (moved & to_mask) << filled;
            filled += to;
            if filled == u32::BITS {
                bus.write32(at, word);
                at = at.wrapping_add(4);
                (word, filled) = (0, 0);
            }
        }
    }
}
