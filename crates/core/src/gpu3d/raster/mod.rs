// SPDX-License-Identifier: Apache-2.0
//! The software rasterizer's fill: one frame's polygons into a 256x192 line buffer of
//! [`Pixel3d`] (`docs/hw/rasterizer.md`).
//!
//! A frame is made in three steps. [`Frame::new`] makes the per-frame snapshot once: every polygon's
//! vertices mapped to the screen, its attributes and its drawing order. The draw pass then walks
//! that list on each scanline and writes only its own line of a work buffer (colour, alpha, depth,
//! polygon ID; `Frame::draw_line`). The resolve pass, once the whole buffer is drawn, makes each
//! output line from it and may read the lines above and below (`resolve.rs`). Within a pass the
//! lines are independent of each other and of how a [`ScanlineExecutor`] schedules them
//! (`docs/hw/rasterizer.md`, "The model"). The work buffer is allocated once per `Frame::draw`
//! call, never on the pixel path. The snapshot and the buffer are pure functions of the scene, the
//! registers and the texture memory, so they are never saved; only the finished output is
//! (`Machine::frame3d`).

mod fog;
mod rear;
mod resolve;
mod setup;
mod span;
#[cfg(test)]
mod tests;
mod texture;
mod work;

use super::executor::ScanlineExecutor;
use super::render::{RenderRegs, Scene};
use crate::SCREEN_WIDTH;
use crate::bus::Textures;
use crate::gpu2d::Line3d;
use resolve::Resolve;
pub(super) use setup::FRAC;
use setup::{Clear, PolyDraw, ScreenVertex, Toon};
pub(super) use setup::{is_segment, is_shadow, is_translucent, is_wire, renders_side, screen_xy};
use work::{WorkLine, WorkPixel};

/// One frame's drawing snapshot (`docs/hw/rasterizer.md`, "The model").
#[derive(Clone, Debug, Default)]
pub(crate) struct Frame {
    /// The screen vertices of every polygon that draws, polygon after polygon.
    vertices: Vec<ScreenVertex>,
    /// The polygons that draw, in drawing order.
    polygons: Vec<PolyDraw>,
    /// What a pixel nothing covers holds (the rear plane).
    clear: Clear,
    /// TOON_TABLE as 6-bit channels, for the polygons of mode 2.
    toon: Toon,
    /// What the resolve pass reads.
    resolve: Resolve,
}

/// The working state of one line that is not part of the work buffer: what the same-ID rule and the
/// shadow polygons need, per pixel.
struct LineState {
    /// The pixel was last written by a translucent polygon.
    translucent: [bool; SCREEN_WIDTH],
    /// The stencil flag shadow polygons set and clear (`rasterizer.md`, "Shadow polygons").
    stencil: [bool; SCREEN_WIDTH],
    /// The polygon whose opaque pixel was written last, as [`PolyDraw::first`], or [`NO_WRITER`]:
    /// one that writes a pixel twice does not cover itself (`WorkPixel::under_color6`).
    writer: [usize; SCREEN_WIDTH],
}

/// No polygon has written an opaque pixel here yet.
const NO_WRITER: usize = usize::MAX;

impl Frame {
    /// The snapshot of `scene` under the rendering registers `regs` and DISP3DCNT `disp3dcnt`.
    pub(crate) fn new(scene: Scene<'_>, regs: &RenderRegs, disp3dcnt: u16) -> Self {
        setup::build(scene, regs, disp3dcnt)
    }

    /// The draw pass for line `y`: the rear plane, then every polygon in order, into `out`. Reads
    /// only the snapshot and the texture memory `textures`, and writes only `out`.
    fn draw_line(&self, y: usize, textures: &Textures<'_>, out: &mut WorkLine) {
        out.fill(WorkPixel {
            color6: self.clear.color6,
            alpha: self.clear.alpha,
            depth: self.clear.depth,
            id: self.clear.id,
            opaque_id: self.clear.id,
            edge: false,
            under_color6: self.clear.color6,
            under_alpha: self.clear.alpha,
            fog: self.clear.fog,
        });
        let mut state = LineState {
            translucent: [false; SCREEN_WIDTH],
            stencil: [false; SCREEN_WIDTH],
            writer: [NO_WRITER; SCREEN_WIDTH],
        };
        if let Some(bitmap) = &self.clear.bitmap {
            rear::fill(y, bitmap, textures, out);
        }
        let env = span::Env {
            textures,
            toon: &self.toon,
        };
        self.polygons.iter().for_each(|poly| {
            span::draw_polygon(poly, &self.vertices, y, &env, &mut state, out);
        });
    }

    /// Draws every line of `lines` (one per screen line) in two passes through `executor`: the draw
    /// pass fills a work buffer line by line, and once all of it is done the resolve pass makes each
    /// output line from the buffer, which it may read in full. Within a pass the lines are
    /// independent. The work buffer is made here and dropped here (16 bytes a pixel), once
    /// per call and never in the pixel loops.
    pub(crate) fn draw<E: ScanlineExecutor>(
        &self,
        executor: &E,
        textures: &Textures<'_>,
        lines: &mut [Line3d],
    ) {
        let mut work = vec![[WorkPixel::default(); SCREEN_WIDTH]; lines.len()];
        executor.for_each_line(&mut work, |y, line| self.draw_line(y, textures, line));
        executor.for_each_line(lines, |y, line| {
            resolve::resolve_line(y, &work, &self.resolve, line)
        });
    }
}
