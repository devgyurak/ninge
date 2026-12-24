// SPDX-License-Identifier: Apache-2.0
//! Edge marking through the rasterizer, worked out by hand from `docs/hw/render-effects.md` ("Edge
//! marking").
//!
//! With edge marking on, a quad from `(x0, y0)` to `(x1, y1)` covers columns `x0..x1` and lines
//! `y0..=y1` (it keeps its lower edge, not a vertical right one) and its outline is the first and
//! last column and the first and last line. An outline pixel takes the EDGE_COLOR of its polygon ID
//! (`ID >> 3`) when a neighbour has another ID and a greater depth.

use super::*;

/// DISP3DCNT bit 5.
const EDGE_MARKING: u16 = 1 << 5;
/// DISP3DCNT bit 3: blending.
const BLENDING: u16 = 1 << 3;
const EDGE: u16 = 0x1234;
const EDGE_1: u16 = 0x2345;

/// Registers with edge colour 0 and 1 set.
fn edge_regs() -> RenderRegs {
    let mut regs = regs();
    regs.edge_color[0] = EDGE;
    regs.edge_color[1] = EDGE_1;
    regs
}

fn opaque_quad(id: u32, x0: i32, x1: i32, z: i32, color: u16) -> (u32, Vec<Vertex>) {
    (opaque(id), quad(x0, 10, x1, 20, z, color))
}

/// The colours of the pixels at `points`.
fn colors(lines: &[Line3d], points: &[(usize, usize)]) -> Vec<u16> {
    points.iter().map(|&(x, y)| at(lines, x, y).color).collect()
}

#[test]
fn given_an_opaque_quad_when_edge_marking_is_on_then_its_outline_has_the_edge_colour() {
    let ram = scene(&[opaque_quad(1, 10, 20, 0, RED)]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    // The first and last column and line, corners included.
    let outline = [(10, 15), (19, 15), (15, 10), (15, 20), (10, 10), (19, 20)];
    assert_eq!(colors(&lines, &outline), vec![EDGE; 6]);
}

#[test]
fn given_an_opaque_quad_when_edge_marking_is_on_then_its_inside_keeps_its_colour() {
    let ram = scene(&[opaque_quad(1, 10, 20, 0, RED)]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(
        colors(&lines, &[(11, 11), (15, 15), (18, 19)]),
        vec![RED; 3]
    );
}

#[test]
fn given_edge_marking_off_when_an_opaque_quad_is_drawn_then_no_pixel_has_the_edge_colour() {
    let ram = scene(&[opaque_quad(1, 10, 20, 0, RED)]);
    let lines = draw(&ram, 0, &edge_regs());
    assert_eq!(colors(&lines, &[(10, 15), (15, 10)]), vec![RED; 2]);
}

#[test]
fn given_a_quad_of_the_rear_planes_id_when_edge_marking_is_on_then_it_has_no_edge() {
    // The rear plane's ID is 0, so no neighbour differs.
    let ram = scene(&[opaque_quad(0, 10, 20, 0, RED)]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(10, 15), (15, 10)]), vec![RED; 2]);
}

#[test]
fn given_a_polygon_id_of_9_when_edge_marking_is_on_then_the_outline_takes_edge_colour_1() {
    let ram = scene(&[opaque_quad(9, 10, 20, 0, RED)]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(10, 15)]), vec![EDGE_1]);
}

#[test]
fn given_two_quads_of_one_id_when_they_touch_then_no_edge_is_marked_between_them() {
    let ram = scene(&[
        opaque_quad(1, 10, 20, 0, RED),
        opaque_quad(1, 20, 30, 0, GREEN),
    ]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(19, 15), (20, 15)]), vec![RED, GREEN]);
}

#[test]
fn given_two_quads_of_other_ids_at_one_depth_when_they_touch_then_no_edge_is_marked_between_them() {
    // The depth of the edge pixel is not less than its neighbour's.
    let ram = scene(&[
        opaque_quad(1, 10, 20, 0, RED),
        opaque_quad(2, 20, 30, 0, GREEN),
    ]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(19, 15), (20, 15)]), vec![RED, GREEN]);
}

#[test]
fn given_a_near_quad_beside_a_far_one_of_another_id_when_edge_marking_is_on_then_only_the_near_side_is_marked()
 {
    let ram = scene(&[
        opaque_quad(1, 10, 20, 500, RED),
        opaque_quad(2, 20, 30, -500, GREEN),
    ]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(19, 15), (20, 15)]), vec![RED, EDGE]);
}

