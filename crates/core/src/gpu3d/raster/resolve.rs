// SPDX-License-Identifier: Apache-2.0
//! The resolve pass: the finished work buffer to the output lines (`docs/hw/rasterizer.md`, "Edge
//! marking and fog read neighbours"; `docs/hw/render-effects.md`).
//!
//! Line `y` of the output is made from the whole finished buffer, so it may read the lines above
//! and below as well as its own; it writes only its own output line, so the lines stay independent
//! of how a `ScanlineExecutor` schedules them.

use super::fog::Fog;
use super::work::{WorkLine, WorkPixel};
use crate::SCREEN_WIDTH;
use crate::gpu2d::{Line3d, Pixel3d};

/// What the resolve pass reads besides the buffer: the registers' effects for this frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Resolve {
    /// DISP3DCNT bit 5.
    pub(super) edge_marking: bool,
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
        .map_or((cfg.rear_id, cfg.rear_depth), |p| (p.id, p.depth))
}

/// Whether the flagged pixel `pixel` at `(x, y)` is an edge: at least one of its four neighbours has
/// another polygon ID and a greater depth (`render-effects.md`, "Edge marking").
// TODO(hw-unverified): the neighbours' IDs and depths are those of the finished buffer, translucent
// pixels included (`render-effects.md`, "Unverified").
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
        id != pixel.id && pixel.depth < depth
    })
}

/// Makes output line `y` from `work`: an edge pixel takes the colour of its polygon ID and keeps
/// its alpha, then each 6-bit channel narrows to the 15-bit colour of [`Pixel3d`] by dropping the
/// low bit (`rasterizer.md`, "The output"). A line `work` does not have is left as it is.
// TODO(hw-unverified): an edge pixel keeps its alpha (`render-effects.md`, "Unverified").
pub(super) fn resolve_line(y: usize, work: &[WorkLine], cfg: &Resolve, out: &mut Line3d) {
    let Some(line) = work.get(y) else { return };
    let narrow = |c: u8| u16::from(c >> 1);
    (0..SCREEN_WIDTH).for_each(|x| {
        let pixel = &line[x];
        let marked = cfg.edge_marking && pixel.edge && is_edge(work, cfg, pixel, x, y);
        let mut shown = *pixel;
        if marked {
            shown.color6 = cfg.edge_color[usize::from(pixel.id >> 3)];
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
