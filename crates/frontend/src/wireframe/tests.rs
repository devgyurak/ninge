// SPDX-License-Identifier: Apache-2.0
//! The wireframe's mapping and drawing. Positions are the core's: 1/256 pixel, y down, the screen
//! 256 x 192 pixels; the canvas has y up, so a point `(x, y)` is `(x / 256, 192 - y / 256)`.

use super::*;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// One pixel in the core's positions.
const PX: i32 = 1 << SCREEN_POINT_FRACTION_BITS;

fn polygon(corners: &[(i32, i32)]) -> WirePolygon {
    let mut points = [(0, 0); crate::debugger::WIRE_CORNERS];
    corners
        .iter()
        .zip(points.iter_mut())
        .for_each(|(corner, slot)| *slot = *corner);
    WirePolygon {
        points,
        count: corners.len() as u8,
        ..WirePolygon::default()
    }
}

const TRIANGLE: [(i32, i32); 3] = [(0, 0), (256 * PX, 0), (256 * PX, 192 * PX)];

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn given_the_screen_corners_when_mapped_then_the_top_left_is_the_canvas_top_left_with_y_up() {
    assert_eq!(
        [
            screen_to_canvas(0, 0),
            screen_to_canvas(256 * PX, 0),
            screen_to_canvas(0, 192 * PX),
            screen_to_canvas(256 * PX, 192 * PX)
        ],
        [(0.0, 192.0), (256.0, 192.0), (0.0, 0.0), (256.0, 0.0)]
    );
}

#[test]
fn given_the_screen_centre_when_mapped_then_it_is_the_canvas_centre() {
    assert_eq!(screen_to_canvas(128 * PX, 96 * PX), (128.0, 96.0));
}

#[test]
fn given_a_half_pixel_when_mapped_then_the_fraction_is_kept() {
    assert_eq!(screen_to_canvas(PX / 2, 3 * PX / 2), (0.5, 190.5));
}

#[test]
fn given_a_panel_with_the_screens_aspect_when_the_bounds_are_asked_then_they_are_the_screen() {
    // 64 x 24 cells are 128 x 96 dots: half a dot to the pixel across and down.
    assert_eq!(bounds(64, 24), ([0.0, 256.0], [0.0, 192.0]));
}

#[test]
fn given_a_panel_wider_than_the_screen_when_the_bounds_are_asked_then_the_screen_is_centred_across()
{
    // 128 x 24 cells are 256 x 96 dots: the height limits, 0.5 dot to the pixel, 512 pixels across.
    assert_eq!(bounds(128, 24), ([-128.0, 384.0], [0.0, 192.0]));
}

#[test]
fn given_a_panel_taller_than_the_screen_when_the_bounds_are_asked_then_the_screen_is_centred_down()
{
    // 64 x 48 cells are 128 x 192 dots: the width limits, 0.5 dot to the pixel, 384 pixels down.
    assert_eq!(bounds(64, 48), ([0.0, 256.0], [-96.0, 288.0]));
}

#[test]
fn given_any_panel_when_the_bounds_are_asked_then_a_pixel_is_as_many_dots_across_as_down() {
    let (x, y) = bounds(26, 22);
    let across = 26.0 * DOTS_PER_CELL.0 / (x[1] - x[0]);
    let down = 22.0 * DOTS_PER_CELL.1 / (y[1] - y[0]);
    assert!(near(across, down));
}

#[test]
fn given_a_panel_with_no_room_when_the_bounds_are_asked_then_they_are_the_screen() {
    assert_eq!(bounds(0, 0), ([0.0, 256.0], [0.0, 192.0]));
}

#[test]
fn given_a_triangle_when_cut_into_lines_then_there_are_three_and_the_last_closes_the_outline() {
    let lines: Vec<_> = segments(&polygon(&TRIANGLE)).collect();
    let (a, b, c) = ((0.0, 192.0), (256.0, 192.0), (256.0, 0.0));
    assert_eq!(lines, vec![(a, b), (b, c), (c, a)]);
}

#[test]
fn given_a_quad_when_cut_into_lines_then_there_are_four() {
    let quad = polygon(&[(0, 0), (PX, 0), (PX, PX), (0, PX)]);
    assert_eq!(segments(&quad).count(), 4);
}