#[test]
fn given_a_translucent_quad_over_an_opaque_one_when_edge_marking_is_on_then_it_has_no_edge_of_its_own()
 {
    // The translucent quad flags nothing: its first column inside the red quad is not on the red
    // quad's outline, so the pixel stays a blend.
    let translucent = (
        (15 << 16) | FRONT_BACK | (2 << 24),
        quad(12, 12, 18, 18, -100, GREEN),
    );
    let ram = scene(&[opaque_quad(1, 10, 20, 0, RED), translucent]);
    let lines = draw(&ram, EDGE_MARKING | BLENDING, &edge_regs());
    assert_ne!(at(&lines, 12, 15).color, EDGE);
}

#[test]
fn given_an_outline_pixel_under_a_translucent_one_when_edge_marking_is_on_then_it_takes_the_edge_colour_and_keeps_its_alpha()
 {
    // The translucent quad covers columns 10-13 of lines 12-13: its pixel at (10, 13) lies on the red
    // quad's first column, takes the translucent polygon's ID, and has the rear plane (ID 0, far) to
    // its left. The pixel is still flagged, so it takes the edge colour and keeps its alpha.
    let translucent = (
        (15 << 16) | FRONT_BACK | (2 << 24),
        quad(10, 12, 14, 13, -100, GREEN),
    );
    let ram = scene(&[opaque_quad(1, 10, 20, 0, RED), translucent]);
    let lines = draw(&ram, EDGE_MARKING | BLENDING, &edge_regs());
    let pixel = at(&lines, 10, 13);
    assert_eq!((pixel.color, pixel.alpha), (EDGE, 31));
}

/// POLYGON_ATTR of a translucent polygon that writes its depth (bit 11).
fn translucent_new_depth(id: u32) -> u32 {
    (15 << 16) | FRONT_BACK | (1 << 11) | (id << 24)
}

#[test]
fn given_a_translucent_quad_that_ends_on_the_seam_of_two_quads_of_one_id_when_edge_marking_is_on_then_the_seam_is_not_marked()
 {
    // A shadow on a floor of tiles: its last line, 20, is the last of the upper tile, which the lower
    // one does not draw over at an equal depth, so its pixels are flagged. The tiles have one ID, so
    // there is no edge between them, whatever lies over it.
    let floor = |y0, y1| (opaque(1), quad(10, y0, 30, y1, 0, RED));
    let shadow = (translucent_new_depth(9), quad(15, 15, 25, 20, -100, 0));
    let ram = scene(&[floor(10, 20), floor(20, 30), shadow]);
    let lines = draw(&ram, EDGE_MARKING | BLENDING, &edge_regs());
    let last = colors(&lines, &[(15, 20), (20, 20), (24, 20)]);
    assert_eq!(last, vec![at(&lines, 20, 17).color; 3]);
}

#[test]
fn given_an_outline_under_a_translucent_quad_when_edge_marking_is_on_then_its_colour_is_the_opaque_polygons()
 {
    // The outline is the red quad's, of ID 1, so it takes edge colour 0 and not that of ID 9.
    let over = (translucent_new_depth(9), quad(10, 12, 14, 13, -100, GREEN));
    let ram = scene(&[opaque_quad(1, 10, 20, 0, RED), over]);
    let lines = draw(&ram, EDGE_MARKING | BLENDING, &edge_regs());
    assert_eq!(colors(&lines, &[(10, 13)]), vec![EDGE]);
}

#[test]
fn given_a_translucent_neighbour_on_a_floor_of_the_same_id_when_edge_marking_is_on_then_no_edge_is_marked()
 {
    // The near quad lies on a far floor of its own ID. Beside it a translucent quad of another ID
    // covers the floor and writes no depth, so the neighbour is farther, but its opaque ID is the
    // same.
    let floor = (opaque(1), quad(5, 5, 40, 30, 500, GREEN));
    let beside = (
        (15 << 16) | FRONT_BACK | (9 << 24),
        quad(20, 10, 25, 20, -100, 0),
    );
    let ram = scene(&[floor, opaque_quad(1, 10, 20, 0, RED), beside]);
    let lines = draw(&ram, EDGE_MARKING | BLENDING, &edge_regs());
    assert_eq!(colors(&lines, &[(19, 15)]), vec![RED]);
}

