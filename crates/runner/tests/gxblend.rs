// SPDX-License-Identifier: Apache-2.0
//! The 3D layer blended over a 2D layer, observed through our own `gxblend` test ROM
//! (`testroms/gxblend/`): with BG0 as the first target, each 3D pixel is mixed with the layer below
//! by its own alpha, and BLDALPHA plays no part. The expected picture is worked out here from
//! `docs/hw/blending.md` ("The 3D layer"), pixel by pixel, from the layout the ROM's source lists. It
//! is never read back from the emulator: nothing below shares code with `ninge-core`.

use ninge_core::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ninge_runner::golden::{assert_deterministic, assert_frame_hash, assert_savestate_round_trip};
use ninge_runner::picture::{differences, top_after};

/// The swap waits for VBlank and the picture is drawn at line 214, so it shows from the next frame
/// on; the third frame is a whole one.
const FRAMES: u64 = 4;

/// A colour with the 5-bit channels `r`, `g`, `b`.
const fn rgb(r: u16, g: u16, b: u16) -> u16 {
    r | g << 5 | b << 10
}

const BACKDROP: u16 = rgb(10, 10, 10);
/// BG1's two colours, in turn every 8 pixels.
const COLUMNS: [u16; 2] = [rgb(2, 9, 30), rgb(28, 31, 0)];
const QUAD: u16 = rgb(31, 20, 3);
/// The quads: the left edge and the polygon's alpha.
const QUADS: [(usize, u16); 5] = [(16, 31), (64, 24), (112, 16), (160, 8), (208, 1)];
/// The first line BG1 does not cover.
const BG1_END: usize = 96;

/// The 3D colour `top` of alpha `alpha` over the 2D colour `below`: `(top x (A + 1) + below x (31 -
/// A)) / 32` per 5-bit channel.
fn over(top: u16, below: u16, alpha: u16) -> u16 {
    let channel = |shift: u16| {
        let (t, b) = ((top >> shift) & 31, (below >> shift) & 31);
        (t * (alpha + 1) + b * (31 - alpha)) / 32
    };
    rgb(channel(0), channel(5), channel(10))
}

/// The upper screen the ROM shows, as a grid of 15-bit colours.
fn expected() -> Vec<u16> {
    let mut grid = vec![BACKDROP; SCREEN_WIDTH * SCREEN_HEIGHT];
    (0..BG1_END).for_each(|y| {
        (0..SCREEN_WIDTH).for_each(|x| grid[y * SCREEN_WIDTH + x] = COLUMNS[x / 8 % 2]);
    });
    // Lines 24 to 143: with DISP3DCNT blending off every quad drops its lower and right edges.
    QUADS.iter().for_each(|&(left, alpha)| {
        (24..144).for_each(|y| {
            (left..left + 32).for_each(|x| {
                let at = y * SCREEN_WIDTH + x;
                // The backdrop is not a second target: the plain colour shows there.
                grid[at] = if y < BG1_END {
                    over(QUAD, grid[at], alpha)
                } else {
                    QUAD
                };
            });
        });
    });
    grid
}

#[test]
fn given_the_gxblend_rom_when_4_frames_run_then_the_upper_screen_shows_the_worked_out_picture() {
    assert_eq!(
        differences(&top_after("gxblend", FRAMES), &expected()),
        vec![]
    );
}

#[test]
fn given_the_gxblend_rom_when_4_frames_run_then_the_hashes_match_the_golden_file() {
    assert_frame_hash("gxblend", FRAMES);
}

#[test]
fn given_the_gxblend_rom_when_run_twice_then_the_frames_and_states_agree() {
    assert_deterministic("gxblend", FRAMES);
}

#[test]
fn given_a_state_saved_mid_run_when_loaded_and_run_on_then_it_matches_an_uninterrupted_run() {
    assert_savestate_round_trip("gxblend", 2, 2);
}
