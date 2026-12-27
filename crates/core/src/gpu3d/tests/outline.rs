// SPDX-License-Identifier: Apache-2.0
//! A polygon's outline on the screen. Expected values are worked out by hand from
//! `docs/hw/rasterizer.md` ("From clip coordinates to the screen"): with the matrices at their
//! identity a vertex `(x, y, z)` is the clip vertex `(x, y, z, 1000h)`, and through a viewport of
//! width `W` and height `H` pixels from `(X1, Y1)`, origin lower left, the position in 1/256 pixel
//! is `((x + w) * W * 256 / (2w) + X1 * 256, 192 * 256 - ((y + w) * H * 256 / (2w) + Y1 * 256))`.

use super::*;

const VTX_16_ID: u32 = 0x23;
const BEGIN_VTXS_ID: u32 = 0x40;
const POLYGON_ATTR_ID: u32 = 0x29;
const VIEWPORT_ID: u32 = 0x60;
const SWAP_ID: u32 = 0x50;
const TRIANGLES: u32 = 0;
const QUADS: u32 = 1;
/// `1.0` in 1.3.12.
const ONE: i16 = 0x1000;

/// X1 = 0, Y1 = 0, X2 = 255, Y2 = 191: the whole screen, 256 x 192.
const FULL: u32 = 255 << 16 | 191 << 24;
/// X1 = 64, Y1 = 32, X2 = 191, Y2 = 127: 128 x 96 pixels.
const OFFSET: u32 = 64 | 32 << 8 | 191 << 16 | 127 << 24;
/// Alpha 16 in POLYGON_ATTR bits 16-20: translucent.
const ALPHA_16: u32 = 16 << 16;
/// Alpha 0: a wire frame.
const ALPHA_0: u32 = 0;
/// Alpha 31: opaque.
const ALPHA_31: u32 = 31 << 16;
/// Polygon mode 3 in bits 4-5: a shadow polygon.
const SHADOW_MODE: u32 = 3 << 4;

fn command(gpu: &mut Gpu3d, id: u32, params: &[u32]) {
    send(gpu, &[id]);
    send(gpu, params);
}

fn vertex(gpu: &mut Gpu3d, (x, y): (i16, i16)) {
    let xy = u32::from(y as u16) << 16 | u32::from(x as u16);
    command(gpu, VTX_16_ID, &[xy, 0]);
}

/// One list of `primitive` under `viewport` and POLYGON_ATTR `attr` with both sides
/// rendered, not yet swapped.
fn unswapped(primitive: u32, attr: u32, viewport: u32, points: &[(i16, i16)]) -> Gpu3d {
    let mut gpu = Gpu3d::new();
    command(&mut gpu, VIEWPORT_ID, &[viewport]);
    command(&mut gpu, POLYGON_ATTR_ID, &[attr | BOTH_SIDES]);
    command(&mut gpu, BEGIN_VTXS_ID, &[primitive]);
    points.iter().for_each(|&p| vertex(&mut gpu, p));
    gpu
}

fn swapped(primitive: u32, attr: u32, viewport: u32, points: &[(i16, i16)]) -> Gpu3d {
    let mut gpu = unswapped(primitive, attr, viewport, points);
    command(&mut gpu, SWAP_ID, &[0]);
    gpu
}

const CORNERS: [(i16, i16); 3] = [(-ONE, -ONE), (ONE, -ONE), (ONE, ONE)];

fn first_points(gpu: &Gpu3d) -> Vec<(i32, i32)> {
    gpu.outlines()
        .next()
        .map(|o| o.points().iter().map(|p| (p.x, p.y)).collect())
        .unwrap_or_default()
}

#[test]
fn given_a_full_screen_viewport_when_the_clip_corners_are_drawn_then_they_land_on_the_screen_corners()
 {
    // (-1, -1) is the bottom left: x 0, y 192 pixels. (1, -1) the bottom right, (1, 1) the top right.
    let gpu = swapped(TRIANGLES, ALPHA_31, FULL, &CORNERS);
    assert_eq!(
        first_points(&gpu),
        vec![(0, 192 * 256), (256 * 256, 192 * 256), (256 * 256, 0)]
    );
}

