// SPDX-License-Identifier: Apache-2.0
//! Fog: a pixel blends towards FOG_COLOR by a density looked up from its depth
//! (`docs/hw/render-effects.md`, "Fog").

use super::work::WorkPixel;

/// The densities are 0 (none) to 127 (full, handled as 128) over a blend of 128 parts.
const FULL: i32 = 128;
/// The bits of the 24-bit depth the fog does not compare: it works on 15 bits.
const DEPTH_DROP: u32 = 9;
/// The fog alpha the glitch before the first boundary uses.
const GLITCH_ALPHA: i32 = 31;

/// The fog registers of one frame, with DISP3DCNT bits 6 to 11.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Fog {
    /// DISP3DCNT bit 6: only the alpha is blended, the colour stays.
    pub(super) alpha_only: bool,
    /// `FOG_STEP = 400h >> shift` (DISP3DCNT bits 8-11); 0 for a shift of 11 or more.
    pub(super) step: u32,
    /// FOG_OFFSET, 15 bits.
    pub(super) offset: u32,
    /// FOG_TABLE: 32 densities of 7 bits.
    pub(super) table: [u8; 32],
    /// FOG_COLOR as 6-bit channels.
    pub(super) color6: [u8; 3],
    /// FOG_COLOR's alpha, 5 bits.
    pub(super) alpha: u8,
}

impl Fog {
    /// The density (0 to 128) at `depth`, and whether the depth is before the first boundary, where
    /// the fog alpha glitches (`render-effects.md`, "Fog").
    // `depth` is the 15-bit depth: FOG_OFFSET and the 32 steps of at most 400h each cover 15 bits,
    // so
    // the 24-bit depth drops its low 9 bits, as CLEAR_DEPTH's 15 bits grow by 200h (`apply`).
    // TODO(hw-unverified): the density between two boundaries is interpolated linearly with a
    // division that truncates toward zero
    // (also for a falling table), and the last density is for everything past the last boundary
    // (`render-effects.md`, "Unverified").
    fn density(&self, depth: u32) -> (i32, bool) {
        let first = self.offset + self.step;
        let table = |n: usize| i32::from(self.table[n.min(31)]);
        // TODO(hw-unverified): the fog-alpha glitch and the density 127 rule apply exactly at the
        // first
        // boundary as they do before it (`render-effects.md`, "Unverified").
        let (density, before) = if depth < first {
            (table(0), true)
        } else {
            // A step of 0 puts every boundary at the first one: everything past it is the last.
            let n = (depth - first)
                .checked_div(self.step)
                .map_or(31, |n| n.min(31));
            let n = n as usize;
            let past = depth - first - n as u32 * self.step;
            let (a, b) = (table(n), table(n + 1));
            let interpolated = if n >= 31 {
                a
            } else {
                a + (b - a) * past as i32 / self.step as i32
            };
            (interpolated, false)
        };
        // A density of 127 is handled as 128.
        (if density == 127 { FULL } else { density }, before)
    }

    /// `pixel` after fog: its colour and alpha blended with FOG_COLOR by the density at its depth.
    // TODO(hw-unverified): the blend runs on the 6-bit channels and the 5-bit alpha of the buffer
    // (`render-effects.md`, "Unverified").
    pub(super) fn apply(&self, pixel: &mut WorkPixel) {
        // TODO(hw-unverified): the 24-bit depth is scaled to 15 bits by dropping 9
        // (`render-effects.md`,
        // "Unverified").
        let (density, before) = self.density(pixel.depth >> DEPTH_DROP);
        let mix = |fog: i32, old: i32| ((fog * density + old * (FULL - density)) / FULL) as u8;
        if !self.alpha_only {
            let old = pixel.color6;
            pixel.color6 = [0, 1, 2].map(|k| mix(i32::from(self.color6[k]), i32::from(old[k])));
        }
        let alpha = if before {
            GLITCH_ALPHA
        } else {
            i32::from(self.alpha)
        };
        pixel.alpha = mix(alpha, i32::from(pixel.alpha));
    }
}
