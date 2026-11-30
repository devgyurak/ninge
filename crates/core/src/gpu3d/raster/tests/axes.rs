// SPDX-License-Identifier: Apache-2.0
//! Polygons whose attributes combine across the three axes of a drawn polygon (its shape, its
//! pass and its colour mode), pinned to what the model draws (`docs/hw/rasterizer.md`, "Which
//! pixels a polygon covers", "Shadow polygons"). Where a combination is the model's own choice the
//! expected value is that choice, not a hardware fact.

use super::*;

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
