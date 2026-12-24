// SPDX-License-Identifier: Apache-2.0
//! W_RANDOM's generator (`docs/hw/wireless.md`, "W_RANDOM"): a value that depends on the clock alone,
//! so a run repeats it.

/// How many values the sequence goes through before it repeats.
const PERIOD: usize = 0x5FD;
/// Master cycles in one step: a cycle of the 33 MHz clock.
const STEP_CYCLES: u64 = 2;

/// The value after `x`: an 11-bit rotation left by one, with bit 0 of `x` flipped in.
const fn next(x: u16) -> u16 {
    let rotated = ((x << 1) | (x >> 10)) & 0x7FF;
    (x & 1) ^ rotated
}

/// The whole sequence from 1.
// TODO(hw-unverified): where the sequence starts at power-on (`wireless.md`, "Unverified").
static SEQUENCE: [u16; PERIOD] = {
    let mut values = [1; PERIOD];
    let mut i = 1;
    while i < PERIOD {
        values[i] = next(values[i - 1]);
        i += 1;
    }
    values
};

/// The generator's value at master time `now`.
pub(super) fn random_at(now: u64) -> u16 {
    let step = (now / STEP_CYCLES) % PERIOD as u64;
    SEQUENCE[step as usize]
}
