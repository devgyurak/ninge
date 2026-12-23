// SPDX-License-Identifier: Apache-2.0
//! The per-frame snapshot: clip coordinates to the screen through each polygon's VIEWPORT, the
//! polygon's drawing attributes and the rear plane (`docs/hw/rasterizer.md`, "From clip
//! coordinates to the screen", "Which pixels a polygon covers", "The rear plane").

use super::Frame;
use super::fog::Fog;
use super::resolve::Resolve;
use super::texture::{self, Tex, rgb6};
use crate::gpu3d::disp3dcnt;
use crate::gpu3d::polygon::{
    ATTR_ALPHA_SHIFT, ATTR_BACK, ATTR_DEPTH_EQUAL, ATTR_FOG, ATTR_FRONT, ATTR_ID_SHIFT,
    ATTR_MODE_SHIFT, ATTR_ONE_DOT, ATTR_UPDATE_DEPTH, MAX_POLYGON_VERTICES, MODE_DECAL,
    MODE_SHADOW, MODE_TOON, Polygon, Ram, Vertex,
};
use crate::gpu3d::render::{RenderRegs, SWAP_MANUAL_SORT, SWAP_W_BUFFER, Scene};

/// Bits after the point in a screen coordinate.
pub(crate) const FRAC: u32 = 8;
/// One pixel in a screen coordinate.
pub(super) const ONE: i64 = 1 << FRAC;
/// The attributes interpolated across a polygon: 1/W, the three colour channels times 1/W, depth,
/// and S and T times 1/W.
pub(super) const ATTRS: usize = 7;
pub(super) type Attrs = [i64; ATTRS];
/// Index of 1/W in [`Attrs`]; the channels follow, the depth is last.
pub(super) const IW: usize = 0;
pub(super) const DEPTH: usize = 4;
/// Index of S (1.11.4) times 1/W; T follows.
pub(super) const S: usize = 5;
pub(super) const T: usize = 6;
/// 1/W is held with this many fractional bits.
pub(super) const IW_ONE: i64 = 1 << 40;
/// The most a screen coordinate may be from 0, in 1/256 pixel (65536 pixels).
const COORD_LIMIT: i64 = 1 << 24;
/// The largest 24-bit depth.
pub(super) const MAX_DEPTH: i64 = 0x00FF_FFFF;

/// A clip W has 12 fractional bits and DISP_1DOT_DEPTH 3: shift right by the difference.
const W_TO_ONE_DOT: u32 = 9;
/// The alpha of an opaque pixel (`texture::OPAQUE`) as a POLYGON_ATTR field.
pub(super) const OPAQUE: u32 = texture::OPAQUE as u32;
/// `FOG_STEP = 400h >> shift` at a shift of 0 (`render-effects.md`, "Fog").
const FOG_STEP_BASE: u32 = 0x400;

/// TOON_TABLE as 6-bit channels, widened as a vertex colour is (`docs/hw/render-effects.md`,
/// "Unverified").
pub(super) type Toon = [[u8; 3]; 32];

/// How a polygon's pixels take their colour from its vertices, its texture and the toon table: the
/// polygon mode and DISP3DCNT bit 1 (`render-effects.md`, "Toon and highlight shading").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColorMode {
    /// Mode 0, and mode 3 (shadow): the vertex colour, times the texel when there is one.
    Modulate,
    /// Mode 1: the texture blends by its alpha instead of multiplying the vertex colour.
    Decal,
    /// Mode 2: the table colour, indexed by the vertex red, replaces the vertex colour.
    Toon,
    /// As toon, and the table colour is added to the pixel.
    Highlight,
}

/// What a polygon covers: its interior, one row, its edges or one dot. A polygon that fits more
/// than one takes the first that applies in the order dot, wire, level row, interior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// The interior, by the coverage rule of `rasterizer.md`, "Which pixels a polygon covers".
    Fill,
    /// Every vertex is on one row: it draws that row, edges and all.
    FlatRow,
    /// Alpha 0 or a line segment: only the edges draw.
    Wire,
    /// The polygon rounds to one dot: where, in whole pixels.
    Dot { x: i64, y: i64 },
}

