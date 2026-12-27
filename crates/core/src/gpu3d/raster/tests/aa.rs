// SPDX-License-Identifier: Apache-2.0
//! Anti-aliasing through the rasterizer, worked out by hand from `docs/hw/render-effects.md`
//! ("Anti-aliasing"), which is the model's own (GBATEK gives no formula).
//!
//! Where an opaque polygon's span starts or ends inside a pixel, that pixel is drawn with an alpha
//! of the covered part of its width in 1/32: `(coverage in 1/256) >> 3`. 0 draws nothing and 31 is an
//! opaque pixel. The edges are vertical or slope by a quarter of a pixel a line, so the crossings
//! are exact in the 1/256 pixel the rasterizer works in. A vertex lands on 1/32 pixel.

use super::*;

/// DISP3DCNT bits: blending (3), anti-aliasing (4) and edge marking (5).
const BLENDING: u16 = 1 << 3;
const ANTI_ALIAS: u16 = 1 << 4;
const EDGE_MARKING: u16 = 1 << 5;
/// POLYGON_ATTR bit 13: a one-dot polygon draws behind DISP_1DOT_DEPTH too.
const ONE_DOT: u32 = 1 << 13;

/// A vertex at `(x32 / 32, row)` pixels, in 1/32 pixel across, depth `z`.
fn vertex32(x32: i32, row: i32, z: i32, color: u16) -> Vertex {
    Vertex {
        x: 3 * x32 - W,
        ..vertex(0, row, z, color)
    }
}

/// An opaque quad whose left edge is at `left32` / 32 pixels and right edge at `right32` / 32,
/// from line `y0` to `y1`.
fn quad32(left32: i32, right32: i32, y0: i32, y1: i32, z: i32) -> Vec<Vertex> {
    vec![
        vertex32(left32, y0, z, RED),
        vertex32(left32, y1, z, RED),
        vertex32(right32, y1, z, RED),
        vertex32(right32, y0, z, RED),
    ]
}

/// Registers with a rear plane of alpha `alpha` (blue, ID 0, far).
fn rear(alpha: u32) -> RenderRegs {
    RenderRegs {
        clear_color: 0x7C00 | alpha << 16,
        ..regs()
    }
}

/// The pixel (16, 20) of an opaque quad from `left32` to pixel 40, lines 10 to 30, drawn under
/// DISP3DCNT `disp3dcnt` over a rear plane of alpha `alpha`.
fn left_pixel(left32: i32, disp3dcnt: u16, alpha: u32) -> Pixel3d {
    let ram = scene(&[(opaque(1), quad32(left32, 40 * 32, 10, 30, 0))]);
    at(&draw(&ram, disp3dcnt, &rear(alpha)), 16, 20)
}

#[test]
fn given_anti_aliasing_off_when_a_left_edge_is_inside_a_pixel_then_that_pixel_is_not_drawn() {
    // The edge at 16.5: the first whole pixel is 17.
    assert_eq!(left_pixel(16 * 32 + 16, 0, 31).color, 0x7C00);
}

#[test]
fn given_anti_aliasing_on_when_a_left_edge_is_at_16_and_a_half_then_pixel_16_has_alpha_16() {
    // The span covers the right half of pixel 16: 128 / 256, alpha 128 >> 3 = 16. The rear plane is
    // transparent (alpha 0), so nothing blends and the pixel keeps the polygon's colour.
    let pixel = left_pixel(16 * 32 + 16, ANTI_ALIAS, 0);
    assert_eq!((pixel.color, pixel.alpha), (RED, 16));
}

#[test]
fn given_a_left_edge_three_quarters_into_a_pixel_when_anti_aliased_then_the_alpha_is_8() {
    // 16.75: a quarter of the pixel is covered, 64 >> 3 = 8.
    assert_eq!(left_pixel(16 * 32 + 24, ANTI_ALIAS, 0).alpha, 8);
}

#[test]
fn given_a_left_edge_a_quarter_into_a_pixel_when_anti_aliased_then_the_alpha_is_24() {
    // 16.25: three quarters covered, 192 >> 3 = 24.
    assert_eq!(left_pixel(16 * 32 + 8, ANTI_ALIAS, 0).alpha, 24);
}

#[test]
fn given_the_smallest_coverage_a_vertex_can_make_when_anti_aliased_then_the_alpha_is_1() {
    // 16 + 31/32: 8 / 256 of the pixel is covered, 8 >> 3 = 1.
    assert_eq!(left_pixel(16 * 32 + 31, ANTI_ALIAS, 0).alpha, 1);
}

#[test]
fn given_a_coverage_of_248_of_256_when_anti_aliased_then_the_pixel_is_opaque() {
    // 16.03125: 248 / 256 covered, alpha 31.
    let pixel = left_pixel(16 * 32 + 1, ANTI_ALIAS, 31);
    assert_eq!((pixel.color, pixel.alpha), (RED, 31));
}

