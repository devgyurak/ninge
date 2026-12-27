// SPDX-License-Identifier: Apache-2.0
//! One polygon on one scanline: where it covers, what it interpolates, and the depth test
//! (`docs/hw/rasterizer.md`, "Which pixels a polygon covers", "Colour along a polygon", "Depth").
//!
//! A scanline samples the polygon at its integer y. A pixel is covered from the first whole x at or
//! right of the left edge's crossing to the last whole x left of the right edge's crossing; a
//! polygon that keeps its lower and right edges also covers the last row and the crossing's own x.
//! All of it is arithmetic on 1/256 pixels and 16-bit-fraction weights, truncating toward minus
//! infinity (`>>`), in `i64`.
// TODO(hw-unverified): the coverage rule, the precision and the rounding are the model's, not
// stated by the source (`rasterizer.md`, "Unverified").

use super::LineState;
use super::setup::{
    ATTRS, Attrs, ColorMode, DEPTH, FRAC, IW, IW_ONE, MAX_DEPTH, ONE, OPAQUE, Pass, PolyDraw, S,
    ScreenVertex, Shape, T, Toon,
};
use super::texture;
use super::work::{WorkLine, WorkPixel, blend};
use crate::bus::Textures;
use crate::{SCREEN_HEIGHT, SCREEN_WIDTH};

/// A weight of 1.0 in `lerp`.
const WEIGHT_ONE: i64 = 1 << 16;

/// `a` toward `b` by `t` (0 to [`WEIGHT_ONE`]), per attribute. A channel or depth difference is at
/// most 2^46 (1/W is at most 2^40), so its product with `t` (2^16) fits 64 bits; S and T times 1/W
/// reach 2^55, so only those two are multiplied in 128 bits.
pub(super) fn lerp(a: &Attrs, b: &Attrs, t: i64) -> Attrs {
    let mut out = [0; ATTRS];
    (0..S).for_each(|k| out[k] = a[k] + (((b[k] - a[k]) * t) >> 16));
    (S..ATTRS).for_each(|k| {
        // The result lies between `a[k]` and `b[k]`, so it fits 64 bits again.
        out[k] = a[k] + ((i128::from(b[k] - a[k]) * i128::from(t)) >> 16) as i64;
    });
    out
}

/// The last line of the screen, in 1/256 pixel.
const LAST_ROW: i64 = (SCREEN_HEIGHT as i64 - 1) << FRAC;

/// A crossing of the scanline with an edge.
#[derive(Clone, Copy)]
struct Cross {
    x: i64,
    attrs: Attrs,
    /// The edge is vertical.
    vertical: bool,
}

/// The leftmost and rightmost crossings of row `y` (in 1/256 pixel) with the polygon's edges;
/// `closed` takes an edge's last row too.
fn crossings(vs: &[ScreenVertex], y: i64, closed: bool) -> Option<(Cross, Cross)> {
    let mut left: Option<Cross> = None;
    let mut right: Option<Cross> = None;
    let mut push = |c: Cross| {
        if left.is_none_or(|l| c.x < l.x) {
            left = Some(c);
        }
        match right.as_mut() {
            // Crossings at one x: the right edge is vertical only if every edge there is.
            Some(r) if c.x == r.x => r.vertical &= c.vertical,
            Some(r) if c.x < r.x => {}
            _ => right = Some(c),
        }
    };
    (0..vs.len()).for_each(|i| {
        let (a, b) = (&vs[i], &vs[(i + 1) % vs.len()]);
        let dy = b.y - a.y;
        if dy == 0 {
            // A level edge on this row: both ends cover it, but only when the last row counts.
            if closed && a.y == y {
                push(Cross {
                    x: a.x,
                    attrs: a.attrs,
                    vertical: true,
                });
                push(Cross {
                    x: b.x,
                    attrs: b.attrs,
                    vertical: true,
                });
            }
            return;
        }
        let (lo, hi) = (a.y.min(b.y), a.y.max(b.y));
        let inside = lo <= y && (y < hi || closed && y == hi);
        if inside {
            let t = ((y - a.y) << 16) / dy;
            push(Cross {
                x: a.x + (((b.x - a.x) * t) >> 16),
                attrs: lerp(&a.attrs, &b.attrs, t),
                vertical: a.x == b.x,
            });
        }
    });
    left.zip(right)
}