/// When a polygon draws and what its pixels do to the buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pass {
    /// Alpha 31 or 0: drawn first, in the order the polygons were made.
    Opaque,
    /// Alpha 1 to 30, or an A3I5 or A5I3 texture in modulation mode: drawn after the opaque
    /// polygons and blended into the buffer where a pixel's own alpha is below 31.
    Translucent {
        /// A translucent pixel writes its depth (POLYGON_ATTR bit 11).
        update_depth: bool,
    },
    /// A shadow polygon of ID 0, the mask pass: it draws no colour and sets the stencil.
    ShadowMask {
        /// The pass follows render passes: it starts a new volume and clears the stencil first.
        new_volume: bool,
        /// Drawn with the translucent polygons; false only for alpha 0, which draws as a wire
        /// frame among the opaque ones.
        translucent: bool,
    },
    /// Any other shadow polygon: it draws where the stencil is clear and its ID differs from the
    /// pixel's.
    ShadowDraw {
        /// As for [`Pass::ShadowMask`].
        translucent: bool,
    },
}

impl Pass {
    /// Drawn after the opaque polygons.
    pub(super) fn translucent(self) -> bool {
        match self {
            Self::Opaque => false,
            Self::Translucent { .. } => true,
            Self::ShadowMask { translucent, .. } | Self::ShadowDraw { translucent } => translucent,
        }
    }

    /// One of the two passes of a shadow polygon.
    pub(super) fn shadow(self) -> bool {
        matches!(self, Self::ShadowMask { .. } | Self::ShadowDraw { .. })
    }

    /// A translucent pixel of this polygon writes its depth.
    pub(super) fn updates_depth(self) -> bool {
        matches!(self, Self::Translucent { update_depth: true })
    }
}

/// One vertex on the screen: a position in 1/256 pixel (y down, line 0 first) and its attributes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ScreenVertex {
    pub(super) x: i64,
    pub(super) y: i64,
    pub(super) attrs: Attrs,
}

/// One polygon that draws.
#[derive(Clone, Copy, Debug)]
pub(super) struct PolyDraw {
    /// Index of its first vertex in the frame's vertex list, and how many it has.
    pub(super) first: usize,
    pub(super) count: usize,
    /// The texture the pixels are blended with, if the polygon has one that is drawn.
    pub(super) tex: Option<Tex>,
    /// Anti-aliasing is on and the polygon is one it applies to: opaque, not a wire frame or a line
    /// segment (unless that is one dot), not a shadow polygon (`render-effects.md`,
    /// "Anti-aliasing"). TODO(hw-unverified): these exclusions are the model's; GBATEK says wire
    /// frames are affected by accident (`render-effects.md`, "Unverified"). Edge marking replaces
    /// what this does to a marked edge.
    pub(super) antialias: bool,
    /// A polygon of alpha 0, whose lines are opaque whatever its texture's alpha is (`textures.md`,
    /// "Blending the texel with the vertex colour"). A line segment of another alpha is not one.
    pub(super) wire_frame: bool,
    /// Edge marking is on: an opaque pixel on this polygon's outline is flagged as a possible edge.
    pub(super) flag_edges: bool,
    /// Where the colour comes from.
    pub(super) color_mode: ColorMode,
    /// What it covers.
    pub(super) shape: Shape,
    /// When it draws and what its pixels do to the buffers.
    pub(super) pass: Pass,
    /// The polygon ID, 6 bits.
    pub(super) id: u8,
    /// The alpha of the polygon's pixels, 5 bits: 31 for an opaque polygon, a wire frame and a line
    /// segment, the POLYGON_ATTR alpha for a translucent one.
    pub(super) alpha: u8,
    /// POLYGON_ATTR bit 15: the polygon's pixels set (opaque) or clear (translucent) the fog flag.
    pub(super) fog: bool,
    /// DISP3DCNT bit 3: translucent pixels blend with what is there.
    pub(super) blend: bool,
    /// A pixel draws only if its alpha is greater than this: ALPHA_TEST_REF with the test on, else
    /// 0.
    pub(super) alpha_ref: u8,
    /// The lower and right edges do not draw (`rasterizer.md`, "Which pixels a polygon covers").
    pub(super) exclude_edges: bool,
    /// The depth test passes on equal depth (within a tolerance) instead of less.
    pub(super) equal: bool,
    /// The depth is the W value, not Z (SWAP_BUFFERS bit 1).
    pub(super) w_buffer: bool,
    /// The vertical extent in 1/256 pixel.
    pub(super) y_min: i64,
    pub(super) y_max: i64,
}

/// The scroll of the rear bitmaps: CLRIMAGE_OFFSET's X in bits 0-7 and Y in bits 8-14.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RearBitmap {
    pub(super) x: u8,
    pub(super) y: u8,
}

