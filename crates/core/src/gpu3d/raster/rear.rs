// SPDX-License-Identifier: Apache-2.0
//! The rear plane as two bitmaps in texture slots 2 and 3 (DISP3DCNT bit 14): colour and alpha per
//! pixel from slot 2, depth from slot 3, scrolled by CLRIMAGE_OFFSET (`docs/hw/textures.md`, "The
//! rear bitmap").
//!
//! Each bitmap is 256x256 entries of 16 bits, row-major, a whole 128 KiB slot. The picture is
//! the visible 256x192 of it, moved by the scroll and wrapping at the right and bottom edges. The
//! polygon ID of every pixel still comes from CLEAR_COLOR, and bit 15 of a depth entry is the fog flag
//! the pixel starts with.

use super::setup::{RearBitmap, expand_clear_depth};
use super::texture::expand6;
use super::work::WorkLine;
use crate::SCREEN_WIDTH;
use crate::bus::{TEX_IMAGE_SLOT_BYTES, Textures};

/// Image offsets of the colour bitmap (slot 2) and the depth bitmap (slot 3).
const COLOR_AT: u32 = 2 * TEX_IMAGE_SLOT_BYTES;
const DEPTH_AT: u32 = 3 * TEX_IMAGE_SLOT_BYTES;
/// Entries on a side of a bitmap.
const SIDE: u32 = 256;

/// Fills work line `y` with the rear bitmaps: the colour, alpha and depth of each pixel. What a slot
/// no bank backs reads is 0, so the pixel is transparent colour 0 at depth 0 (the nearest: nothing
/// draws over it).
// TODO(hw-unverified): the unmapped-slot case, the wrap of the scroll and the depth applying under
// a transparent colour pixel (alpha 0) are the model's (`textures.md`, "Unverified").
pub(super) fn fill(y: usize, bitmap: &RearBitmap, textures: &Textures<'_>, out: &mut WorkLine) {
    // `y` is a screen line, at most 191.
    let row = (y as u32 + u32::from(bitmap.y)) % SIDE;
    (0..SCREEN_WIDTH).for_each(|x| {
        let column = (x as u32 + u32::from(bitmap.x)) % SIDE;
        let at = (row * SIDE + column) * 2;
        let color = textures.image_half(COLOR_AT + at);
        let depth = textures.image_half(DEPTH_AT + at);
        // TODO(hw-unverified): the colour widens to 6 bits as a vertex colour does, as for
        // CLEAR_COLOR (`rasterizer.md`, "Unverified").
        out[x].color6 = [0, 5, 10].map(|shift| expand6((color >> shift) & 0x1F));
        out[x].alpha = if color & 0x8000 != 0 { 31 } else { 0 };
        out[x].depth = expand_clear_depth(depth & 0x7FFF);
        // Bit 15 of a depth entry is the fog flag the pixel starts with (`textures.md`, "The rear
        // bitmap"). TODO(hw-unverified): a rear pixel takes part in fog (`render-effects.md`,
        // "Unverified").
        out[x].fog = depth & 0x8000 != 0;
    });
}