/// `n / d` rounded to the nearest whole, for a positive `d`: S and T are interpolated in 1/16 texel
/// steps, so an interpolation that lands a hair under a whole texel (a 1/65536 weight cannot hit
/// every span exactly) still reads that texel.
// TODO(hw-unverified): the rounding of the interpolated S and T (`textures.md`, "Unverified").
fn round_div(n: i64, d: i64) -> i64 {
    (2 * n + d).div_euclid(2 * d)
}

/// The tolerance of the equal depth test, either way, in the 24-bit depth (`rasterizer.md`,
/// "Depth").
const EQUAL_TOLERANCE: u32 = 0x200;

/// Where on its polygon a pixel lies: whether it is on the outline (a possible edge) and how much of
/// the pixel the polygon covers, as a 5-bit alpha (31 for all of it).
#[derive(Clone, Copy)]
pub(super) struct Site {
    pub(super) edge: bool,
    pub(super) coverage: u8,
}

impl Site {
    /// A pixel the polygon covers whole.
    const fn whole(edge: bool) -> Self {
        Self {
            edge,
            coverage: OPAQUE as u8,
        }
    }
}

/// What the pixel code reads besides the polygon: the texture memory and the toon table.
#[derive(Clone, Copy)]
pub(super) struct Env<'a> {
    pub(super) textures: &'a Textures<'a>,
    pub(super) toon: &'a Toon,
}

/// The colour stage's result: the pixel's own colour and alpha, before any buffer is consulted.
struct Shaded {
    color6: [u8; 3],
    alpha: u8,
}

/// A pixel that passed every test, as the write stage takes it.
struct Passed {
    x: usize,
    depth: u32,
    shaded: Shaded,
    /// Translucent by its own alpha (not its polygon's), or a shadow polygon's.
    translucent: bool,
}

/// Draws one pixel of attributes `attrs` at `x`, in three stages: the depth test and the polygon's
/// alpha test come first because they need no colour, then the colour ([`shade`]), the alpha, ID and
/// stencil tests ([`test_buffers`]) and last the write ([`write`]).
fn plot(
    x: i64,
    attrs: &Attrs,
    site: Site,
    poly: &PolyDraw,
    env: &Env<'_>,
    state: &mut LineState,
    out: &mut WorkLine,
) {
    let Ok(x) = usize::try_from(x) else { return };
    if x >= SCREEN_WIDTH {
        return;
    }
    // A texel's alpha is at most the polygon's, so a polygon that fails the alpha test draws no
    // pixel at all: skip it before the depth, the division and the texel read.
    if poly.alpha <= poly.alpha_ref {
        return;
    }
    let iw = attrs[IW].max(1);
    let Some(depth) = depth_test(poly, attrs, iw, out[x].depth) else {
        return;
    };
    let mut shaded = shade(poly, attrs, iw, env);
    // A wire frame's lines are opaque whatever the texel's alpha is, once that has passed the alpha
    // test (`textures.md`, "Blending the texel with the vertex colour").
    // TODO(hw-unverified): the alpha test (so the texel of alpha 0 too), the A3I5 format, shadow
    // polygons, and the draw order of such a wire frame (`textures.md`, "Unverified").
    if poly.wire_frame && shaded.alpha > poly.alpha_ref {
        shaded.alpha = OPAQUE as u8;
    }
    let Some(translucent) = test_buffers(x, &shaded, poly, state, out) else {
        return;
    };
    write(
        Passed {
            x,
            depth,
            shaded,
            translucent,
        },
        site,
        poly,
        state,
        out,
    );
}

/// The pixel's depth if it is closer than `kept`, or equal to it within [`EQUAL_TOLERANCE`] for a
/// polygon that asks for that (`rasterizer.md`, "Depth").
fn depth_test(poly: &PolyDraw, attrs: &Attrs, iw: i64, kept: u32) -> Option<u32> {
    // TODO(hw-unverified): in W-buffer mode the depth is the interpolated W, the 1.19.12 value
    // itself, clamped to 24 bits (`rasterizer.md`, "Unverified").
    let depth = if poly.w_buffer {
        (IW_ONE / iw).clamp(0, MAX_DEPTH) as u32
    } else {
        attrs[DEPTH].clamp(0, MAX_DEPTH) as u32
    };
    let passes = if poly.equal {
        depth.abs_diff(kept) <= EQUAL_TOLERANCE
    } else {
        depth < kept
    };
    passes.then_some(depth)
}

