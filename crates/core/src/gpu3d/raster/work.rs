// SPDX-License-Identifier: Apache-2.0
//! The frame's work buffer: what the draw pass leaves for each pixel and the resolve pass reads
//! (`docs/hw/rasterizer.md`, "Edge marking and fog read neighbours").
//!
//! It lives for one render only: it is a pure function of the scene, the registers and the texture
//! memory, so it is never saved (the saved state is `Machine::frame3d`, the finished output).

use crate::SCREEN_WIDTH;

/// One pixel after drawing.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WorkPixel {
    /// The colour as 6-bit channels, which a blend reads.
    pub(super) color6: [u8; 3],
    /// The 5-bit alpha.
    pub(super) alpha: u8,
    /// The 24-bit depth.
    pub(super) depth: u32,
    /// The polygon ID, 6 bits.
    pub(super) id: u8,
    /// The pixel is a possible edge: an opaque polygon drew it on its outline with edge marking on
    /// (`docs/hw/render-effects.md`, "Edge marking").
    pub(super) edge: bool,
    /// The fog flag: fog applies to this pixel (`docs/hw/render-effects.md`, "Fog").
    pub(super) fog: bool,
}

/// One line of work pixels.
pub(super) type WorkLine = [WorkPixel; SCREEN_WIDTH];
