// SPDX-License-Identifier: Apache-2.0
//! Polygons whose attributes combine across the three axes of a drawn polygon (its shape, its
//! pass and its colour mode), pinned to what the model draws (`docs/hw/rasterizer.md`, "Which
//! pixels a polygon covers", "Shadow polygons"). Where a combination is the model's own choice the
//! expected value is that choice, not a hardware fact.

use super::*;
use crate::gpu3d::raster::setup::{ColorMode, Pass, Shape, color_mode_of, pass_of, shape_of};
use crate::gpu3d::raster::texture::Tex;

/// POLYGON_ATTR bit 13: a one-dot polygon draws behind DISP_1DOT_DEPTH too.
const ONE_DOT: u32 = 1 << 13;
const SHADOW_MODE: u32 = 3 << 4;
const FRONT_ONLY: u32 = 0x80;
/// Alpha 0: a wire frame.
const WIRE: u32 = FRONT_BACK | 7 << 24 | ONE_DOT;
const NEAR: i32 = -1000;
const BLACK: u16 = 0;

/// A pixel's `(colour, alpha)`.
fn pixel(lines: &[Line3d], x: usize, y: usize) -> (u16, u8) {
    let p = at(lines, x, y);
    (p.color, p.alpha)
}

#[test]
fn given_a_wire_polygon_on_one_row_when_drawn_then_the_edge_covers_the_whole_row_span() {
    // The wire path wins over the level-polygon rule: the right end draws too.
    let lines = draw(&scene(&[(WIRE, quad(10, 20, 14, 20, 0, RED))]), 0, &regs());
    assert_eq!(covered(&lines), rect(10, 20, 14, 20));
}

#[test]
fn given_a_filled_polygon_on_one_row_when_drawn_then_the_last_pixel_is_dropped() {
    let lines = draw(
        &scene(&[(opaque(1), quad(10, 20, 14, 20, 0, RED))]),
        0,
        &regs(),
    );
    assert_eq!(covered(&lines), rect(10, 20, 13, 20));
}

#[test]
fn given_a_wire_polygon_that_rounds_to_one_dot_when_drawn_then_it_draws_one_opaque_dot() {
    // The dot wins over the wire: one pixel at alpha 31, not an outline.
    let lines = draw(&scene(&[(WIRE, quad(10, 20, 10, 20, 0, RED))]), 0, &regs());
    assert_eq!(
        (covered(&lines), pixel(&lines, 10, 20)),
        (vec![(10, 20)], (RED, 31))
    );
}

#[test]
fn given_a_wire_shadow_polygon_drawn_before_the_floor_when_drawn_then_the_floor_covers_it() {
    // A shadow polygon of alpha 0 draws as a wire frame and sorts with the opaque polygons, in the
    // order they were made, so the floor that follows it overdraws it. TODO(hw-unverified): the
    // model's choice (`rasterizer.md`, "Unverified").
    let shadow = SHADOW_MODE | FRONT_ONLY | 1 << 24;
    let polygons = [
        (shadow, quad(10, 10, 14, 14, NEAR, BLACK)),
        (opaque(2), quad(0, 0, 60, 60, 0, RED)),
    ];
    let lines = draw(&scene(&polygons), 0, &regs());
    assert_eq!(pixel(&lines, 10, 12), (RED, 31));
}

#[test]
fn given_a_wire_shadow_polygon_drawn_after_the_floor_when_drawn_then_its_edge_is_black() {
    let shadow = SHADOW_MODE | FRONT_ONLY | 1 << 24;
    let polygons = [
        (opaque(2), quad(0, 0, 60, 60, 0, RED)),
        (shadow, quad(10, 10, 14, 14, NEAR, BLACK)),
    ];
    let lines = draw(&scene(&polygons), 0, &regs());
    assert_eq!(
        (pixel(&lines, 10, 12), pixel(&lines, 12, 12)),
        ((0, 31), (RED, 31))
    );
}

// TEXIMAGE_PARAM format field (bits 26-28) and POLYGON_ATTR bits used by the classification tables.
const A3I5: u32 = 1 << 26;
const COLORS256: u32 = 4 << 26;
const UPDATE_DEPTH: u32 = 1 << 11;
const DECAL_MODE: u32 = 1 << 4;
const TOON_MODE: u32 = 2 << 4;
const HIGHLIGHT: u16 = 1 << 1;

/// POLYGON_ATTR with alpha `alpha` and ID `id`, plus `bits`.
fn attr(alpha: u32, id: u32, bits: u32) -> u32 {
    alpha << 16 | id << 24 | bits
}

