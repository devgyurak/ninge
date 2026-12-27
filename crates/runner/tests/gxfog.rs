// SPDX-License-Identifier: Apache-2.0
//! Fog, observed through our own `gxfog` test ROM (`testroms/gxfog/`): the density looked up from
//! the depth, the blend towards FOG_COLOR, the polygon's fog bit, and the flag AND of a translucent
//! pixel. The expected picture is worked out here from `docs/hw/render-effects.md` ("Fog"), pixel
//! by
//! pixel, from the registers and coordinates the ROM's source lists. It is never read back from the
//! emulator: nothing below shares code with `ninge-core`.
//!
//! The quads are flat at z = -4096 + k, so their depth is k x FFFFFFh / 2000h (the model's mapping
//! of the view volume onto 24 bits, `rasterizer.md`, "Depth"). Fog works on 15 bits (the depth
//! without its low 9) and boundary n is 1000h + 100h x (n + 1).

use ninge_core::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ninge_runner::golden::{assert_deterministic, assert_frame_hash, assert_savestate_round_trip};
use ninge_runner::picture::{
    BLUE, REGION_COLS, REGION_ROWS, differences, paint_region as paint, top_after,
};

/// The swap waits for VBlank and the picture is drawn at line 214, so it shows from the next frame
/// on; the third frame is a whole one.
const FRAMES: u64 = 4;
const RED: u16 = 0x001F;
const GREEN: u16 = 0x03E0;
/// FOG_COLOR's colour, as the ROM writes it.
const FOG: [u16; 3] = [5, 20, 12];
const OFFSET: u32 = 0x1000;
/// 400h >> 2: the ROM's DISP3DCNT has a fog shift of 2.
const STEP: u32 = 0x100;

/// A channel of a 5-bit colour as 6 bits: `X x 2 + 1`, but 0 stays 0.
fn six(c: u16) -> u16 {
    if c == 0 { 0 } else { c * 2 + 1 }
}

/// FOG_TABLE entry `n`, as the ROM writes it.
fn table(n: u32) -> u32 {
    if n == 31 { 127 } else { (8 + 4 * n).min(126) }
}

/// The 15-bit depth fog compares for the quad at z = -4096 + `k`: the 24-bit depth without its low
/// 9
/// bits.
fn depth(k: u32) -> u32 {
    ((u64::from(k) * 0x00FF_FFFF / 0x2000) >> 9) as u32
}

/// The density at depth `d`: the first entry before boundary 0, the last past boundary 31, and
/// between two boundaries a linear interpolation of the two entries; 127 counts as 128.
fn density(d: u32) -> u32 {
    let first = OFFSET + STEP;
    let n = (d.max(first) - first) / STEP;
    let dens = if d < first {
        table(0)
    } else if n >= 31 {
        table(31)
    } else {
        let past = d - (first + n * STEP);
        table(n) + (table(n + 1) - table(n)) * past / STEP
    };
    [dens, 128][usize::from(dens == 127)]
}

/// `color` blended towards the fog colour by `dens` parts of 128, in 6 bits and narrowed.
fn fogged(color: u16, dens: u32) -> u16 {
    let channel = |shift: u16, fog: u16| {
        let (p, f) = (u32::from(six((color >> shift) & 31)), u32::from(six(fog)));
        (((f * dens + p * (128 - dens)) / 128) >> 1) as u16
    };
    channel(0, FOG[0]) | (channel(5, FOG[1]) << 5) | (channel(10, FOG[2]) << 10)
}

/// `new` blended over `old` with the 5-bit alpha 15, in 6 bits and narrowed.
fn blend15(old: u16, new: u16) -> u16 {
    let channel = |shift: u16| {
        let (o, n) = (six((old >> shift) & 31), six((new >> shift) & 31));
        ((n * 16 + o * 16) / 32) >> 1
    };
    channel(0) | (channel(5) << 5) | (channel(10) << 10)
}

/// The upper screen the ROM shows.
fn expected() -> Vec<u16> {
    let mut grid = vec![BLUE; SCREEN_WIDTH * SCREEN_HEIGHT];
    paint(&mut grid, 0, 0, |_, _| fogged(RED, density(depth(500))));
    paint(&mut grid, 1, 0, |_, _| fogged(RED, density(depth(1500))));
    paint(&mut grid, 2, 0, |_, _| fogged(RED, density(depth(2400))));
    paint(&mut grid, 0, 1, |_, _| fogged(RED, density(depth(3500))));
    // R5: the fog bit is clear.
    paint(&mut grid, 1, 1, |_, _| RED);
    // R6: the opaque quad has a clear fog bit and the translucent one (columns 184-231, lines
    // 102-138: with blending on it keeps its lower edge) a set one. The flag is ANDed, so it stays
    // clear: nothing is fogged, where a translucent pixel that replaced the flag would fog the
    // middle.
    paint(&mut grid, 2, 1, |_, _| RED);
    let (x0, y0) = (REGION_COLS[2] + 8, REGION_ROWS[1] + 6);
    (y0..=y0 + 36).for_each(|y| {
        (x0..x0 + 48).for_each(|x| grid[y * SCREEN_WIDTH + x] = blend15(RED, GREEN));
    });
    grid
}

#[test]
fn given_the_gxfog_rom_when_4_frames_run_then_the_upper_screen_shows_the_worked_out_picture() {
    assert_eq!(
        differences(&top_after("gxfog", FRAMES), &expected()),
        vec![]
    );
}

#[test]
fn given_the_gxfog_rom_when_4_frames_run_then_the_hashes_match_the_golden_file() {
    assert_frame_hash("gxfog", FRAMES);
}

#[test]
fn given_the_gxfog_rom_when_run_twice_then_the_frames_and_states_agree() {
    assert_deterministic("gxfog", FRAMES);
}

#[test]
fn given_a_state_saved_mid_run_when_loaded_and_run_on_then_it_matches_an_uninterrupted_run() {
    assert_savestate_round_trip("gxfog", 2, 2);
}