/// `color` with the table colour added, held at 63, in highlight mode; `color` as it is in the
/// others (`render-effects.md`, "Toon and highlight shading").
fn highlight(mode: ColorMode, color: [u8; 3], table: [u8; 3]) -> [u8; 3] {
    match mode {
        ColorMode::Highlight => [0, 1, 2].map(|k| color[k].saturating_add(table[k]).min(63)),
        ColorMode::Modulate | ColorMode::Decal | ColorMode::Toon => color,
    }
}

/// The colour stage: the vertex colour, the texel and the toon table combined by the polygon's
/// colour mode. A textured pixel's colour and alpha come from the texel and the vertex colour; its
/// alpha is what the alpha test, the blend and the buffers see (`textures.md`, "Texture alpha,
/// translucency and the buffers"). TODO(hw-unverified): S and T are perspective correct, floor to
/// the texel (`textures.md`, "Unverified").
fn shade(poly: &PolyDraw, attrs: &Attrs, iw: i64, env: &Env<'_>) -> Shaded {
    let Env { textures, toon } = *env;
    // TODO(hw-unverified): the colour is perspective correct and narrows by dropping the low bit
    // (`rasterizer.md`, "Unverified").
    let vertex = [1, 2, 3].map(|k| (attrs[k] / iw).clamp(0, 63) as u8);
    // A polygon of mode 2 shades with the toon table entry its vertex red indexes instead: the 6-bit
    // red is a widened 5-bit one, so `>> 1` gives the entry (`render-effects.md`, "Toon and
    // highlight shading"). TODO(hw-unverified): the index and the table's widening are the model's
    // (`render-effects.md`, "Unverified").
    let table = match poly.color_mode {
        ColorMode::Modulate | ColorMode::Decal => vertex,
        ColorMode::Toon | ColorMode::Highlight => toon[usize::from(vertex[0] >> 1)],
    };
    let (color6, alpha) = match &poly.tex {
        Some(tex) => {
            let texel = tex.texel(textures, round_div(attrs[S], iw), round_div(attrs[T], iw));
            match poly.color_mode {
                ColorMode::Decal => texture::decal(texel, vertex, poly.alpha),
                ColorMode::Modulate | ColorMode::Toon | ColorMode::Highlight => {
                    let (color, alpha) = texture::modulate(texel, table, poly.alpha);
                    (highlight(poly.color_mode, color, table), alpha)
                }
            }
        }
        // TODO(hw-unverified): without a texture a pixel is what a white, solid texel would give:
        // the table colour in toon, twice it in highlight (`render-effects.md`, "Unverified").
        None => (highlight(poly.color_mode, table, table), poly.alpha),
    };
    Shaded { color6, alpha }
}

/// The tests that need the buffers: the alpha test, the same-ID rule of translucent pixels and a
/// shadow polygon's stencil. Returns whether the pixel is translucent, or `None` if it is dropped.
fn test_buffers(
    x: usize,
    shaded: &Shaded,
    poly: &PolyDraw,
    state: &mut LineState,
    out: &WorkLine,
) -> Option<bool> {
    // TODO(hw-unverified): the alpha test, the same-ID rule and the depth write see the texel's
    // alpha, not only the polygon's (`textures.md`, "Unverified").
    if shaded.alpha <= poly.alpha_ref {
        return None;
    }
    // A pixel is translucent by its own alpha, not its polygon's: a texel can be fully opaque in a
    // translucent polygon (`textures.md`). It then takes the opaque path: no blend, depth written.
    // TODO(hw-unverified): so a solid texel can overwrite a nearer translucent pixel that wrote no
    // depth (`textures.md`, "Unverified").
    let shadow = poly.pass.shadow();
    let translucent = poly.pass.translucent() && (u32::from(shaded.alpha) != OPAQUE || shadow);
    // A translucent pixel does not draw over a pixel another translucent pixel of its own ID
    // wrote. TODO(hw-unverified): the rule for ordinary translucent polygons is the model's
    // (`rasterizer.md`, "Unverified").
    if translucent && !shadow && state.translucent[x] && out[x].id == poly.id {
        return None;
    }
    // The shadow polygon's two passes (`rasterizer.md`, "Shadow polygons"). The mask pass only sets
    // the stencil where it passes the depth test. The render pass draws nothing where the flag is
    // set, whichever face of the volume it is, and where the flag is clear it draws if its ID
    // differs from the pixel's; the flags are cleared when the next volume's mask pass begins. The
    // fog flag of a shadowed pixel is the old flag ANDed with the polygon's, as for any translucent
    // pixel. TODO(hw-unverified): the stencil is checked only where the depth test passes, neither
    // pass writes depth, a shadow polygon of alpha 0 or a line segment goes the wire path, and
    // the alpha test hides the mask pass too (`rasterizer.md`, "Unverified").
    match poly.pass {
        Pass::ShadowMask { .. } => {
            state.stencil[x] = true;
            return None;
        }
        Pass::ShadowDraw { .. } => {
            if state.stencil[x] || out[x].id == poly.id {
                return None;
            }
        }
        Pass::Opaque | Pass::Translucent { .. } => {}
    }
    Some(translucent)
}