/// The rear plane's value for a pixel nothing covers.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Clear {
    /// The rear bitmaps in texture slots 2 and 3 (DISP3DCNT bit 14), with the scroll offsets; `None`
    /// for the uniform plane of CLEAR_COLOR and CLEAR_DEPTH.
    pub(super) bitmap: Option<RearBitmap>,
    /// The colour as 6-bit channels (`X x 2 + 1`, 0 stays 0).
    pub(super) color6: [u8; 3],
    pub(super) alpha: u8,
    pub(super) depth: u32,
    pub(super) id: u8,
    /// The fog flag the uniform plane starts with.
    pub(super) fog: bool,
}

/// The 15-bit CLEAR_DEPTH as 24 bits: `X x 200h + ((X + 1) / 8000h) x 1FFh`
/// (`rasterizer.md`, "Depth").
pub(super) fn expand_clear_depth(x: u16) -> u32 {
    let x = u32::from(x);
    x * 0x200 + (x + 1) / 0x8000 * 0x1FF
}

/// The screen position of the vertex `v` through `viewport` (X1, Y1, X2, Y2 in bytes, origin lower
/// left), in 1/256 pixel with y down: the one place the viewport transform is written, for the
/// rasterizer and the debugger alike.
pub(crate) fn screen_xy(v: &Vertex, viewport: u32) -> (i64, i64) {
    let byte = |shift: u32| i64::from((viewport >> shift) & 0xFF);
    let (x1, y1, x2, y2) = (byte(0), byte(8), byte(16), byte(24));
    // TODO(hw-unverified): the width and height are one more than the corner difference, and the
    // division truncates at 1/256 pixel (`rasterizer.md`, "Unverified").
    let width = (x2 - x1 + 1).max(1);
    let height = (y2 - y1 + 1).max(1);
    let w = i64::from(v.w).max(1);
    let sx = (i64::from(v.x) + w) * width * ONE / (2 * w) + x1 * ONE;
    let sy_up = (i64::from(v.y) + w) * height * ONE / (2 * w) + y1 * ONE;
    // The screen is 192 lines tall: a viewport y of 192 is the top edge of line 0. Positions are
    // pixel edges, so a polygon that spans the screen spans lines 0 to 191.
    let sy = 192 * ONE - sy_up;
    // A vertex far outside the screen (a crafted savestate can hold one) is held to a bound that
    // keeps every product below in range. It only guards that case: clamping changes the slope of
    // an edge that starts far out, so a polygon with such a vertex draws different pixels than it
    // would unclamped.
    (
        sx.clamp(-COORD_LIMIT, COORD_LIMIT),
        sy.clamp(-COORD_LIMIT, COORD_LIMIT),
    )
}

/// The vertex `v` seen through `viewport`, with the attributes that are interpolated.
fn to_screen(v: &Vertex, viewport: u32) -> ScreenVertex {
    let (sx, sy) = screen_xy(v, viewport);
    let w = i64::from(v.w).max(1);
    // TODO(hw-unverified): the Z-to-24-bit depth mapping and the 1/W weights are the model's
    // (`rasterizer.md`, "Unverified").
    let depth = ((i64::from(v.z) + w) * MAX_DEPTH / (2 * w)).clamp(0, MAX_DEPTH);
    let iw = IW_ONE / w;
    let [r, g, b] = rgb6(v.color).map(|c| i64::from(c) * iw);
    ScreenVertex {
        x: sx,
        y: sy,
        attrs: [iw, r, g, b, depth, i64::from(v.s) * iw, i64::from(v.t) * iw],
    }
}

/// Twice the signed area of the polygon of `vs` on the screen, y down: negative for an
/// anti-clockwise polygon as the viewer sees it (a front face).
fn area2(vs: &[Vertex], viewport: u32) -> i64 {
    (0..vs.len())
        .map(|i| {
            let (ax, ay) = screen_xy(&vs[i], viewport);
            let (bx, by) = screen_xy(&vs[(i + 1) % vs.len()], viewport);
            // Both coordinates are within `COORD_LIMIT` (1 << 24), so no product overflows.
            ax * by - bx * ay
        })
        .sum()
}

