// SPDX-License-Identifier: Apache-2.0
//! Toon and highlight shading, observed through our own `gxtoon` test ROM (`testroms/gxtoon/`):
//! polygon mode 2 takes its colour from TOON_TABLE indexed by the vertex red, with or without a
//! texture and with or without alpha. The expected pictures are worked out here from
//! `docs/hw/render-effects.md`, pixel by pixel, from the table, texture and coordinates the ROM's
//! source lists. They are never read back from the emulator: nothing below shares code with
//! `ninge-core`.
//!
//! The ROM shows toon shading at first and sets DISP3DCNT bit 1 (highlight) after its sixth VBlank,
//! so the picture after `TOON_FRAMES` is the toon one and the picture after `HIGHLIGHT_FRAMES` the
//! highlight one.

use ninge_core::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ninge_runner::golden::{assert_deterministic, assert_frame_hash, assert_savestate_round_trip};
use ninge_runner::picture::{
    BLUE, REGION_COLS, REGION_ROWS, differences, paint_region as paint, palette_colour as colour,
    top_after,
};

/// The swap waits for VBlank and the picture is drawn at line 214, so it shows from the next frame
/// on; the third frame is a whole one.
const TOON_FRAMES: u64 = 4;
/// Well after the sixth VBlank, which sets the highlight bit.
const HIGHLIGHT_FRAMES: u64 = 10;

/// A channel of a 5-bit colour as 6 bits: `X x 2 + 1`, but 0 stays 0.
fn six(c: u16) -> u16 {
    if c == 0 { 0 } else { c * 2 + 1 }
}

/// A 6-bit colour channel as the 5-bit one the output keeps (the low bit dropped).
fn narrow(c6: u16) -> u16 {
    c6 >> 1
}

/// The ROM's TOON_TABLE entry `k`.
fn table(k: u16) -> u16 {
    colour(k)
}

/// `texel` shaded by the table colour `shade`, channel by channel in 6 bits: `((t + 1) x (s + 1) -
/// 1) / 64`, plus `s` for highlight, held at 63.
fn shaded(texel: u16, shade: u16, highlight: bool) -> u16 {
    let channel = |shift: u16| {
        let (t, s) = (six((texel >> shift) & 31), six((shade >> shift) & 31));
        let toon = ((t + 1) * (s + 1) - 1) / 64;
        narrow([toon, (toon + s).min(63)][usize::from(highlight)])
    };
    channel(0) | (channel(5) << 5) | (channel(10) << 10)
}

/// The colour of a polygon of mode 2 with no texture: the table colour, and for highlight the table
/// colour added to itself, as a white texel gives.
fn flat(shade: u16, highlight: bool) -> u16 {
    shaded(0x7FFF, shade, highlight)
}

/// `new` blended over `old` (both 15-bit) with the 5-bit alpha `alpha`.
fn blend(old: u16, new: u16, alpha: u16) -> u16 {
    let channel = |shift: u16| {
        let (o, n) = (six((old >> shift) & 31), six((new >> shift) & 31));
        narrow((n * (alpha + 1) + o * (31 - alpha)) / 32)
    };
    channel(0) | (channel(5) << 5) | (channel(10) << 10)
}

/// The upper screen the ROM shows, as a grid of 15-bit colours.
fn expected(highlight: bool) -> Vec<u16> {
    let mut grid = vec![BLUE; SCREEN_WIDTH * SCREEN_HEIGHT];
    // The texture's texel (x, y) is colour(x + 8y); the quad shows it at 8x6 pixels per texel.
    let texel = |x: usize, y: usize| colour((x / 8 + 8 * (y / 6)) as u16);
    // R1: four stripes of 16 pixels, vertex red 0, 1, 16 and 31: the table entry of that red, and
    // twice that (held at 63) in highlight.
    paint(&mut grid, 0, 0, |x, _| {
        flat(table([0, 1, 16, 31][x / 16]), highlight)
    });
    // R2: vertex red 9, alpha 15 over the opaque blue rear plane. With blending on a translucent
    // polygon keeps its lower edge (one more line, 48 below the top) but not a vertical right one.
    let translucent = blend(BLUE, flat(table(9), highlight), 15);
    paint(&mut grid, 1, 0, |_, _| translucent);
    let lower = (REGION_ROWS[0] + 48) * SCREEN_WIDTH + REGION_COLS[1];
    grid[lower..lower + 64].fill(translucent);
    // R3 and R5: the texture shaded by the table entry of vertex red 31 and 8.
    paint(&mut grid, 2, 0, |x, y| {
        shaded(texel(x, y), table(31), highlight)
    });
    paint(&mut grid, 1, 1, |x, y| {
        shaded(texel(x, y), table(8), highlight)
    });
    // R4: a mode 0 control quad: the vertex colour 20, 3, 9 as it is.
    paint(&mut grid, 0, 1, |_, _| 20 | (3 << 5) | (9 << 10));
    grid
}

#[test]
fn given_the_gxtoon_rom_when_4_frames_run_then_the_upper_screen_shows_the_toon_picture() {
    assert_eq!(
        differences(&top_after("gxtoon", TOON_FRAMES), &expected(false)),
        vec![]
    );
}

#[test]
fn given_the_gxtoon_rom_when_10_frames_run_then_the_upper_screen_shows_the_highlight_picture() {
    assert_eq!(
        differences(&top_after("gxtoon", HIGHLIGHT_FRAMES), &expected(true)),
        vec![]
    );
}

#[test]
fn given_the_gxtoon_rom_when_4_and_10_frames_run_then_the_hashes_match_the_golden_file() {
    assert_frame_hash("gxtoon", TOON_FRAMES);
    assert_frame_hash("gxtoon", HIGHLIGHT_FRAMES);
}

#[test]
fn given_the_gxtoon_rom_when_run_twice_then_the_frames_and_states_agree() {
    assert_deterministic("gxtoon", HIGHLIGHT_FRAMES);
}

#[test]
fn given_a_state_saved_mid_run_when_loaded_and_run_on_then_it_matches_an_uninterrupted_run() {
    assert_savestate_round_trip("gxtoon", 2, 8);
}
