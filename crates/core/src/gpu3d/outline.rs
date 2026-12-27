// SPDX-License-Identifier: Apache-2.0
//! Each polygon's outline on the screen, for the debugger's wireframe (`docs/hw/rasterizer.md`,
//! "From clip coordinates to the screen").
//!
//! The corners come from the rasterizer's own viewport transform ([`raster::screen_xy`]), not a
//! copy of it, and the wire, translucent and shadow flags from its own helpers, so the debugger
//! cannot disagree with what is drawn.

use super::Gpu3d;
use super::polygon::{MAX_POLYGON_VERTICES, Polygon, Ram, Vertex};
use super::raster::{is_segment, is_shadow, is_translucent, is_wire, screen_xy};

/// One corner of an outline, in 1/256 pixel, origin at the top left of the screen, y down.
/// Divide by 256 for pixels; the screen is 256 x 192 pixels, and a corner far outside is held
/// to 65536 pixels from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenPoint {
    /// Horizontal position, 1/256 pixel.
    pub x: i32,
    /// Vertical position, 1/256 pixel.
    pub y: i32,
}

/// Bits after the point in a [`ScreenPoint`].
pub const SCREEN_POINT_FRACTION_BITS: u32 = super::raster::FRAC;

/// One polygon's outline: its corners in drawing order, and what the rasterizer decides about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outline {
    points: [ScreenPoint; MAX_POLYGON_VERTICES],
    count: u8,
    /// The VIEWPORT the polygon was made under: X1, Y1, X2, Y2 in pixels, origin lower left.
    pub viewport: [u8; 4],
    /// A wire frame (alpha 0) or a line segment: the rasterizer draws only its edges.
    pub wire: bool,
    /// The polygon draws with the translucent ones.
    pub translucent: bool,
    /// A shadow polygon.
    pub shadow: bool,
}

impl Outline {
    /// The corners, 3 to 10, in drawing order; the outline closes from the last to the first.
    pub fn points(&self) -> &[ScreenPoint] {
        &self.points[..usize::from(self.count)]
    }
}

/// The outlines of the polygons the last SWAP_BUFFERS handed on, in Polygon RAM order.
#[derive(Clone, Debug)]
pub struct Outlines<'a> {
    ram: &'a Ram,
    disp3dcnt: u16,
    next: usize,
}

impl Gpu3d {
    /// The outline of every polygon of [`Gpu3d::scene`], in Polygon RAM order: for the debugger.
    pub fn outlines(&self) -> Outlines<'_> {
        Outlines {
            ram: self.scene().ram,
            disp3dcnt: self.disp3dcnt,
            next: 0,
        }
    }
}

impl Iterator for Outlines<'_> {
    type Item = Outline;

    fn next(&mut self) -> Option<Outline> {
        let polygon = self.ram.polygons.get(self.next)?;
        self.next += 1;
        Some(outline(polygon, self.ram, self.disp3dcnt))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.ram.polygons.len().saturating_sub(self.next);
        (left, Some(left))
    }
}

impl ExactSizeIterator for Outlines<'_> {}

fn outline(p: &Polygon, ram: &Ram, disp3dcnt: u16) -> Outline {
    let n = usize::from(p.count).min(MAX_POLYGON_VERTICES);
    let mut source = [Vertex::default(); MAX_POLYGON_VERTICES];
    let mut points = [ScreenPoint::default(); MAX_POLYGON_VERTICES];
    // A vertex index that is not in Vertex RAM (a state that is not well formed) leaves out that corner.
    let found = p.vertices[..n]
        .iter()
        .filter_map(|&i| ram.vertices.get(usize::from(i)))
        .enumerate();
    let count = found
        .map(|(k, v)| {
            source[k] = *v;
            let (x, y) = screen_xy(v, p.viewport);
            // `screen_xy` holds both within 1 << 24, so they fit.
            points[k] = ScreenPoint {
                x: x as i32,
                y: y as i32,
            };
        })
        .count();
    let [x1, y1, x2, y2] = p.viewport.to_le_bytes();
    Outline {
        points,
        count: count as u8,
        viewport: [x1, y1, x2, y2],
        wire: is_wire(p.attr, is_segment(&source[..count])),
        translucent: is_translucent(p, disp3dcnt),
        shadow: is_shadow(p.attr),
    }
}