/// Whether POLYGON_ATTR `attr` renders the side of the polygon of `source` that the viewer sees
/// through `viewport`: bit 7 for the front, bit 6 for the back. A line segment has no sides and
/// always renders (`rasterizer.md`, "Facing").
pub(crate) fn renders_side(source: &[Vertex], attr: u32, viewport: u32) -> bool {
    // TODO(hw-unverified): a polygon of zero area counts as front facing.
    let side = if area2(source, viewport) <= 0 {
        ATTR_FRONT
    } else {
        ATTR_BACK
    };
    attr & side != 0 || is_segment(source)
}

/// The snapshot of a scene (`Frame::new`).
pub(super) fn build(scene: Scene<'_>, regs: &RenderRegs, disp3dcnt: u16) -> Frame {
    let ram = scene.ram;
    let mut frame = Frame {
        vertices: Vec::with_capacity(ram.vertices.len()),
        polygons: Vec::with_capacity(ram.polygons.len()),
        clear: clear_from(regs, disp3dcnt),
        resolve: resolve_from(regs, disp3dcnt),
        toon: toon_from(regs),
    };
    ram.polygons.iter().for_each(|p| {
        if let Some(placed) = poly_draw(p, ram, regs, disp3dcnt, scene.swap_bits) {
            let first = frame.vertices.len();
            frame.polygons.push(PolyDraw {
                first,
                ..placed.draw
            });
            frame
                .vertices
                .extend_from_slice(&placed.screen[..placed.draw.count]);
        }
    });
    order_polygons(&mut frame.polygons, scene.swap_bits & SWAP_MANUAL_SORT != 0);
    mark_new_volumes(&mut frame.polygons);
    frame
}

/// A polygon that draws: its drawing attributes and its vertices on the screen.
struct Placed {
    /// With `first` not yet set: it is the vertex list's length when the polygon is added.
    draw: PolyDraw,
    /// The first `draw.count` entries are used.
    screen: [ScreenVertex; MAX_POLYGON_VERTICES],
}

