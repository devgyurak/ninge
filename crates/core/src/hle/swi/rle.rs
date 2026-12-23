// SPDX-License-Identifier: Apache-2.0
//! The run-length decompression SWIs (`docs/hw/hle-swi.md`, "The copy, math and decompression
//! SWIs"). The decoder talks to the same [`Stream`] as LZ77, so the byte and the halfword forms are
//! the ones defined there.

use super::lz77::{Stream, byte_stream, halfword_stream};
use crate::cpu::Bus;

/// Flag byte bit 7: a run (1) or literals (0); bits 0-6 hold the length.
const RUN: u8 = 1 << 7;
const LENGTH_MASK: u8 = 0x7F;
/// The shortest run and the shortest string of literals: what a length field of 0 means.
const MIN_RUN: u32 = 3;
const MIN_LITERALS: u32 = 1;

/// Decodes `size` bytes of output from the data after the header: a flag byte, then one byte to
/// repeat or the literals. An item that would pass `size` is cut.
// TODO(hw-unverified): the cut (`hle-swi.md`, "Unverified").
pub(super) fn decode<S: Stream>(size: u32, stream: &mut S) {
    let mut left = size;
    while left != 0 {
        let flag = stream.next();
        let field = u32::from(flag & LENGTH_MASK);
        let length = match flag & RUN != 0 {
            true => {
                let length = (field + MIN_RUN).min(left);
                let byte = stream.next();
                (0..length).for_each(|_| stream.put(byte));
                length
            }
            false => {
                let length = (field + MIN_LITERALS).min(left);
                for _ in 0..length {
                    let byte = stream.next();
                    stream.put(byte);
                }
                length
            }
        };
        left -= length;
    }
}

/// SWI 14h: decodes the stream at `src` to byte writes at `dst`.
// TODO(hw-unverified): the type nibble of the header is not checked (`hle-swi.md`, "Unverified").
pub(super) fn decode_wram<B: Bus>(bus: &mut B, src: u32, dst: u32) {
    let (size, mut stream) = byte_stream(bus, src, dst);
    decode(size, &mut stream);
}

/// SWI 15h: decodes the stream at `src` to halfword writes at `dst`.
// TODO(hw-unverified): the callbacks the DS form takes in R3 are not used (`hle-swi.md`,
// "Unverified").
pub(super) fn decode_vram<B: Bus>(bus: &mut B, src: u32, dst: u32) {
    let (size, mut stream) = halfword_stream(bus, src, dst);
    decode(size, &mut stream);
}