#[test]
fn given_a_partial_pixel_when_blending_is_on_then_it_blends_with_the_rear_plane_and_keeps_the_larger_alpha()
 {
    // Alpha 16 of red (63 in 6 bits) over blue: (63 x 17 + 0 x 15) / 32 = 33 and (0 x 17 +
    // 63 x 15) / 32 = 29, narrowed to 16 and 14; the rear alpha 31 is the larger.
    let pixel = left_pixel(16 * 32 + 16, ANTI_ALIAS | BLENDING, 31);
    assert_eq!((pixel.color, pixel.alpha), (16 | 14 << 10, 31));
}

#[test]
fn given_a_partial_pixel_when_blending_is_off_then_it_overwrites_the_rear_plane_at_its_alpha() {
    let pixel = left_pixel(16 * 32 + 16, ANTI_ALIAS, 31);
    assert_eq!((pixel.color, pixel.alpha), (RED, 16));
}

#[test]
fn given_a_right_edge_that_slopes_when_anti_aliased_then_the_crossing_pixel_has_the_covered_alpha()
{
    // The right edge runs from (20, line 10) to (22, line 18): a quarter of a pixel a line. On line
    // 11 it is at 20.25 (alpha 8 at pixel 20), on 12 at 20.5 (16), on 13 at 20.75 (24); on 14 it is
    // at 21.0, which covers nothing of pixel 21.
    let corners = vec![
        vertex(10, 10, 0, RED),
        vertex(10, 18, 0, RED),
        vertex(22, 18, 0, RED),
        vertex(20, 10, 0, RED),
    ];
    let lines = draw(&scene(&[(opaque(1), corners)]), ANTI_ALIAS, &rear(0));
    let alphas =
        [(20, 11), (20, 12), (20, 13), (21, 14), (21, 15)].map(|(x, y)| at(&lines, x, y).alpha);
    assert_eq!(alphas, [8, 16, 24, 0, 8]);
}

#[test]
fn given_a_translucent_polygon_when_anti_aliased_then_its_edges_stay_sharp() {
    let attr = (15 << 16) | FRONT_BACK | (1 << 24);
    let ram = scene(&[(attr, quad32(16 * 32 + 16, 40 * 32, 10, 30, 0))]);
    let lines = draw(&ram, ANTI_ALIAS | BLENDING, &rear(0));
    assert_eq!(at(&lines, 16, 20).alpha, 0);
}

/// The pixels a one-dot polygon of attributes `attr` at (30, 40) draws under DISP3DCNT `disp3dcnt`
/// over a transparent rear plane of ID 0.
fn dot(attr: u32, disp3dcnt: u16) -> Vec<(usize, usize)> {
    let corners = vec![
        vertex(30, 40, 0, RED),
        vertex(31, 40, 0, RED),
        vertex(30, 41, 0, RED),
    ];
    covered(&draw(&scene(&[(attr, corners)]), disp3dcnt, &rear(0)))
}

#[test]
fn given_an_opaque_one_dot_polygon_when_anti_aliasing_is_on_then_it_does_not_draw() {
    assert_eq!(
        (dot(opaque(1), 0), dot(opaque(1), ANTI_ALIAS)),
        (vec![(30, 40)], vec![])
    );
}

#[test]
fn given_an_opaque_dot_of_three_equal_corners_when_anti_aliasing_is_on_then_it_does_not_draw() {
    // Two equal corners make it a line segment too; the dot rule wins.
    let point = scene(&[(opaque(1) | ONE_DOT, vec![vertex(30, 40, 0, RED); 3])]);
    let shown = |disp3dcnt| covered(&draw(&point, disp3dcnt, &rear(0)));
    assert_eq!((shown(0), shown(ANTI_ALIAS)), (vec![(30, 40)], vec![]));
}

#[test]
fn given_a_translucent_one_dot_polygon_when_anti_aliasing_is_on_then_it_draws() {
    let attr = (30 << 16) | FRONT_BACK | (1 << 24);
    assert_eq!(dot(attr, ANTI_ALIAS | BLENDING), vec![(30, 40)]);
}

#[test]
fn given_an_opaque_one_dot_polygon_when_it_is_edge_marked_then_anti_aliasing_does_not_hide_it() {
    // ID 1 differs from the rear plane's 0; ID 0 does not, so that dot is not an edge.
    let both = ANTI_ALIAS | EDGE_MARKING;
    assert_eq!(
        (dot(opaque(1), both), dot(opaque(0), both)),
        (vec![(30, 40)], vec![])
    );
}

#[test]
fn given_a_wire_frame_when_anti_aliased_then_its_lines_stay_opaque() {
    let attr = FRONT_BACK | (1 << 24);
    let ram = scene(&[(attr, quad32(16 * 32 + 16, 40 * 32, 10, 30, 0))]);
    let lines = draw(&ram, ANTI_ALIAS, &rear(0));
    assert_eq!(at(&lines, 17, 10).alpha, 31);
}