/// The polygon `p` of `ram` as it draws, or `None` when it does not: a vertex that is not
/// there, or a dot behind DISP_1DOT_DEPTH.
fn poly_draw(
    p: &Polygon,
    ram: &Ram,
    regs: &RenderRegs,
    disp3dcnt: u16,
    swap_bits: u8,
) -> Option<Placed> {
    let alpha = (p.attr >> ATTR_ALPHA_SHIFT) & 0x1F;
    let n = usize::from(p.count).min(MAX_POLYGON_VERTICES);
    let mut source = [Vertex::default(); MAX_POLYGON_VERTICES];
    let mut screen = [ScreenVertex::default(); MAX_POLYGON_VERTICES];
    // `n` is at most MAX_POLYGON_VERTICES, the length of both arrays.
    for k in 0..n {
        let v = p
            .vertices
            .get(k)
            .and_then(|&i| ram.vertices.get(usize::from(i)))?;
        source[k] = *v;
        screen[k] = to_screen(v, p.viewport);
    }
    let (source, shown) = (&source[..n], &mut screen[..n]);
    // A line segment is a triangle with a repeated vertex (`rasterizer.md`); a quad with one
    // repeated vertex is an ordinary polygon.
    let segment = is_segment(source);
    // The geometry engine keeps no polygon whose visible side is not rendered, so every one here
    // draws.
    if shown.is_empty() {
        return None;
    }
    let round = |v: i64| (v + ONE / 2) >> FRAC;
    let xs = shown.iter().map(|v| round(v.x));
    let ys = shown.iter().map(|v| round(v.y));
    let (x_lo, x_hi) = (xs.clone().min().unwrap_or(0), xs.max().unwrap_or(0));
    let (y_lo, y_hi) = (ys.clone().min().unwrap_or(0), ys.max().unwrap_or(0));
    // Polygons of 0x0, 1x0, 0x1 and 1x1 dots all draw as one dot (`rasterizer.md`). Only the
    // 0x0 one is subject to the 1-dot depth check: POLYGON_ATTR bit 13, or a vertex whose W
    // (12.3 fixed point) is at most DISP_1DOT_DEPTH; a polygon that fails it does not draw.
    let dot = (x_hi - x_lo <= 1 && y_hi - y_lo <= 1).then_some((x_lo, y_lo));
    // TODO(hw-unverified): the vertex W is truncated, not rounded, to the register's 3
    // fractional bits for the comparison (`rasterizer.md`, "Unverified").
    let nearest_w = source
        .iter()
        .map(|v| i64::from(v.w) >> W_TO_ONE_DOT)
        .min()
        .unwrap_or(0);
    let hidden_dot = x_hi == x_lo
        && y_hi == y_lo
        && p.attr & ATTR_ONE_DOT == 0
        && nearest_w > i64::from(regs.one_dot_depth);
    if hidden_dot {
        return None;
    }
    // A line segment draws as a wire whatever its alpha.
    let y_min_fix = shown.iter().map(|v| v.y).min().unwrap_or(0);
    let y_max_fix = shown.iter().map(|v| v.y).max().unwrap_or(0);
    let wire = is_wire(p.attr, segment);
    let color_mode = color_mode_of(p.attr, disp3dcnt);
    let shadow = is_shadow(p.attr);
    let tex = tex_of(p, disp3dcnt);
    let pass = pass_of(p.attr, color_mode, tex);
    let blend = disp3dcnt & disp3dcnt::BLEND != 0;
    let marked = disp3dcnt & (disp3dcnt::EDGE_MARKING | disp3dcnt::ANTIALIAS) != 0;
    let flat = y_min_fix == y_max_fix;
    let (mut y_min, mut y_max) = (y_min_fix, y_max_fix);
    if flat {
        // The hardware rounds a polygon's height up to at least one line: a level polygon draws
        // on the line nearest it (`rasterizer.md`, "Which pixels a polygon covers").
        // TODO(hw-unverified): which line a level polygon between two lines draws on.
        let line = round(y_min_fix) << FRAC;
        shown.iter_mut().for_each(|v| v.y = line);
        (y_min, y_max) = (line, line);
    }
    let translucent = pass.translucent();
    let draw = PolyDraw {
        first: 0,
        count: n,
        tex,
        color_mode,
        shape: shape_of(dot, wire, flat),
        pass,
        wire_frame: alpha == 0,
        flag_edges: disp3dcnt & disp3dcnt::EDGE_MARKING != 0,
        antialias: disp3dcnt & disp3dcnt::ANTIALIAS != 0
            && !translucent
            && !shadow
            // A dot is a dot even when two of its corners are equal, as in a line segment.
            && (!wire || (dot.is_some() && alpha == OPAQUE)),
        id: ((p.attr >> ATTR_ID_SHIFT) & 0x3F) as u8,
        // A wire frame (alpha 0) draws at alpha 31, as does an opaque polygon.
        // TODO(hw-unverified): a wire frame (alpha 31 here) goes through the alpha test like
        // any pixel (`rasterizer.md`, "Unverified").
        alpha: if alpha_translucent(alpha, shadow) {
            alpha as u8
        } else {
            OPAQUE as u8
        },
        fog: p.attr & ATTR_FOG != 0,
        blend,
        alpha_ref: if disp3dcnt & disp3dcnt::ALPHA_TEST != 0 {
            regs.alpha_test_ref
        } else {
            0
        },
        // Opaque polygons without edge marking and anti-aliasing, and translucent ones with
        // blending off, drop their lower and right edges (`rasterizer.md`).
        // TODO(hw-unverified): a polygon with an alpha-format texture follows the translucent
        // polygons' edge rule (`textures.md`, "Unverified").
        exclude_edges: !wire && if translucent { !blend } else { !marked },
        equal: p.attr & ATTR_DEPTH_EQUAL != 0,
        w_buffer: swap_bits & SWAP_W_BUFFER != 0,
        y_min,
        y_max,
    };
    Some(Placed { draw, screen })
}

/// Whether the polygon of `source` is a line segment: a triangle with a repeated vertex.
pub(crate) fn is_segment(source: &[Vertex]) -> bool {
    source.len() == 3
        && source.iter().enumerate().any(|(i, a)| {
            source[i + 1..]
                .iter()
                .any(|b| (a.x, a.y, a.z, a.w) == (b.x, b.y, b.z, b.w))
        })
}

/// Whether POLYGON_ATTR `attr` makes a wire frame (alpha 0) or `segment` says a line segment.
pub(crate) fn is_wire(attr: u32, segment: bool) -> bool {
    (attr >> ATTR_ALPHA_SHIFT) & 0x1F == 0 || segment
}

/// Whether a polygon of POLYGON_ATTR `attr` is a shadow polygon.
pub(crate) fn is_shadow(attr: u32) -> bool {
    mode_of(attr) == MODE_SHADOW
}