/// The write stage: blends the pixel with the buffer, applies anti-aliasing's partial alpha, and
/// updates the depth, ID and the edge and fog flags.
fn write(pixel: Passed, site: Site, poly: &PolyDraw, state: &mut LineState, out: &mut WorkLine) {
    let Passed {
        x,
        depth,
        shaded: Shaded { color6: own, alpha },
        translucent,
    } = pixel;
    // The alpha already in the work line stands for the buffer's alpha.
    let below = out[x].alpha;
    // Anti-aliasing: an opaque pixel at the end of a span, which the polygon covers in part, takes
    // that part as its alpha. It blends with the buffer like a translucent pixel but is otherwise
    // opaque: it writes depth, ID and the flags as an opaque pixel does. TODO(hw-unverified): the
    // whole of this is the model's (`render-effects.md`, "Unverified").
    let partial =
        poly.antialias && u32::from(alpha) == OPAQUE && u32::from(site.coverage) != OPAQUE;
    let alpha = if partial { site.coverage } else { alpha };
    let blended = (translucent || partial) && poly.blend && below != 0;
    // Blending: (poly x (A + 1) + buffer x (31 - A)) / 32 per channel, the alpha the larger of the
    // two; it is skipped for an opaque pixel, with blending off and over alpha 0 (`rasterizer.md`,
    // "Translucency, draw order and the rear plane").
    let color6 = if blended {
        blend(own, out[x].color6, alpha)
    } else {
        own
    };
    // A shadow polygon writes no depth in either pass (`rasterizer.md`, "Shadow polygons"). The
    // 6-bit colour narrows to the 15-bit output in the resolve pass (`rasterizer.md`, "The output").
    let write_depth = !poly.pass.shadow() && (!translucent || poly.pass.updates_depth());
    // What a marked edge blends with (`render-effects.md`, "Anti-aliasing"). TODO(hw-unverified):
    // that it is what the last opaque pixel covered (`render-effects.md`, "Unverified").
    // A line segment goes over its pixels twice, so its second write keeps what the first covered.
    let (under_color6, under_alpha) = if translucent || state.writer[x] == poly.first {
        (out[x].under_color6, out[x].under_alpha)
    } else {
        state.writer[x] = poly.first;
        (out[x].color6, below)
    };
    out[x] = WorkPixel {
        under_color6,
        under_alpha,
        color6,
        alpha: if blended { alpha.max(below) } else { alpha },
        depth: if write_depth { depth } else { out[x].depth },
        id: poly.id,
        // Edges are those of opaque polygons, so a translucent pixel must not make one between two
        // polygons of one ID that it covers in part (`render-effects.md`, "Edge marking").
        // TODO(hw-unverified): that it leaves this ID, also when it writes its depth
        // (`render-effects.md`, "Unverified").
        opaque_id: if translucent {
            out[x].opaque_id
        } else {
            poly.id
        },
        // An opaque pixel on its polygon's outline is a possible edge, any other opaque pixel is
        // not; a translucent pixel leaves the flag of what it covers (`render-effects.md`, "Edge
        // marking"). TODO(hw-unverified): that keep and clear rule is the model's
        // (`render-effects.md`, "Unverified").
        edge: if translucent {
            out[x].edge
        } else {
            site.edge && poly.flag_edges
        },
        // An opaque pixel sets the fog flag from the polygon, a translucent one ANDs it
        // (`render-effects.md`, "Fog").
        fog: poly.fog && (!translucent || out[x].fog),
    };
    state.translucent[x] = translucent;
}