/// The cases of `pass_of` that differ from the wanted pass, as `(index, got)`.
fn pass_mismatches() -> Vec<(usize, Pass)> {
    // (POLYGON_ATTR, TEXIMAGE_PARAM, wanted): `textures.md` for the texture rows, `rasterizer.md`,
    // "Shadow polygons" for the shadow rows.
    let cases: [(u32, u32, Pass); 14] = [
        (attr(31, 1, 0), 0, Pass::Opaque),
        (attr(0, 1, 0), 0, Pass::Opaque),
        (
            attr(15, 1, 0),
            0,
            Pass::Translucent {
                update_depth: false,
            },
        ),
        (
            attr(15, 1, UPDATE_DEPTH),
            0,
            Pass::Translucent { update_depth: true },
        ),
        (attr(31, 1, 0), COLORS256, Pass::Opaque),
        (
            attr(31, 1, 0),
            A3I5,
            Pass::Translucent {
                update_depth: false,
            },
        ),
        (attr(31, 1, DECAL_MODE), A3I5, Pass::Opaque),
        (
            attr(31, 0, SHADOW_MODE),
            0,
            Pass::ShadowMask {
                new_volume: false,
                translucent: true,
            },
        ),
        (
            attr(15, 0, SHADOW_MODE),
            0,
            Pass::ShadowMask {
                new_volume: false,
                translucent: true,
            },
        ),
        (
            attr(0, 0, SHADOW_MODE),
            0,
            Pass::ShadowMask {
                new_volume: false,
                translucent: false,
            },
        ),
        (
            attr(15, 2, SHADOW_MODE),
            0,
            Pass::ShadowDraw { translucent: true },
        ),
        (
            attr(0, 2, SHADOW_MODE),
            0,
            Pass::ShadowDraw { translucent: false },
        ),
        (
            attr(31, 2, SHADOW_MODE),
            0,
            Pass::ShadowDraw { translucent: true },
        ),
        // A shadow polygon takes no texture, so a texture changes nothing.
        (
            attr(15, 2, SHADOW_MODE),
            A3I5,
            Pass::ShadowDraw { translucent: true },
        ),
    ];
    cases
        .iter()
        .enumerate()
        .map(|(i, &(a, tex, want))| {
            // The caller parses no texture for a shadow polygon.
            let tex = Tex::parse(tex, 0).filter(|_| a & SHADOW_MODE != SHADOW_MODE);
            (i, pass_of(a, color_mode_of(a, 0), tex), want)
        })
        .filter(|(_, got, want)| got != want)
        .map(|(i, got, _)| (i, got))
        .collect()
}

#[test]
fn given_polygon_attributes_and_textures_when_classified_then_each_has_the_wanted_pass() {
    assert_eq!(pass_mismatches(), vec![]);
}

/// The cases of `color_mode_of` that differ from the wanted mode, as `(index, got)`.
fn color_mode_mismatches() -> Vec<(usize, ColorMode)> {
    let cases: [(u32, u16, ColorMode); 8] = [
        (0, 0, ColorMode::Modulate),
        (0, HIGHLIGHT, ColorMode::Modulate),
        (DECAL_MODE, 0, ColorMode::Decal),
        (DECAL_MODE, HIGHLIGHT, ColorMode::Decal),
        (TOON_MODE, 0, ColorMode::Toon),
        (TOON_MODE, HIGHLIGHT, ColorMode::Highlight),
        (SHADOW_MODE, 0, ColorMode::Modulate),
        (SHADOW_MODE, HIGHLIGHT, ColorMode::Modulate),
    ];
    cases
        .iter()
        .enumerate()
        .map(|(i, &(a, disp3dcnt, want))| (i, color_mode_of(a, disp3dcnt), want))
        .filter(|(_, got, want)| got != want)
        .map(|(i, got, _)| (i, got))
        .collect()
}

#[test]
fn given_polygon_modes_and_the_highlight_bit_when_classified_then_each_has_the_wanted_colour_mode()
{
    assert_eq!(color_mode_mismatches(), vec![]);
}

/// Where a polygon that rounds to one dot is, in whole pixels.
type Dot = Option<(i64, i64)>;

/// The cases of `shape_of` that differ from the wanted shape, as `(index, got)`.
fn shape_mismatches() -> Vec<(usize, Shape)> {
    let dot = Some((3, 4));
    // (dot, wire, level, wanted).
    let cases: [(Dot, bool, bool, Shape); 8] = [
        (None, false, false, Shape::Fill),
        (None, false, true, Shape::FlatRow),
        (None, true, false, Shape::Wire),
        (None, true, true, Shape::Wire),
        (dot, false, false, Shape::Dot { x: 3, y: 4 }),
        (dot, true, false, Shape::Dot { x: 3, y: 4 }),
        (dot, false, true, Shape::Dot { x: 3, y: 4 }),
        (dot, true, true, Shape::Dot { x: 3, y: 4 }),
    ];
    cases
        .iter()
        .enumerate()
        .map(|(i, &(d, wire, flat, want))| (i, shape_of(d, wire, flat), want))
        .filter(|(_, got, want)| got != want)
        .map(|(i, got, _)| (i, got))
        .collect()
}

#[test]
fn given_every_dot_wire_and_level_combination_when_classified_then_dot_beats_wire_beats_level() {
    assert_eq!(shape_mismatches(), vec![]);
}