#[test]
fn given_a_polygon_with_ten_corners_when_cut_into_lines_then_there_are_ten() {
    let ten: Vec<(i32, i32)> = (0..10).map(|n| (n * PX, n * n * PX)).collect();
    assert_eq!(segments(&polygon(&ten)).count(), 10);
}

#[test]
fn given_a_polygon_without_corners_when_cut_into_lines_then_there_are_none() {
    assert_eq!(segments(&WirePolygon::default()).count(), 0);
}

fn flagged(wire: bool, translucent: bool, shadow: bool) -> Color {
    color_of(&WirePolygon {
        wire,
        translucent,
        shadow,
        ..WirePolygon::default()
    })
}

#[test]
fn given_the_core_flags_when_coloured_then_a_shadow_wins_over_translucent_over_wire_over_plain() {
    assert_eq!(
        [
            flagged(true, true, true),
            flagged(true, true, false),
            flagged(true, false, false),
            flagged(false, false, false)
        ],
        [Color::Magenta, Color::Cyan, Color::Yellow, Color::White]
    );
}

fn drawn(view: &WireframeView, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    Wireframe {
        view,
        title: "Wireframe".to_string(),
        help: "help",
    }
    .render(area, &mut buf);
    buf
}

/// The cells that hold at least one Braille dot.
fn braille(buf: &Buffer) -> usize {
    buf.content()
        .iter()
        .filter(|cell| {
            cell.symbol()
                .chars()
                .next()
                .is_some_and(|c| ('\u{2801}'..='\u{28FF}').contains(&c))
        })
        .count()
}

fn text(buf: &Buffer) -> String {
    buf.content().iter().map(|cell| cell.symbol()).collect()
}

fn with(polygons: Vec<WirePolygon>) -> WireframeView {
    WireframeView { polygons }
}

#[test]
fn given_a_polygon_when_drawn_then_braille_dots_are_set_inside_the_block() {
    let buf = drawn(&with(vec![polygon(&TRIANGLE)]), 30, 14);
    assert!(braille(&buf) > 0);
}

#[test]
fn given_a_translucent_polygon_when_drawn_then_cells_take_its_colour() {
    let translucent = WirePolygon {
        translucent: true,
        ..polygon(&TRIANGLE)
    };
    let buf = drawn(&with(vec![translucent]), 30, 14);
    let cyan = buf.content().iter().filter(|c| c.fg == Color::Cyan).count();
    assert!(cyan > 0);
}

#[test]
fn given_an_opaque_polygon_when_drawn_then_no_cell_is_the_translucent_colour() {
    let buf = drawn(&with(vec![polygon(&TRIANGLE)]), 30, 14);
    let cyan = buf.content().iter().filter(|c| c.fg == Color::Cyan).count();
    assert_eq!(cyan, 0);
}

#[test]
fn given_more_polygons_when_drawn_then_more_cells_hold_dots() {
    let one = drawn(&with(vec![polygon(&TRIANGLE)]), 30, 14);
    let other = polygon(&[
        (64 * PX, 48 * PX),
        (192 * PX, 48 * PX),
        (128 * PX, 144 * PX),
    ]);
    let two = drawn(&with(vec![polygon(&TRIANGLE), other]), 30, 14);
    assert!(braille(&two) > braille(&one));
}

#[test]
fn given_no_polygons_when_drawn_then_the_note_is_shown_and_no_dots_are() {
    let buf = drawn(&with(vec![]), 30, 14);
    assert_eq!((text(&buf).contains(EMPTY_NOTE), braille(&buf)), (true, 0));
}

#[test]
fn given_a_polygon_when_drawn_then_the_title_and_the_help_are_on_the_border() {
    let text = text(&drawn(&with(vec![polygon(&TRIANGLE)]), 30, 14));
    assert_eq!(
        (text.contains("Wireframe"), text.contains("help")),
        (true, true)
    );
}

#[test]
fn given_a_block_with_no_inner_room_when_drawn_then_nothing_panics_and_no_dots_are_set() {
    let buf = drawn(&with(vec![polygon(&TRIANGLE)]), 2, 2);
    assert_eq!(braille(&buf), 0);
}
