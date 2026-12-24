# The 3D render effects: toon and highlight, edge marking, fog and anti-aliasing

Sources: GBATEK "DS 3D Toon, Edge, Fog, Alpha-Blending, Anti-Aliasing" (TOON_TABLE, EDGE_COLOR,
FOG_COLOR, FOG_OFFSET, FOG_TABLE, Alpha-Blending, Anti-Aliasing, Polygon Size), "DS 3D Display
Control" (DISP3DCNT), "DS 3D Texture Blending" (Toon Shading, Highlight Shading), "DS 3D Polygon
Attributes" (mode 2, bit 15), "DS 3D Rear-Plane" (the fog flag of CLEAR_COLOR and of the rear
bitmap).
Used by: `crates/core/src/gpu3d/raster/`
Phase: 7 (#51). Toon and highlight come first (a pixel's own colour), then the frame's two
passes, then edge marking, fog and anti-aliasing. The pixel rules they build on are in
`rasterizer.md` and `textures.md`.

## Registers

| Address | Name | Width | Access | What it holds |
| --- | --- | --- | --- | --- |
| `0400_0060h` | DISP3DCNT | 16 | R/W | the switches below |
| `0400_0330h` | EDGE_COLOR 0-7 | 8 x 2 | W | RGB555, bits 0-14 |
| `0400_0358h` | FOG_COLOR | 4 | W | bits 0-14 RGB555, bits 16-20 fog alpha |
| `0400_035Ch` | FOG_OFFSET | 2 | W | bits 0-14, unsigned |
| `0400_0360h` | FOG_TABLE 0-31 | 32 x 1 | W | bits 0-6 density |
| `0400_0380h` | TOON_TABLE 0-31 | 32 x 2 | W | RGB555, bits 0-14 |

The registers are stored by the geometry model (`geometry-engine.md`, "The rendering registers");
this note is what the rasterizer does with them.

### DISP3DCNT bits used here

| Bits | Meaning |
| --- | --- |
| 1 | shading of polygon mode 2: 0 toon, 1 highlight |
| 4 | anti-aliasing |
| 5 | edge marking |
| 6 | fog mode: 0 colour and alpha, 1 alpha only |
| 7 | fog master enable |
| 8-11 | fog depth shift (*FOG_STEP = 400h >> shift*) |

Bits 0, 2, 3 and 14 (texture, alpha test, blending, rear bitmap) are in `rasterizer.md` and
`textures.md`.

## Toon and highlight shading (polygon mode 2)

A polygon of mode 2 does not use its interpolated red, green and blue as a colour. Its red channel
*Rv* is an index into TOON_TABLE and the table's colour *(Rs, Gs, Bs)* takes its place; the green
and blue of the vertex colour are unused, and the alpha *Av* stays. DISP3DCNT bit 1 chooses, for
the whole frame, whether the polygons of mode 2 are toon shaded or highlight shaded. GBATEK writes
the formulas for 6-bit channels (5-bit values widened with *X x 2 + 1* for *X > 0*):

- **Toon with a texture:** *R = ((Rt + 1) x (Rs + 1) - 1) / 64*, likewise G and B, and
  *A = ((At + 1) x (Av + 1) - 1) / 64*: modulation with *Rs, Gs, Bs* where the vertex colour would
  be.
- **Highlight with a texture:** the same, plus *Rs* (and *Gs*, *Bs*) added, with the result held
  at 63.
- **Without a texture** GBATEK gives no formula for either mode. It says shading a uniform texture
  is "more or less the same as" shading a uniform vertex colour. The model takes that as: in mode 2
  no texture gives what a white, solid texel gives (*Rt* = 63, *At* = 31), as it already does in
  modulation (mode 0). The modulated part is then *Rs* itself, so **toon** gives *R = Rs*,
  **highlight** gives *R = min(63, Rs + Rs)*, likewise G and B, and the alpha is *Av*.

The table has 32 entries and *Rv* has 6 bits. The 6-bit value is a 5-bit one widened, so *Rv >> 1*
gives the original 5-bit red back (*(2X + 1) >> 1 = X*) and is the index the model uses.

## Edge marking (DISP3DCNT bit 5)

While a polygon is drawn, the pixels on its edges (the wire-frame region) are flagged as possible
edges; the polygon itself draws as usual. Only opaque polygons flag, wire frames included.
When the opaque polygons are drawn, a flagged pixel is repainted with the edge colour
*EDGE_COLOR[ID >> 3]* (the pixel's polygon ID, 0 to 63, picks one of the 8 colours) if at least
one of its four neighbours (up, down, left, right) has a **different polygon ID** and the flagged
pixel's depth is **less** than that neighbour's. A neighbour at the same ID, or with a depth
equal to or less than the pixel's, does not make an edge, so connected polygons of one ID draw no
edge between them. At the screen border the neighbour that is not there is the rear plane's: its
polygon ID (CLEAR_COLOR bits 24-29).

Edge marking also keeps polygons at full size, with their lower and right edges, even if every ID
is equal and no edge is marked (`rasterizer.md`, "Which pixels a polygon covers"). That part is
already in the rasterizer.

GBATEK adds that the marking is reportedly done only after the translucent polygons too, with
these consequences: the edge colour is probably drawn as it is, over a translucent pixel's colour,
not blended; and a translucent polygon that writes depth upsets the depth comparison.

### The model

A pixel carries an **edge flag** in the frame's working state. An opaque pixel that passes its
depth test sets the flag when it lies on its polygon's edge, and clears it otherwise; a
translucent pixel leaves the flag as it is. A pixel is on the edge when it is the first or last
pixel of the polygon's span on its line, or the line is the first or last line of the polygon,
counting only the pixels and lines on the screen; every pixel of a wire frame or a one-dot polygon
is. So a filled polygon that reaches or passes a border of the screen has an outline along that
border, on all four sides alike, and the border rule above decides whether it is marked. The
marking runs over the whole frame after all polygons, the translucent ones included, from the
frame's depth and the ID of the **opaque** pixel last drawn at each place, which also picks the
colour. GBATEK applies edge marking to opaque polygons only and wants no edge between connected
polygons of one ID; it does not say which ID a translucent pixel leaves behind. The model reads the
first two as: a translucent pixel leaves the ID that edge marking uses, so a shadow that ends where
two tiles of a floor meet makes no edge there. A solid texel of a translucent polygon is an opaque
pixel in this, as in the rest of the model (`textures.md`). The marking reads the line above and the line below (the
frame's second pass, `rasterizer.md`, "Edge marking and fog read neighbours"). A marked pixel takes
the edge colour's colour and keeps its alpha; with anti-aliasing on it is translucent instead (see
"Anti-aliasing").

## Fog (DISP3DCNT bit 7)

Fog blends a pixel towards FOG_COLOR the farther away it is. It needs the master enable (bit 7),
and then applies per pixel by the **fog flag** the framebuffer holds for it:

- Drawing an opaque pixel replaces the pixel's flag with POLYGON_ATTR bit 15.
- Drawing a translucent pixel ANDs the old flag with POLYGON_ATTR bit 15.
- A pixel nothing draws on keeps the rear plane's flag: CLEAR_COLOR bit 15, or bit 15 of the pixel's
  depth entry in the rear bitmap (`textures.md`, "The rear bitmap").
- A shadow polygon's render pass ANDs like a translucent pixel (`rasterizer.md`, "Shadow
  polygons").

**Density.** FOG_TABLE holds 32 densities, 0 (none) to 127 (full). They sit at 32 depth boundaries
*FogDepthBoundary[n] = FOG_OFFSET + FOG_STEP x (n + 1)*, with *FOG_STEP = 400h >> shift* (shift
from DISP3DCNT bits 8-11; a shift of 11 to 15 makes the step 0, so only the first and last
density are ever used). A pixel nearer than boundary 0 has density 0 of the table, farther than
the last has density 31, and between two boundaries the density is interpolated linearly. (GBATEK's sentence
says "more distant than FogDepthBoundary[0]" for the last density, which contradicts the sentence
before it; the model reads it as the last boundary, and the interpolation between boundaries is
the model's reading of "linear interpolated".) The
depth is the value of the depth buffer, a Z or a W depending on SWAP_BUFFERS bit 1, in the 15 bits
the boundaries work in: FOG_OFFSET is 15 bits and the 32 steps of at most 400h add up to 8000h,
and CLEAR_DEPTH's 15 bits grow to 24 by 200h, so the model drops the low 9 bits of the 24-bit
depth; for a
translucent pixel it is whatever the depth buffer holds, so a translucent polygon that writes no
depth (POLYGON_ATTR bit 11 clear) is fogged by the depth behind it.

**Blend.** For *Density* 0 to 127, per channel *C* and for the alpha:
*C = (Fog[C] x Density + Pixel[C] x (128 - Density)) / 128*. A density of 127 counts as 128.
With DISP3DCNT bit 6 set only the alpha changes and the colour stays. FOG_COLOR's alpha (bits
16-20) is used in either mode. GBATEK notes a glitch: up to the first boundary the fog alpha is
treated as 31, which is never visible when density 0 is 0.

### The model

The fog flag is part of the working state (a bit per pixel), set by the rear plane and updated at
drawing as above. The fog runs per pixel in the frame's second pass, after the edge marking, from
the pixel's own depth and flag. It computes on the 6-bit channels and 5-bit alpha the buffer holds
(a model choice: GBATEK does not give the precision of the blend).

## Anti-aliasing (DISP3DCNT bit 4)

With bit 4 set, the edges of opaque polygons are anti-aliased: pixels at an edge may become
translucent. GBATEK is short about it. What it states:

- It does not apply to translucent polygons, nor to the interior of a polygon (the squares of a
  chessboard texture are not smoothed).
- It does apply, by accident, to opaque 1-dot polygons, line segments and wire frames, which
  produces dirty lines with missing pixels and makes 1-dot polygons invisible; the workaround is
  to use translucent dots, lines and wires (alpha 30, say).
- It is "correctly" not applied to the edges of edge-marked polygons (those whose ID differs from
  the framebuffer's), so even opaque line segments and wire frames work if they are edge marked
  and anti-aliasing is on.
- It also, by accident, makes the edge pixels of edge-marked polygons translucent ("alpha = 16 or
  so?"), lowering the edge colour's contrast; two such translucent edges that overlap blend twice,
  even with the same ID and with depth update set.
- Edge marking "doesn't work very well" with it.
- Anti-aliasing keeps polygons at full size, as edge marking does.

GBATEK gives no coverage formula, no precision, and does not say whether the hardware looks at
neighbours.

### The model

All of the following is a choice of the model (see "Unverified"):

- Anti-aliasing is applied where the pixel is drawn, not in the second pass, and reads no
  neighbours. What it does to a marked edge is the exception: that is part of the edge marking.
- Only the two pixels at the ends of an opaque, non-wire, non-shadow polygon's span on a line can
  be partial: the pixel that holds the left crossing of the polygon's edge with the line's sample
  height (when the crossing is not on a pixel boundary; this pixel is one the polygon would not
  draw without anti-aliasing), and the pixel that holds the right crossing (when the polygon draws
  its right edge, so not for a vertical one). The coverage is the part of the pixel's width the
  span covers, in 1/256 of a pixel: *256 - f* on the left and *f* on the right, *f* being the
  crossing's fraction of a pixel. The alpha is the coverage shifted right by 3, so in 1/32. An
  alpha of 0 draws nothing there, an alpha of 31 (248/256 and more) is an opaque pixel, and 1 to
  30 make a translucent one. Level (horizontal) edges are not smoothed.
- A partial pixel is written as a translucent pixel of that alpha: it blends with the colour
  buffer (when blending is on and the buffer's alpha is not 0) and the buffer keeps the larger
  alpha. It writes its depth and ID like an opaque pixel, so what draws behind it later still
  tests against it. As an opaque polygon draws first, what it blends with is what was there.
- A sliver whose two crossings fall in one pixel uses only the left crossing's coverage there; the
  pixel the width rule widens to is drawn opaque. The alpha test (DISP3DCNT bit 2) sees the
  polygon's alpha, not the coverage. The right pixel is dropped when the right crossing is on a
  pixel boundary (coverage 0), which a polygon without anti-aliasing would have drawn. A vertical
  right edge is not smoothed even when the left one is. The partial pixel at either end carries
  the edge flag of the outline, in place of the whole pixel next to it.
- An opaque 1-dot polygon does not draw at all, as GBATEK says and a DS Lite confirmed
  (cleancart.nds, #321, `aa-opaque-dot-hidden`; the same dot shows with alpha 30, and with
  anti-aliasing off). It does draw when edge marking is on and its polygon ID differs from the one
  the buffer holds, the exception GBATEK gives for line segments and wire frames.
- Line segments and wire frames are unaffected unless edge marking marks them (see below), so the dirty lines GBATEK describes do not occur. The
  console does drop pixels: it showed 190 of the 192 of an opaque line segment, and all 192 of a
  translucent one (the same ROM, two runs). Which two is not known.
- A **marked edge** (see "Edge marking") has an alpha of 16 whatever its coverage is, the accident
  GBATEK describes. With blending on, the edge colour is blended at that alpha with what the pixel
  held before its polygon drew it, and keeps the larger alpha; the polygon's own colour is not in the
  result. With blending off, or over an alpha of 0, it is the edge colour at alpha 16. On a DS Lite
  the top edge of a grey polygon with a red edge colour over a dark blue rear plane was a mix with
  some red, not full, and no green, so not the grey (cleancart.nds, #321, `edge-aa-translucent`).

## The order of the effects

GBATEK gives no order. The model's: the polygons draw into the frame's buffers (colour, alpha,
depth, ID, edge flag, fog flag; the anti-aliasing is part of this, except for marked edges), the edge
marking runs, then the fog,
and the result is the 3D layer's colour and alpha. The order is observable: fog after edge marking
fogs the edge colour too.

## Edge cases

- Edge marking, fog and anti-aliasing are DISP3DCNT bits that may change between frames; each frame
  uses the value when it is drawn (`rasterizer.md`, "The model").
- With fog on and every density 0, or the fog flag clear everywhere, nothing changes.
- A pixel nothing draws on (including one with alpha 0) has the rear plane's ID, depth and fog
  flag (the model; see "Unverified"). Fog may still change its alpha (FOG_COLOR's alpha), which
  changes how much of the 2D layers behind it shows through the 2D blend.
- A neighbour at the screen border has the rear plane's ID and depth (the model; GBATEK says only
  "in respect to the rear-plane's polygon_id").

## Unverified

- Whether the toon table is indexed by *Rv >> 1* (the 5-bit red) or in another way, and whether the
  table's colours are widened to 6 bits as a vertex colour is. — `gpu3d/raster/span.rs` and
  `setup.rs` — verify by a test ROM with a table of distinct entries and a vertex red of every value.
- What an untextured polygon of mode 2 draws in highlight mode (the model: twice the table colour,
  held at 63, as over a white texture), and the alpha of an untextured pixel (the model: *Av*). —
  `gpu3d/raster/span.rs` — verify by a test ROM.
- Whether the edge, fog and toon colours of the registers are widened to 6 bits as a vertex colour
  is (the model: yes, so the 15-bit output shows the register's value). — `gpu3d/raster/` —
  verify by a test ROM.
- Which pixels are flagged as edges (the model: the ends of every span, the polygon's first
  and last line, every pixel of a wire frame or a one-dot polygon), and that an opaque pixel clears the flag where it is not on an edge while a
  translucent pixel keeps it. — `gpu3d/raster/span.rs` — verify by a test ROM.
- Whether the edge pixel's neighbours at the screen border have the rear plane's depth as well as
  its ID (the model: yes, the depth of CLEAR_DEPTH, also when the rear plane is the bitmaps, whose
  per-pixel depth the border does not use), and whether the marking reads the depth of
  translucent pixels that write it (the model: yes). —
  `gpu3d/raster/resolve.rs` — verify by a test ROM.
- That a filled polygon that reaches or passes a border of the screen is flagged along it (lines 0
  and 191, columns 0 and 255). GBATEK says which ID a border pixel seems to be compared with, not
  which pixels are flagged. — `gpu3d/raster/span.rs` — verify by a test ROM with a polygon that
  fills the screen.
- GBATEK words the condition two ways: the new polygon's ID differs from the old ID in the
  attribute buffer when it is drawn, and (when the pass runs) a neighbour has another ID and a
  greater depth. The model uses only the second, from the finished buffer. — `gpu3d/raster/resolve.rs`
  — verify by a test ROM where a polygon is drawn over another of its ID after a different one.
- GBATEK flags "the wire-frame region" of a polygon. The model flags the ends of each span and the
  first and last line, so a gently sloped edge can leave pixels between its flagged ends unflagged;
  a flagged region the width of the whole outline line would not. — `gpu3d/raster/span.rs` — verify
  by a test ROM with a long shallow edge.
- That a translucent pixel leaves the ID edge marking compares and takes the colour from, whether it
  writes its depth or not, and that a solid texel of a translucent polygon replaces that ID and can
  flag an edge. GBATEK says only that translucent polygons that do write their depth cause a "total
  edge-marking malfunction", because the marking compares depths. — `gpu3d/raster/span.rs`
  — verify by a test ROM.
- Whether edge marking without anti-aliasing keeps a translucent pixel's alpha (the model: yes) and
  overwrites its colour (the model: yes). — `gpu3d/raster/resolve.rs` — verify by a test ROM.
- How the 24-bit depth meets the 15-bit boundaries (the model: its low 9 bits are dropped, which
  GBATEK does not state; it reads from the sizes of FOG_OFFSET and the step), the interpolation's
  rounding (the
  model: truncation toward zero, also for a falling table), and whether the density 127 to 128
  rule and the fog-alpha glitch apply at the first boundary exactly. — `gpu3d/raster/fog.rs` —
  verify by a test ROM with a ramp of depths.
- The order of edge marking and fog (the model: edge marking first). — `gpu3d/raster/resolve.rs`
  — verify by a test ROM with a marked edge in fog.
- Whether a fogged pixel of the rear plane changes its colour when the rear plane's alpha is 0,
  whether such a pixel takes part in fog and edge marking with the rear plane's ID, depth and flag,
  and the fog blend's precision (the model: 6-bit channels, 5-bit alpha). —
  `gpu3d/raster/fog.rs`, `setup.rs` and `rear.rs` — verify by a test ROM.
- Everything of the anti-aliasing in "The model": the coverage's definition, its 1/32
  quantization, that only the ends of a span are partial, that horizontal edges stay sharp, that
  it reads no neighbours, how it blends, what it does to line segments and wire frames, and that
  edge marking brings back a 1-dot polygon. A dot that only its texture makes translucent stays
  visible here; that was not measured. —
  `gpu3d/raster/span.rs` — verify by a test ROM drawing slanted opaque edges over a known
  background, read back through capture.
- Two opaque polygons that share a sloped edge both draw a partial pixel along it, each blending
  with what is behind it at the time (the nearer one over the farther one's edge pixel, the farther
  one over the rear plane), so a mesh shows a seam of the rear plane's colour along shared diagonal
  edges that a hardware anti-aliaser may close. — `gpu3d/raster/span.rs` — verify by a test ROM
  with a strip of triangles over a contrasting rear plane.
- The sliver, alpha test, right-pixel-drop, vertical-right-edge and edge-flag rules listed under
  "The model" of anti-aliasing, and that a pixel of partial coverage which edge marking does not mark
  stays smoothed while edge marking is on. — `gpu3d/raster/span.rs` and
  `setup.rs` — verify by a test ROM.
- How anti-aliasing and edge marking combine. The console showed one marked edge with less red than the
  edge colour and no green. That it is mixed with what is behind the polygon is the model's reading of
  that; the value 16 is GBATEK's guess (the page of the console runs does not list the colour). That
  "behind" is what the last opaque polygon drew over, that with blending off the edge has its whole
  colour at alpha 16, that a translucent pixel drawn later over the edge is
  lost, and that two overlapping edges do not blend twice (GBATEK says they do) are the model's. —
  `gpu3d/raster/resolve.rs` (`mark`) — verify by a test ROM that reads such an edge back.