/// Polygon `poly` on line `y`: its interior, its edges (a wire frame) or its one dot.
pub(super) fn draw_polygon(
    poly: &PolyDraw,
    vertices: &[ScreenVertex],
    y: usize,
    env: &Env<'_>,
    state: &mut LineState,
    out: &mut WorkLine,
) {
    let Some(vs) = vertices.get(poly.first..poly.first + poly.count) else {
        return;
    };
    // A new shadow volume starts with a clear stencil on every line, whether or not its mask
    // polygon reaches this one.
    if matches!(
        poly.pass,
        Pass::ShadowMask {
            new_volume: true,
            ..
        }
    ) {
        state.stencil = [false; SCREEN_WIDTH];
    }
    let row = (y as i64) << FRAC;
    if row + ONE / 2 <= poly.y_min || row - ONE / 2 > poly.y_max {
        return;
    }
    // A polygon whose vertices all round to one dot draws that dot at its first vertex's depth and
    // colour (`rasterizer.md`), whatever its type.
    match poly.shape {
        Shape::Dot { x, y: dot_y } => {
            if dot_y == y as i64 && dot_shows(poly, x, out) {
                // TODO(hw-unverified): a one-dot polygon is all edge (`render-effects.md`,
                // "Unverified").
                plot(x, &vs[0].attrs, Site::whole(true), poly, env, state, out);
            }
        }
        Shape::Wire => wire(poly, vs, row, env, state, out),
        Shape::Fill | Shape::FlatRow => fill(poly, vs, row, env, state, out),
    }
}

/// Whether a one-dot polygon at column `x` draws. Anti-aliasing hides an opaque one, unless edge
/// marking is on and the dot's ID differs from the one the buffer holds there
/// (`render-effects.md`, "Anti-aliasing").
// TODO(hw-unverified): the exception for edge marking (`render-effects.md`, "Unverified").
fn dot_shows(poly: &PolyDraw, x: i64, out: &WorkLine) -> bool {
    let marked = || {
        usize::try_from(x)
            .ok()
            .and_then(|x| out.get(x))
            .is_some_and(|below| below.id != poly.id)
    };
    !poly.antialias || (poly.flag_edges && marked())
}

