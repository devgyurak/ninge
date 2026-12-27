// SPDX-License-Identifier: Apache-2.0
//! The bits of DISP3DCNT, `0400_0060h`: what the register stores and which bit turns on which
//! rendering effect (`docs/hw/geometry-engine.md`, "DISP3DCNT bits 12 and 13";
//! `docs/hw/render-effects.md`; `docs/hw/textures.md`). The geometry engine and the rasterizer both
//! name the bits from here, so each is defined once.

/// DISP3DCNT: bits 0-11 and 14 are plain read/write; bits 12-13 are status flags, not stored here.
/// Bit 13 (Polygon/Vertex RAM overflow) is raised by the geometry engine and a write of 1
/// acknowledges it; bit 12 (the colour buffer's underflow) is the rasterizer's (#49) and reads 0
/// until then (`geometry-engine.md`, "DISP3DCNT bits 12 and 13").
// TODO(hw-unverified): bit 13 sets on an overflow and clears by a write of 1, bit 12 reads 0 and a
// write of 1 to it does nothing (`gx-stub.md`, "Unverified").
pub(super) const MASK: u16 = 0x4FFF;
/// Bit 13: Polygon/Vertex RAM overflow, write 1 to acknowledge.
pub(super) const OVERFLOW: u32 = 1 << 13;

/// Bit 0: texture mapping on (`textures.md`).
pub(super) const TEXTURE: u16 = 1;
/// Bit 1: polygons of mode 2 are highlight shaded, not toon shaded (`render-effects.md`, "Toon and
/// highlight shading").
pub(super) const HIGHLIGHT: u16 = 1 << 1;
/// Bit 2: the alpha test against ALPHA_TEST_REF is on.
pub(super) const ALPHA_TEST: u16 = 1 << 2;
/// Bit 3: translucent pixels blend with what is there.
pub(super) const BLEND: u16 = 1 << 3;
/// Bit 4: anti-aliasing (`render-effects.md`, "Anti-aliasing").
pub(super) const ANTIALIAS: u16 = 1 << 4;
/// Bit 5: edge marking (`render-effects.md`, "Edge marking").
pub(super) const EDGE_MARKING: u16 = 1 << 5;
/// Bit 6: fog blends only the alpha, the colour stays (`render-effects.md`, "Fog").
pub(super) const FOG_ALPHA_ONLY: u16 = 1 << 6;
/// Bit 7: the fog master enable.
pub(super) const FOG: u16 = 1 << 7;
/// Bits 8-11: the fog depth shift, `FOG_STEP = 400h >> shift`.
pub(super) const FOG_SHIFT_SHIFT: u32 = 8;
pub(super) const FOG_SHIFT_MASK: u16 = 0xF;
/// Bit 14: the rear plane is the bitmaps in texture slots 2 and 3 (`textures.md`, "The rear
/// bitmap").
pub(super) const REAR_BITMAP: u16 = 1 << 14;
