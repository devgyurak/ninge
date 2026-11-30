// SPDX-License-Identifier: Apache-2.0
//! The wireframe panel: every polygon of the last complete 3D frame as a closed outline, drawn
//! with Braille dots on a ratatui [`Canvas`] (`docs/hw/rasterizer.md`, "From clip coordinates to
//! the screen", for the positions the core gives).
//!
//! The panel is a debugging aid, not a picture: a cell holds 2 x 4 dots, so a 28-cell panel has
//! about 52 dots across the 256 of the screen. What a polygon is (wire, translucent, shadow) is the
//! core's decision; the colour here only follows those flags.
//!
//! The functions are pure so that they need no terminal: [`screen_to_canvas`] turns a core
//! position into a canvas one, [`bounds`] says what part of the canvas a panel of a given size
//! shows, and [`segments`] cuts an outline into the lines drawn.

use crate::debugger::{WirePolygon, WireframeView};
use ninge_core::debug::SCREEN_POINT_FRACTION_BITS;
use ninge_core::{SCREEN_HEIGHT, SCREEN_WIDTH};
use ratatui::style::Color;
use ratatui::symbols::Marker;
use ratatui::widgets::canvas::{Canvas, Context, Line};
use ratatui::widgets::{Block, Borders, Widget};

/// Dots in a cell, across and down.
const DOTS_PER_CELL: (f64, f64) = (2.0, 4.0);

/// A point on the canvas: x to the right, y UP, in screen pixels (so the screen is 0-256 by 0-192).
pub type Point = (f64, f64);

/// A core position (1/256 pixel, y down, the first line at the top) as a canvas point. The canvas
/// has y up, so the line is turned over.
pub fn screen_to_canvas(x: i32, y: i32) -> Point {
    let one = f64::from(1u32 << SCREEN_POINT_FRACTION_BITS);
    (
        f64::from(x) / one,
        SCREEN_HEIGHT as f64 - f64::from(y) / one,
    )
}

/// The canvas ranges (x, y) a panel `cols` cells wide and `rows` cells high shows, so that the
/// screen is as large as fits, centred, and one pixel is the same number of dots across and down
/// (a cell is taken to be twice as tall as it is wide, as the terminals' are).
pub fn bounds(cols: u16, rows: u16) -> ([f64; 2], [f64; 2]) {
    let dots = (
        f64::from(cols) * DOTS_PER_CELL.0,
        f64::from(rows) * DOTS_PER_CELL.1,
    );
    let (width, height) = (SCREEN_WIDTH as f64, SCREEN_HEIGHT as f64);
    // Dots to the pixel: the larger of the two sides' fit would cut the screen, so the smaller.
    let scale = (dots.0 / width).min(dots.1 / height);
    match scale > 0.0 {
        true => {
            let (shown_w, shown_h) = (dots.0 / scale, dots.1 / scale);
            let (pad_x, pad_y) = ((shown_w - width) / 2.0, (shown_h - height) / 2.0);
            ([-pad_x, width + pad_x], [-pad_y, height + pad_y])
        }
        false => ([0.0, width], [0.0, height]),
    }
}

/// The lines of a polygon's outline: from each corner to the next, and the last back to the first.
pub fn segments(polygon: &WirePolygon) -> impl Iterator<Item = (Point, Point)> + '_ {
    let corners = polygon.corners();
    (0..corners.len()).map(move |i| {
        let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
        (screen_to_canvas(a.0, a.1), screen_to_canvas(b.0, b.1))
    })
}

/// The colour of a polygon's outline, from the flags the core gave it.
pub const fn color_of(polygon: &WirePolygon) -> Color {
    match (polygon.shadow, polygon.translucent, polygon.wire) {
        (true, _, _) => Color::Magenta,
        (_, true, _) => Color::Cyan,
        (_, _, true) => Color::Yellow,
        _ => Color::White,
    }
}

/// The screen's four edges, as a frame for the polygons.
fn screen_frame() -> [(Point, Point); 4] {
    let (w, h) = (SCREEN_WIDTH as f64, SCREEN_HEIGHT as f64);
    [
        ((0.0, 0.0), (w, 0.0)),
        ((w, 0.0), (w, h)),
        ((w, h), (0.0, h)),
        ((0.0, h), (0.0, 0.0)),
    ]
}

fn line(ctx: &mut Context<'_>, (from, to): (Point, Point), color: Color) {
    ctx.draw(&Line {
        x1: from.0,
        y1: from.1,
        x2: to.0,
        y2: to.1,
        color,
    });
}

/// What the panel says when there is nothing to draw.
pub const EMPTY_NOTE: &str = "no 3D frame";

/// The wireframe panel: `view`'s outlines inside a bordered block titled `title`.
pub struct Wireframe<'a> {
    /// The polygons.
    pub view: &'a WireframeView,
    /// The block's title.
    pub title: String,
    /// What the block says at its bottom edge.
    pub help: &'a str,
}

impl Widget for Wireframe<'_> {
    fn render(self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title(self.title)
            .title_bottom(self.help);
        let inner = block.inner(area);
        block.render(area, buf);
        if self.view.polygons.is_empty() {
            buf.set_stringn(
                inner.x,
                inner.y,
                EMPTY_NOTE,
                usize::from(inner.width),
                ratatui::style::Style::default(),
            );
            return;
        }
        let (x_bounds, y_bounds) = bounds(inner.width, inner.height);
        let view = self.view;
        Canvas::default()
            .marker(Marker::Braille)
            .x_bounds(x_bounds)
            .y_bounds(y_bounds)
            .paint(move |ctx| {
                screen_frame()
                    .into_iter()
                    .for_each(|edge| line(ctx, edge, Color::DarkGray));
                view.polygons.iter().for_each(|polygon| {
                    segments(polygon).for_each(|edge| line(ctx, edge, color_of(polygon)));
                });
            })
            .render(inner, buf);
    }
}

#[cfg(test)]
mod tests;
