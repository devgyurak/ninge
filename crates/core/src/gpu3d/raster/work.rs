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
    /// The polygon ID of what was drawn last, 6 bits: what the rules of translucent pixels and
    /// shadows compare.
    pub(super) id: u8,
    /// The polygon ID of the opaque pixel, or of the rear plane, which translucent ones leave: what
    /// edge marking compares (`docs/hw/render-effects.md`, "Edge marking").
    pub(super) opaque_id: u8,
    /// The pixel is a possible edge: an opaque polygon drew it on its outline with edge marking on
    /// (`docs/hw/render-effects.md`, "Edge marking").
    pub(super) edge: bool,
    /// For a possible edge, the colour and alpha the pixel had before its polygon drew it: what an
    /// anti-aliased edge blends with (`docs/hw/render-effects.md`, "Anti-aliasing").
    pub(super) under_color6: [u8; 3],
    pub(super) under_alpha: u8,
    /// The fog flag: fog applies to this pixel (`docs/hw/render-effects.md`, "Fog").
    pub(super) fog: bool,
}

/// `new` of alpha `alpha` over `old`: (new x (alpha + 1) + old x (31 - alpha)) / 32 per channel
/// (`docs/hw/rasterizer.md`, "Translucency, draw order and the rear plane").
// TODO(hw-unverified): the 5-bit formula is applied to 6-bit channels and narrowed after
// (`rasterizer.md`, "Unverified").
pub(super) fn blend(new: [u8; 3], old: [u8; 3], alpha: u8) -> [u8; 3] {
    let a = u16::from(alpha);
    [0, 1, 2].map(|k| ((u16::from(new[k]) * (a + 1) + u16::from(old[k]) * (31 - a)) / 32) as u8)
}

/// One line of work pixels.
pub(super) type WorkLine = [WorkPixel; SCREEN_WIDTH];