#[test]
fn given_a_partial_pixel_when_a_farther_polygon_draws_over_it_then_it_keeps_its_depth() {
    // The partial pixel writes its depth and ID like an opaque one: a quad behind it does not
    // draw there.
    let near = (opaque(1), quad32(16 * 32 + 16, 40 * 32, 10, 30, -100));
    let far = (opaque(2), quad(10, 10, 30, 30, 100, GREEN));
    let lines = draw(&scene(&[near, far]), ANTI_ALIAS, &rear(0));
    assert_eq!(
        (at(&lines, 16, 20).color, at(&lines, 15, 20).color),
        (RED, GREEN)
    );
}

/// The colour and alpha of the pixel (16, 20), on the marked left edge of a white quad whose edge is
/// at `left32` / 32 pixels, over a blue rear plane of alpha `alpha`. The edge colour is red.
fn marked_edge(left32: i32, disp3dcnt: u16, alpha: u32) -> (u16, u8) {
    let mut regs = rear(alpha);
    regs.edge_color[0] = RED;
    let mut corners = quad32(left32, 40 * 32, 10, 30, 0);
    corners.iter_mut().for_each(|v| v.color = 0x7FFF);
    let lines = draw(
        &scene(&[(opaque(1), corners)]),
        disp3dcnt | EDGE_MARKING,
        &regs,
    );
    let pixel = at(&lines, 16, 20);
    (pixel.color, pixel.alpha)
}

#[test]
fn given_a_marked_edge_when_anti_aliasing_blends_then_it_is_the_edge_colour_over_what_was_there() {
    // Alpha 16 of the red edge colour over the blue rear plane, as in the partial pixel above: red
    // 16 and blue 14. Nothing of the polygon's own white is left, on a pixel it covers whole
    // (16.0) and on one it covers by a quarter (16.75).
    let edges = [16 * 32, 16 * 32 + 24].map(|x| marked_edge(x, ANTI_ALIAS | BLENDING, 31));
    assert_eq!(edges, [(16 | 14 << 10, 31); 2]);
}

#[test]
fn given_a_marked_sloped_line_segment_when_it_draws_a_pixel_twice_then_no_pixel_has_its_own_colour()
{
    // Its edges go there and back over the same pixels, at a depth that runs along the line. Every
    // pixel is red over the blue rear plane; the line's own white would add green.
    let mut regs = rear(31);
    regs.edge_color[0] = RED;
    let (a, b) = (vertex(20, 20, 0, 0x7FFF), vertex(69, 57, 900, 0x7FFF));
    let ram = scene(&[(opaque(1), vec![a, b, b])]);
    let lines = draw(&ram, ANTI_ALIAS | BLENDING | EDGE_MARKING, &regs);
    let mut colors: Vec<u16> = lines
        .iter()
        .flatten()
        .map(|pixel| pixel.color)
        .filter(|&color| color != 0x7C00)
        .collect();
    colors.sort_unstable();
    colors.dedup();
    assert_eq!(colors, [16 | 14 << 10]);
}

#[test]
fn given_a_marked_edge_when_nothing_blends_then_it_is_the_edge_colour_at_alpha_16() {
    // Blending off, and blending over a rear plane of alpha 0.
    let edges = [
        marked_edge(16 * 32, ANTI_ALIAS, 31),
        marked_edge(16 * 32, ANTI_ALIAS | BLENDING, 0),
    ];
    assert_eq!(edges, [(RED, 16); 2]);
}

#[test]
fn given_a_marked_edge_when_anti_aliasing_is_off_then_it_is_the_whole_edge_colour() {
    assert_eq!(marked_edge(16 * 32, BLENDING, 31), (RED, 31));
}

#[test]
fn given_a_sliver_whose_right_crossing_is_on_a_pixel_boundary_when_anti_aliased_then_the_widened_pixel_is_opaque()
 {
    // The left edge is at 16 + 31/32 and the right edge crosses line 10 at 17.0 exactly (coverage 0,
    // so that pixel would be dropped), but the width rule widens the span to pixel 17: it is drawn
    // opaque, and pixel 16 is the partial one (alpha 1).
    let corners = vec![
        vertex32(16 * 32 + 31, 10, 0, RED),
        vertex32(16 * 32 + 31, 18, 0, RED),
        vertex32(19 * 32, 18, 0, RED),
        vertex32(17 * 32, 10, 0, RED),
    ];
    let lines = draw(&scene(&[(opaque(1), corners)]), ANTI_ALIAS, &rear(0));
    assert_eq!(
        (at(&lines, 17, 10).alpha, at(&lines, 16, 10).alpha),
        (31, 1)
    );
}