/// The texture a polygon draws with under DISP3DCNT `disp3dcnt`: none for a shadow polygon or with
/// texture mapping off.
fn tex_of(p: &Polygon, disp3dcnt: u16) -> Option<Tex> {
    if !is_shadow(p.attr) && disp3dcnt & disp3dcnt::TEXTURE != 0 {
        Tex::parse(p.texture, p.palette)
    } else {
        None
    }
}

/// Whether the polygon `p` draws with the translucent ones, as `poly_draw` decides it.
pub(crate) fn is_translucent(p: &Polygon, disp3dcnt: u16) -> bool {
    let color_mode = color_mode_of(p.attr, disp3dcnt);
    pass_of(p.attr, color_mode, tex_of(p, disp3dcnt)).translucent()
}

/// The polygon mode, POLYGON_ATTR bits 4-5.
fn mode_of(attr: u32) -> u32 {
    (attr >> ATTR_MODE_SHIFT) & 3
}

/// A polygon alpha of 1 to 30, or any non-zero alpha of a shadow polygon: translucent by its own
/// alpha, and drawn at it. A wire frame (alpha 0) and an alpha of 31 draw opaque (`rasterizer.md`,
/// "Which pixels a polygon covers", "Shadow polygons").
fn alpha_translucent(alpha: u32, shadow: bool) -> bool {
    alpha != 0 && (alpha != OPAQUE || shadow)
}

/// The colour mode of a polygon of POLYGON_ATTR `attr` under DISP3DCNT `disp3dcnt`.
pub(super) fn color_mode_of(attr: u32, disp3dcnt: u16) -> ColorMode {
    // TODO(hw-unverified): a shadow polygon draws no texture (`textures.md`, "Unverified").
    match (mode_of(attr), disp3dcnt & disp3dcnt::HIGHLIGHT != 0) {
        (MODE_DECAL, _) => ColorMode::Decal,
        (MODE_TOON, false) => ColorMode::Toon,
        (MODE_TOON, true) => ColorMode::Highlight,
        _ => ColorMode::Modulate,
    }
}

/// The pass of a polygon of POLYGON_ATTR `attr`, colour mode `color_mode` and texture `tex`. A
/// shadow polygon of ID 0 is the mask pass, which has not started a new volume yet
/// (`mark_new_volumes` decides that on the final order).
pub(super) fn pass_of(attr: u32, color_mode: ColorMode, tex: Option<Tex>) -> Pass {
    let alpha = (attr >> ATTR_ALPHA_SHIFT) & 0x1F;
    let shadow = mode_of(attr) == MODE_SHADOW;
    // A shadow polygon is translucent whatever its alpha but 0: it draws after the opaque ones.
    let by_alpha = alpha_translucent(alpha, shadow);
    match (shadow, (attr >> ATTR_ID_SHIFT) & 0x3F) {
        (true, 0) => Pass::ShadowMask {
            new_volume: false,
            translucent: by_alpha,
        },
        (true, _) => Pass::ShadowDraw {
            translucent: by_alpha,
        },
        // A polygon whose texels can hold a partial alpha draws with the translucent ones, but
        // only where that alpha reaches the pixel: decal ignores it (`textures.md`, "Texture
        // alpha, translucency and the buffers"). TODO(hw-unverified): the draw order of such a
        // polygon.
        (false, _) => {
            let by_texture = color_mode != ColorMode::Decal && tex.is_some_and(|t| t.has_alpha());
            if by_alpha || by_texture {
                Pass::Translucent {
                    update_depth: attr & ATTR_UPDATE_DEPTH != 0,
                }
            } else {
                Pass::Opaque
            }
        }
    }
}

/// The shape of a polygon: a one-dot polygon is a dot whatever else it is, a wire frame or line
/// segment is a wire, and a polygon on one row is level.
pub(super) fn shape_of(dot: Option<(i64, i64)>, wire: bool, flat: bool) -> Shape {
    match (dot, wire, flat) {
        (Some((x, y)), _, _) => Shape::Dot { x, y },
        (None, true, _) => Shape::Wire,
        (None, false, true) => Shape::FlatRow,
        (None, false, false) => Shape::Fill,
    }
}

/// Opaque polygons first, then the translucent ones, sorted by their top line unless the swap
/// asked for manual order. The sort is stable, so equal keys keep the order of completion.
// TODO(hw-unverified): the sort key (`rasterizer.md`, "Unverified").
fn order_polygons(polygons: &mut [PolyDraw], manual: bool) {
    polygons.sort_by_key(|p| {
        (
            p.pass.translucent(),
            if p.pass.translucent() && !manual {
                p.y_min
            } else {
                0
            },
        )
    });
}

