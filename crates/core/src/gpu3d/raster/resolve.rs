// SPDX-License-Identifier: Apache-2.0
//! The resolve pass: the finished work buffer to the output lines
//! (`docs/hw/rasterizer.md`, "Edge marking and fog read neighbours").
//!
//! Line `y` of the output is made from the whole finished buffer, so it may read the lines above
//! and below as well as its own; it writes only its own output line, so the lines stay independent
//! of how a `ScanlineExecutor` schedules them.

use super::work::WorkLine;
use crate::gpu2d::{Line3d, Pixel3d};

/// Makes output line `y` from `work`: each 6-bit channel narrows to the 15-bit colour of
/// [`Pixel3d`] by dropping the low bit (`rasterizer.md`, "The output"). A line `work` does not
/// have is left as it is.
pub(super) fn resolve_line(y: usize, work: &[WorkLine], out: &mut Line3d) {
    let Some(line) = work.get(y) else { return };
    let narrow = |c: u8| u16::from(c >> 1);
    line.iter().zip(out.iter_mut()).for_each(|(pixel, out)| {
        *out = Pixel3d {
            color: narrow(pixel.color6[0])
                | narrow(pixel.color6[1]) << 5
                | narrow(pixel.color6[2]) << 10,
            alpha: pixel.alpha,
        };
    });
}
