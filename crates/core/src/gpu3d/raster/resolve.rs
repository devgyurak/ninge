// SPDX-License-Identifier: Apache-2.0
//! The resolve pass: the finished work buffer to the output lines (`docs/hw/rasterizer.md`, "Edge
//! marking and fog read neighbours"; `docs/hw/render-effects.md`).
//!
//! Line `y` of the output is made from the whole finished buffer, so it may read the lines above
//! and below as well as its own; it writes only its own output line, so the lines stay independent
//! of how a `ScanlineExecutor` schedules them.

use super::fog::Fog;
use super::work::{WorkLine, WorkPixel, blend};
use crate::SCREEN_WIDTH;
use crate::gpu2d::{Line3d, Pixel3d};

/// What the resolve pass reads besides the buffer: the registers' effects for this frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Resolve {
    /// DISP3DCNT bit 5.
    pub(super) edge_marking: bool,
    /// DISP3DCNT bit 4 and bit 3: with the first a marked edge is translucent, with both it blends.
    pub(super) antialias: bool,
    pub(super) blend: bool,
    /// EDGE_COLOR 0-7 as 6-bit channels.
    pub(super) edge_color: [[u8; 3]; 8],
    /// The polygon ID and depth of the rear plane, which a neighbour beyond the screen border has.
    pub(super) rear_id: u8,
    pub(super) rear_depth: u32,
    /// DISP3DCNT bit 7 and the fog registers; `None` with fog off.
    pub(super) fog: Option<Fog>,
}

/// The pixel at `(x, y)` of `work`, or the rear plane's ID and depth beyond the screen.
// TODO(hw-unverified): a neighbour beyond the border has the rear plane's ID and depth
// (`render-effects.md`, "Unverified").
fn neighbour(work: &[WorkLine], cfg: &Resolve, x: usize, y: usize) -> (u8, u32) {
    work.get(y)
        .and_then(|line| line.get(x))
        .map_or((cfg.rear_id, cfg.rear_depth), |p| (p.opaque_id, p.depth))
}

/// Whether the flagged pixel `pixel` at `(x, y)` is an edge: at least one of its four neighbours has
/// another opaque polygon's ID and a greater depth (`render-effects.md`, "Edge marking").
// TODO(hw-unverified): the depths are those of the finished buffer, translucent pixels included,
// and the IDs those of the opaque pixels (`render-effects.md`, "Unverified").
fn is_edge(work: &[WorkLine], cfg: &Resolve, pixel: &WorkPixel, x: usize, y: usize) -> bool {
    // A coordinate below 0 wraps to a huge one, which no line or column has: the border case.
    [
        (x.wrapping_sub(1), y),
        (x + 1, y),
        (x, y.wrapping_sub(1)),
        (x, y + 1),
    ]
    .iter()
    .any(|&(nx, ny)| {
        let (id, depth) = neighbour(work, cfg, nx, ny);
        id != pixel.opaque_id && pixel.depth < depth
    })
}

/// The alpha of a marked edge with anti-aliasing on, GBATEK's "alpha = 16 or so"
/// (`render-effects.md`, "Anti-aliasing").
// TODO(hw-unverified): the exact value (`render-effects.md`, "Unverified").
const EDGE_ALPHA: u8 = 16;

/// Paints the marked edge pixel `shown` with the colour of its opaque polygon's ID. It keeps its
/// alpha, but with anti-aliasing on it is translucent: it lies over what the pixel held before its
/// polygon.
// TODO(hw-unverified): an edge pixel keeps its alpha without anti-aliasing (`render-effects.md`,
// "Unverified").
fn mark(shown: &mut WorkPixel, cfg: &Resolve) {
    let edge = cfg.edge_color[usize::from(shown.opaque_id >> 3)];
    (shown.color6, shown.alpha) = match (cfg.antialias, cfg.blend && shown.under_alpha != 0) {
        (false, _) => (edge, shown.alpha),
        (true, false) => (edge, EDGE_ALPHA),
        (true, true) => (
            blend(edge, shown.under_color6, EDGE_ALPHA),
            EDGE_ALPHA.max(shown.under_alpha),
        ),
    };
}

/// Makes output line `y` from `work`: an edge pixel is painted ([`mark`]), then each 6-bit channel narrows to the 15-bit colour of [`Pixel3d`] by dropping the
/// low bit (`rasterizer.md`, "The output"). A line `work` does not have is left as it is.
pub(super) fn resolve_line(y: usize, work: &[WorkLine], cfg: &Resolve, out: &mut Line3d) {
    let Some(line) = work.get(y) else { return };
    let narrow = |c: u8| u16::from(c >> 1);
    (0..SCREEN_WIDTH).for_each(|x| {
        let pixel = &line[x];
        let marked = cfg.edge_marking && pixel.edge && is_edge(work, cfg, pixel, x, y);
        let mut shown = *pixel;
        if marked {
            mark(&mut shown, cfg);
        }
        // Fog follows the edge marking, so it fogs the edge colour too (`render-effects.md`, "The
        // order of the effects"). TODO(hw-unverified): that order.
        if let Some(fog) = cfg.fog.filter(|_| pixel.fog) {
            fog.apply(&mut shown);
        }
        out[x] = Pixel3d {
            color: narrow(shown.color6[0])
                | narrow(shown.color6[1]) << 5
                | narrow(shown.color6[2]) << 10,
            alpha: shown.alpha,
        };
    });
}