/// The interior of an opaque polygon on row `row`.
fn fill(
    poly: &PolyDraw,
    vs: &[ScreenVertex],
    row: i64,
    env: &Env<'_>,
    state: &mut LineState,
    out: &mut WorkLine,
) {
    let Some((left, right)) =
        crossings(vs, row, !poly.exclude_edges || poly.shape == Shape::FlatRow)
    else {
        return;
    };
    // First whole x at or right of the left crossing; the last one left of the right crossing, or
    // on it when the right edge draws. A vertical right edge never does.
    let keeps_right = !poly.exclude_edges && !right.vertical;
    let first = (left.x + ONE - 1) >> FRAC;
    let last = if keeps_right {
        right.x >> FRAC
    } else {
        ((right.x + ONE - 1) >> FRAC) - 1
    };
    // The hardware rounds a polygon's width up to at least one pixel: a span that no pixel starts
    // in still draws its first one (`rasterizer.md`, "Which pixels a polygon covers").
    // TODO(hw-unverified): that a sliver of a larger polygon is widened the same way.
    let span = right.x - left.x;
    // Anti-aliasing (`render-effects.md`, "Anti-aliasing"): the pixel that holds the left crossing is
    // drawn with the covered part of its width, `(256 - fraction) >> 3` in 1/32, when the crossing
    // is not on a pixel edge; the pixel that holds the right crossing, which a polygon that keeps
    // its right edge draws, with `fraction >> 3`. An alpha of 0 draws nothing there and 31 is
    // opaque. TODO(hw-unverified): the coverage is the model's.
    let partial_left = (poly.antialias && left.x & (ONE - 1) != 0)
        .then(|| ((ONE - (left.x & (ONE - 1))) >> 3) as u8)
        .filter(|&a| a != 0);
    let partial_right =
        (poly.antialias && keeps_right).then_some(((right.x & (ONE - 1)) >> 3) as u8);
    let last = if partial_right == Some(0) {
        last - 1
    } else {
        last
    };
    let last = last.max(first);
    // The outline: the first and last pixel of the span, and every pixel of the polygon's first and
    // last row (`render-effects.md`, "Edge marking"). TODO(hw-unverified): which pixels are flagged.
    // The first row the polygon fills is the first whole row at or below its top, the last the last
    // whole row at or above its bottom, whatever fraction the vertices have.
    // Where the polygon runs past the screen, its outline is on the border line or column.
    let outline_row = row - ONE < poly.y_min.max(0) || row + ONE > poly.y_max.min(LAST_ROW);
    let start = first - i64::from(partial_left.is_some());
    let (shown_first, shown_last) = (start.max(0), last.min(SCREEN_WIDTH as i64 - 1));
    (shown_first..=shown_last).for_each(|x| {
        let coverage = match (x < first, x == right.x >> FRAC) {
            (true, _) => partial_left.unwrap_or(OPAQUE as u8),
            // A right pixel of coverage 0 is dropped, unless the width rule widened the span to it: then
            // it is drawn opaque.
            (false, true) => partial_right.filter(|&a| a != 0).unwrap_or(OPAQUE as u8),
            (false, false) => OPAQUE as u8,
        };
        let site = Site {
            edge: outline_row || x == shown_first || x == shown_last,
            coverage,
        };
        let t = if span == 0 {
            0
        } else {
            (((x << FRAC) - left.x) << 16) / span
        };
        let attrs = lerp(&left.attrs, &right.attrs, t.clamp(0, WEIGHT_ONE));
        plot(x, &attrs, site, poly, env, state, out);
    });
}

/// The edges of a wire frame on row `row`: each edge covers the whole x range it crosses within the
/// row's band, one pixel for a steep edge, at the fixed alpha of 31.
// TODO(hw-unverified): the line algorithm is the model's (`rasterizer.md`, "Unverified").
fn wire(
    poly: &PolyDraw,
    vs: &[ScreenVertex],
    row: i64,
    env: &Env<'_>,
    state: &mut LineState,
    out: &mut WorkLine,
) {
    let (band_lo, band_hi) = (row - ONE / 2, row + ONE / 2 - 1);
    (0..vs.len()).for_each(|i| {
        let (a, b) = (&vs[i], &vs[(i + 1) % vs.len()]);
        let (lo, hi) = (a.y.min(b.y), a.y.max(b.y));
        let (y0, y1) = (band_lo.max(lo), band_hi.min(hi));
        if y0 > y1 {
            return;
        }
        let at = |y: i64| -> (i64, i64) {
            let dy = b.y - a.y;
            let t = if dy == 0 {
                0
            } else {
                (((y - a.y) << 16) / dy).clamp(0, WEIGHT_ONE)
            };
            (a.x + (((b.x - a.x) * t) >> 16), t)
        };
        // A level edge spans its whole length in its row.
        let (xa, ta, xb, tb) = if a.y == b.y {
            (a.x, 0, b.x, WEIGHT_ONE)
        } else {
            let ((xa, ta), (xb, tb)) = (at(y0), at(y1));
            (xa, ta, xb, tb)
        };
        let round = |v: i64| (v + ONE / 2) >> FRAC;
        let (x_lo, x_hi) = (round(xa.min(xb)), round(xa.max(xb)));
        (x_lo..=x_hi).for_each(|x| {
            // The weight follows x along the edge, so a textured line walks its texels; a vertical
            // edge (no x span) takes the middle.
            let t = if xa == xb {
                (ta + tb) / 2
            } else {
                let along = ((((x << FRAC) - xa) << 16) / (xb - xa)).clamp(0, WEIGHT_ONE);
                ta + (((tb - ta) * along) >> 16)
            };
            plot(
                x,
                &lerp(&a.attrs, &b.attrs, t),
                Site::whole(true),
                poly,
                env,
                state,
                out,
            );
        });
    });
}