#[test]
fn given_a_rear_plane_of_id_9_when_a_quad_of_that_id_is_drawn_then_it_has_no_edge() {
    let mut regs = edge_regs();
    regs.clear_color |= 9 << 24;
    let same = draw(
        &scene(&[opaque_quad(9, 10, 20, 0, RED)]),
        EDGE_MARKING,
        &regs,
    );
    let other = draw(
        &scene(&[opaque_quad(0, 10, 20, 0, RED)]),
        EDGE_MARKING,
        &regs,
    );
    assert_eq!(colors(&same, &[(10, 15), (15, 10)]), vec![RED; 2]);
    assert_eq!(colors(&other, &[(10, 15), (15, 10)]), vec![EDGE; 2]);
}

#[test]
fn given_a_wire_frame_when_edge_marking_is_on_then_its_outline_is_marked() {
    let ram = scene(&[(FRONT_BACK | (1 << 24), quad(10, 10, 20, 20, 0, RED))]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(10, 15), (15, 10)]), vec![EDGE; 2]);
}

#[test]
fn given_a_quad_at_the_screen_border_when_edge_marking_is_on_then_the_border_compares_with_the_rear_plane()
 {
    // The quad reaches the left edge: its first column's missing neighbour is the rear plane (ID 0).
    let ram = scene(&[opaque_quad(1, 0, 10, 0, RED)]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(0, 15)]), vec![EDGE]);
}

#[test]
fn given_vertices_between_lines_when_edge_marking_is_on_then_the_first_and_last_filled_lines_are_outlined()
 {
    // The quad runs from line 10.25 to 20.75, so it fills lines 11 to 20 (the lower edge counts).
    let at_quarter = |x: i32, row4: i32| Vertex {
        y: 32 * (768 - row4) - W,
        ..vertex(x, 0, 0, RED)
    };
    let corners = vec![
        at_quarter(10, 41),
        at_quarter(10, 83),
        at_quarter(20, 83),
        at_quarter(20, 41),
    ];
    let lines = draw(&scene(&[(opaque(1), corners)]), EDGE_MARKING, &edge_regs());
    assert_eq!(
        colors(&lines, &[(15, 11), (15, 20), (15, 15)]),
        vec![EDGE, EDGE, RED]
    );
}

#[test]
fn given_a_quad_that_fills_the_screen_when_edge_marking_is_on_then_all_four_borders_are_outlined() {
    // Its lower edge is at 192, below the last line, so line 191 is the last one it shows.
    let ram = scene(&[(opaque(1), quad(0, 0, 256, 192, 0, RED))]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    let borders = [(128, 0), (128, 191), (0, 96), (255, 96)];
    assert_eq!(colors(&lines, &borders), vec![EDGE; 4]);
}

#[test]
fn given_a_quad_that_fills_the_screen_when_edge_marking_is_on_then_the_lines_inside_the_border_keep_their_colour()
 {
    let ram = scene(&[(opaque(1), quad(0, 0, 256, 192, 0, RED))]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(128, 1), (128, 190)]), vec![RED; 2]);
}

#[test]
fn given_a_quad_that_starts_above_the_screen_when_edge_marking_is_on_then_line_0_is_outlined() {
    // A viewport taller than the screen puts vertices above line 0.
    let ram = scene(&[(opaque(1), quad(10, -8, 20, 20, 0, RED))]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(15, 0), (15, 1)]), vec![EDGE, RED]);
}

#[test]
fn given_a_full_screen_quad_of_the_rear_planes_id_when_edge_marking_is_on_then_the_last_line_has_no_edge()
 {
    let ram = scene(&[(opaque(0), quad(0, 0, 256, 192, 0, RED))]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(128, 191)]), vec![RED]);
}

#[test]
fn given_a_slanted_edge_that_touches_the_right_border_when_edge_marking_is_on_then_column_255_is_outlined()
 {
    // The right corner is at (256, line 20): on that line the span's last column is 256, off the
    // screen, so 255 is the last one it shows. Line 20 is inside the polygon's lines 10 to 30.
    let corners = vec![
        vertex(200, 10, 0, RED),
        vertex(200, 30, 0, RED),
        vertex(240, 30, 0, RED),
        vertex(256, 20, 0, RED),
        vertex(240, 10, 0, RED),
    ];
    let lines = draw(&scene(&[(opaque(1), corners)]), EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(254, 20), (255, 20)]), vec![RED, EDGE]);
}

#[test]
fn given_a_quad_that_starts_left_of_the_screen_when_edge_marking_is_on_then_column_0_is_outlined() {
    let ram = scene(&[opaque_quad(1, -8, 20, 0, RED)]);
    let lines = draw(&ram, EDGE_MARKING, &edge_regs());
    assert_eq!(colors(&lines, &[(0, 15), (1, 15)]), vec![EDGE, RED]);
}
