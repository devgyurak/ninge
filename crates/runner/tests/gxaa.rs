// SPDX-License-Identifier: Apache-2.0
//! Anti-aliasing, observed through our own `gxaa` test ROM (`testroms/gxaa/`): the pixel a vertical
//! left edge falls in is drawn with an alpha of the covered part of its width. The expected picture
//! is worked out here from `docs/hw/render-effects.md` ("Anti-aliasing"), pixel by pixel, from the
//! coordinates the ROM's source lists. It is never read back from the emulator: nothing below
//! shares code with `ninge-core`.
//!
//! Anti-aliasing is the model's own, not a hardware fact: this test says the emulator follows the
//! note. A quad with anti-aliasing on keeps its lower edge but not a vertical right one, so a
//! region's quad covers 49 lines and 64 columns from the edge's pixel.

use ninge_core::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ninge_runner::golden::{assert_deterministic, assert_frame_hash, assert_savestate_round_trip};
use ninge_runner::picture::{BLUE, REGION_COLS, REGION_ROWS, differences, top_after};

/// The swap waits for VBlank and the picture is drawn at line 214, so it shows from the next frame
/// on; the third frame is a whole one.
const FRAMES: u64 = 4;
const RED: u16 = 0x001F;

/// A channel of a 5-bit colour as 6 bits: `X x 2 + 1`, but 0 stays 0.
fn six(c: u16) -> u16 {
    if c == 0 { 0 } else { c * 2 + 1 }
}

/// Red at the 5-bit alpha `alpha` blended over the opaque blue rear plane, in 6 bits and narrowed;
/// alpha 31 is opaque red.
fn over_blue(alpha: u16) -> u16 {
    let channel = |shift: u16, new: u16, old: u16| {
        let (n, o) = (six((new >> shift) & 31), six((old >> shift) & 31));
        ((n * (alpha + 1) + o * (31 - alpha)) / 32) >> 1
    };
    let blended = |shift| channel(shift, RED, BLUE);
    [RED, blended(0) | (blended(5) << 5) | (blended(10) << 10)][usize::from(alpha != 31)]
}

/// The upper screen the ROM shows.
fn expected() -> Vec<u16> {
    let mut grid = vec![BLUE; SCREEN_WIDTH * SCREEN_HEIGHT];
    // Each region's edge pixel alpha: 16.25, 16.5, 16.75 (a quarter, a half, three quarters in),
    // 16 + 1/32 (248/256 covered, 31), 16 + 2/32 (240/256, 30) and 16 + 31/32 (8/256, 1).
    let alphas = [24, 16, 8, 31, 30, 1];
    alphas.iter().enumerate().for_each(|(k, &alpha)| {
        let (x0, y0) = (REGION_COLS[k % 3], REGION_ROWS[k / 3]);
        (y0..=y0 + 48).for_each(|y| {
            grid[y * SCREEN_WIDTH + x0] = over_blue(alpha);
            (x0 + 1..x0 + 64).for_each(|x| grid[y * SCREEN_WIDTH + x] = RED);
        });
    });
    grid
}

#[test]
fn given_the_gxaa_rom_when_4_frames_run_then_the_upper_screen_shows_the_worked_out_picture() {
    assert_eq!(differences(&top_after("gxaa", FRAMES), &expected()), vec![]);
}

#[test]
fn given_the_gxaa_rom_when_4_frames_run_then_the_hashes_match_the_golden_file() {
    assert_frame_hash("gxaa", FRAMES);
}

#[test]
fn given_the_gxaa_rom_when_run_twice_then_the_frames_and_states_agree() {
    assert_deterministic("gxaa", FRAMES);
}

#[test]
fn given_a_state_saved_mid_run_when_loaded_and_run_on_then_it_matches_an_uninterrupted_run() {
    assert_savestate_round_trip("gxaa", 2, 2);
}