#[test]
fn given_a_full_screen_viewport_when_the_clip_origin_is_drawn_then_it_is_the_screen_centre() {
    let gpu = swapped(TRIANGLES, ALPHA_31, FULL, &[(0, 0), (0, 0), (0, 0)]);
    assert_eq!(first_points(&gpu), vec![(128 * 256, 96 * 256); 3]);
}

#[test]
fn given_a_viewport_with_an_offset_when_the_clip_corners_are_drawn_then_the_offset_is_added() {
    // x: 64 and 64 + 128 pixels; y up: 32 and 32 + 96, so down: 192 - 32 = 160 and 192 - 128 = 64.
    let gpu = swapped(TRIANGLES, ALPHA_31, OFFSET, &CORNERS);
    assert_eq!(
        first_points(&gpu),
        vec![
            (64 * 256, 160 * 256),
            (192 * 256, 160 * 256),
            (192 * 256, 64 * 256)
        ]
    );
}

#[test]
fn given_a_vertex_above_another_in_clip_space_when_drawn_then_it_has_the_smaller_screen_y() {
    let gpu = swapped(TRIANGLES, ALPHA_31, FULL, &[(0, -ONE), (0, ONE), (ONE, 0)]);
    let ys: Vec<i32> = first_points(&gpu).iter().map(|&(_, y)| y).collect();
    assert_eq!(ys, vec![192 * 256, 0, 96 * 256]);
}

#[test]
fn given_a_quad_when_swapped_then_the_outline_has_four_points_and_the_viewport_it_was_made_under() {
    let gpu = swapped(
        QUADS,
        ALPHA_31,
        OFFSET,
        &[(-ONE, -ONE), (ONE, -ONE), (ONE, ONE), (-ONE, ONE)],
    );
    let outline = gpu.outlines().next().unwrap();
    assert_eq!(
        (outline.points().len(), outline.viewport),
        (4, [64, 32, 191, 127])
    );
}

#[test]
fn given_three_polygons_when_swapped_then_there_are_as_many_outlines_as_polygons_in_ram() {
    let nine = [CORNERS, CORNERS, CORNERS].concat();
    let gpu = swapped(TRIANGLES, ALPHA_31, FULL, &nine);
    assert_eq!(
        (
            gpu.outlines().len(),
            gpu.outlines().count(),
            gpu.scene().ram.polygons.len()
        ),
        (3, 3, 3)
    );
}

#[test]
fn given_a_list_not_yet_swapped_when_outlines_are_asked_then_there_are_none() {
    let gpu = unswapped(TRIANGLES, ALPHA_31, FULL, &CORNERS);
    assert_eq!(gpu.outlines().count(), 0);
}

fn flags(attr: u32, points: &[(i16, i16)]) -> (bool, bool, bool) {
    let gpu = swapped(TRIANGLES, attr, FULL, points);
    let outline = gpu.outlines().next().unwrap();
    (outline.wire, outline.translucent, outline.shadow)
}

#[test]
fn given_alpha_0_when_swapped_then_the_polygon_is_a_wire_frame() {
    assert_eq!(flags(ALPHA_0, &CORNERS), (true, false, false));
}

#[test]
fn given_alpha_16_when_swapped_then_the_polygon_is_translucent() {
    assert_eq!(flags(ALPHA_16, &CORNERS), (false, true, false));
}

#[test]
fn given_alpha_31_when_swapped_then_the_polygon_is_opaque_and_not_a_wire_frame() {
    assert_eq!(flags(ALPHA_31, &CORNERS), (false, false, false));
}

#[test]
fn given_a_triangle_with_a_repeated_vertex_when_swapped_then_it_is_a_line_segment_drawn_as_wire() {
    let segment = [(-ONE, -ONE), (ONE, ONE), (-ONE, -ONE)];
    assert_eq!(flags(ALPHA_31, &segment), (true, false, false));
}

#[test]
fn given_the_shadow_mode_when_swapped_then_the_polygon_is_a_shadow() {
    assert_eq!(flags(SHADOW_MODE | ALPHA_31, &CORNERS), (false, true, true));
}