/// A mask pass that follows render passes starts a new shadow volume: the flags of the last one
/// are cleared before it sets its own. Decided on the final drawing order, per polygon and not
/// per pixel, so every line agrees (`rasterizer.md`, "Shadow polygons"). TODO(hw-unverified):
/// when the stencil is cleared (`rasterizer.md`, "Unverified").
fn mark_new_volumes(polygons: &mut [PolyDraw]) {
    let mut render_seen = false;
    polygons.iter_mut().for_each(|p| match &mut p.pass {
        Pass::ShadowMask { new_volume, .. } => {
            *new_volume = render_seen;
            render_seen = false;
        }
        Pass::ShadowDraw { .. } => render_seen = true,
        Pass::Opaque | Pass::Translucent { .. } => {}
    });
}

/// The finishing values of the frame: edge marking, the rear plane's ID and depth, and fog.
fn resolve_from(regs: &RenderRegs, disp3dcnt: u16) -> Resolve {
    Resolve {
        edge_marking: disp3dcnt & disp3dcnt::EDGE_MARKING != 0,
        antialias: disp3dcnt & disp3dcnt::ANTIALIAS != 0,
        blend: disp3dcnt & disp3dcnt::BLEND != 0,
        // TODO(hw-unverified): the edge colours widen to 6 bits as a vertex colour does
        // (`render-effects.md`, "Unverified").
        edge_color: regs.edge_color.map(rgb6),
        rear_id: ((regs.clear_color >> 24) & 0x3F) as u8,
        rear_depth: expand_clear_depth(regs.clear_depth),
        fog: (disp3dcnt & disp3dcnt::FOG != 0).then(|| fog_from(regs, disp3dcnt)),
    }
}

/// TOON_TABLE as 6-bit channels.
// TODO(hw-unverified): the table's colours widen to 6 bits as a vertex colour does
// (`render-effects.md`, "Unverified").
fn toon_from(regs: &RenderRegs) -> Toon {
    regs.toon_table.map(rgb6)
}

/// The fog registers of the frame (`render-effects.md`, "Fog").
fn fog_from(regs: &RenderRegs, disp3dcnt: u16) -> Fog {
    let shift = (disp3dcnt >> disp3dcnt::FOG_SHIFT_SHIFT) & disp3dcnt::FOG_SHIFT_MASK;
    Fog {
        alpha_only: disp3dcnt & disp3dcnt::FOG_ALPHA_ONLY != 0,
        step: FOG_STEP_BASE >> shift,
        offset: u32::from(regs.fog_offset),
        table: regs.fog_table,
        // TODO(hw-unverified): the fog colour widens to 6 bits as a vertex colour does
        // (`render-effects.md`, "Unverified").
        color6: rgb6(regs.fog_color as u16),
        alpha: ((regs.fog_color >> 16) & 0x1F) as u8,
    }
}

/// The rear plane from CLEAR_COLOR and CLEAR_DEPTH.
fn clear_from(regs: &RenderRegs, disp3dcnt: u16) -> Clear {
    // TODO(hw-unverified): the clear colour is the 15-bit register value as it is; whether it is
    // expanded to 6 bits like a vertex colour is not stated (`rasterizer.md`, "Unverified").
    Clear {
        // TODO(hw-unverified): the Y offset is bits 8-14 as the register stores them, so 0 to 127
        // (`textures.md`, "Unverified").
        bitmap: (disp3dcnt & disp3dcnt::REAR_BITMAP != 0).then_some(RearBitmap {
            x: (regs.clrimage_offset & 0xFF) as u8,
            y: ((regs.clrimage_offset >> 8) & 0x7F) as u8,
        }),
        color6: rgb6(regs.clear_color as u16),
        alpha: ((regs.clear_color >> 16) & 0x1F) as u8,
        depth: expand_clear_depth(regs.clear_depth),
        id: ((regs.clear_color >> 24) & 0x3F) as u8,
        // CLEAR_COLOR bit 15: the fog flag the rear plane starts with. TODO(hw-unverified): a
        // pixel nothing draws on takes part in fog with the rear plane's flag, ID and depth
        // (`render-effects.md`, "Unverified").
        fog: regs.clear_color & 0x8000 != 0,
    }
}
