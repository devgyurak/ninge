// SPDX-License-Identifier: Apache-2.0
//! Edge marking, observed through our own `gxedgemark` test ROM (`testroms/gxedgemark/`): the
//! outline of opaque polygons against pixels of another polygon ID and a greater depth. The
//! expected picture is worked out here from `docs/hw/render-effects.md` ("Edge marking"), pixel by
//! pixel, from the coordinates the ROM's source lists. It is never read back from the emulator:
//! nothing below shares code with `ninge-core`.
//!
//! With edge marking on a quad keeps its lower edge but not a vertical right one, so a quad from
//! `x0` to `x1` and from line `y0` to `y1` covers columns `x0..x1` and lines `y0..=y1`. Its edge
//! pixels are the first and last column and the first and last line.

use ninge_core::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ninge_runner::golden::{assert_deterministic, assert_frame_hash, assert_savestate_round_trip};
use ninge_runner::picture::{BLUE, differences, palette_colour as colour, top_after};

/// The swap waits for VBlank and the picture is drawn at line 214, so it shows from the next frame
/// on; the third frame is a whole one.
const FRAMES: u64 = 4;
const RED: u16 = 0x001F;
const GREEN: u16 = 0x03E0;

/// The ROM's EDGE_COLOR entry `k`.
fn edge(k: u16) -> u16 {
    colour(40 + k)
}

/// A grid of 15-bit colours of the upper screen.
struct Grid(Vec<u16>);

impl Grid {
    fn set(&mut self, x: usize, y: usize, color: u16) {
        self.0[y * SCREEN_WIDTH + x] = color;
    }

    /// The quad `x0..x1` by `y0..=y1` in `color`.
    fn quad(&mut self, (x0, x1): (usize, usize), (y0, y1): (usize, usize), color: u16) {
        (y0..=y1).for_each(|y| (x0..x1).for_each(|x| self.set(x, y, color)));
    }

    /// The first and last column and the first and last line of that quad in `color`.
    fn outline(&mut self, (x0, x1): (usize, usize), (y0, y1): (usize, usize), color: u16) {
        (y0..=y1).for_each(|y| {
            self.set(x0, y, color);
            self.set(x1 - 1, y, color);
        });
        (x0..x1).for_each(|x| {
            self.set(x, y0, color);
            self.set(x, y1, color);
        });
    }

    /// Column `x` from line `y0` to `y1` in `color`.
    fn column(&mut self, x: usize, (y0, y1): (usize, usize), color: u16) {
        (y0..=y1).for_each(|y| self.set(x, y, color));
    }
}

/// The upper screen the ROM shows.
fn expected() -> Vec<u16> {
    let mut grid = Grid(vec![BLUE; SCREEN_WIDTH * SCREEN_HEIGHT]);
    let top = (24, 72);
    let bottom = (96, 144);
    // R1: one quad of ID 1 against the rear plane's ID 0.
    grid.quad((16, 80), top, RED);
    grid.outline((16, 80), top, edge(0));
    // R2: two quads of ID 1: the outline of the pair, nothing between them.
    grid.quad((96, 160), top, RED);
    grid.outline((96, 160), top, edge(0));
    // R3: IDs 1 and 2 at one depth: the outline of the pair; the depth is not less, so nothing
    // between them either. Both IDs share EDGE_COLOR[0].
    grid.quad((176, 208), top, RED);
    grid.quad((208, 240), top, GREEN);
    grid.outline((176, 240), top, edge(0));
    // R4: a far quad of ID 1 (columns 16-47) and a near quad of ID 2 (48-79): the outline of the
    // pair, and the near quad's first column, whose left neighbour is farther and of another ID.
    grid.quad((16, 48), bottom, RED);
    grid.quad((48, 80), bottom, GREEN);
    grid.outline((16, 80), bottom, edge(0));
    grid.column(48, bottom, edge(0));
    // R5: ID 9 takes EDGE_COLOR[9 >> 3].
    grid.quad((96, 160), bottom, RED);
    grid.outline((96, 160), bottom, edge(1));
    // R6: ID 0 is the rear plane's ID: no edge anywhere.
    grid.quad((176, 240), bottom, RED);
    grid.0
}

#[test]
fn given_the_gxedgemark_rom_when_4_frames_run_then_the_upper_screen_shows_the_worked_out_picture() {
    assert_eq!(
        differences(&top_after("gxedgemark", FRAMES), &expected()),
        vec![]
    );
}

#[test]
fn given_the_gxedgemark_rom_when_4_frames_run_then_the_hashes_match_the_golden_file() {
    assert_frame_hash("gxedgemark", FRAMES);
}

#[test]
fn given_the_gxedgemark_rom_when_run_twice_then_the_frames_and_states_agree() {
    assert_deterministic("gxedgemark", FRAMES);
}

#[test]
fn given_a_state_saved_mid_run_when_loaded_and_run_on_then_it_matches_an_uninterrupted_run() {
    assert_savestate_round_trip("gxedgemark", 2, 2);
}
