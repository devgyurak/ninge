// SPDX-License-Identifier: Apache-2.0
//! Toon and highlight shading (polygon mode 2) through the rasterizer, worked out by hand from
//! `docs/hw/render-effects.md` ("Toon and highlight shading").
//!
//! A pixel of a polygon of mode 2 takes the TOON_TABLE entry its vertex red indexes (the 6-bit red
//! shifted right once, which is the original 5-bit red). Textured, the entry shades the texel as a
//! vertex colour would in modulation, and highlight adds it, held at 63. The unit quad of
//! `texture.rs` reads one texel per pixel and has a white vertex colour, so it indexes entry 31.

use super::texture::*;
use super::*;
use crate::gpu3d::polygon::Ram;

/// POLYGON_ATTR polygon mode 2.
const MODE_TOON: u32 = 2 << 4;
/// DISP3DCNT bit 1: highlight shading, not toon.
const HIGHLIGHT: u16 = 1 << 1;
const DIRECT: u32 = 7;

/// A toon table where entry `index` is `color`.
fn table_with(index: usize, color: u16) -> RenderRegs {
    let mut regs = regs();
    regs.toon_table[index] = color;
    regs
}

/// A colour with the 5-bit channels `r`, `g`, `b`.
fn rgb(r: u16, g: u16, b: u16) -> u16 {
    r | g << 5 | b << 10
}

/// The pixel at (20, 20) of an opaque 16..24 quad of mode 2 and vertex colour `vertex`, under
/// `disp3dcnt` and `regs`.
fn untextured(vertex: u16, disp3dcnt: u16, regs: &RenderRegs) -> Pixel3d {
    let ram = scene(&[(opaque(1) | MODE_TOON, quad(16, 16, 24, 24, 0, vertex))]);
    at(&draw(&ram, disp3dcnt, regs), 20, 20)
}

/// All lines of `ram` over texture memory `mem` under DISP3DCNT `disp3dcnt` and registers `regs`.
fn draw_textured(ram: &Ram, disp3dcnt: u16, mem: &TexMem, regs: &RenderRegs) -> Vec<Line3d> {
    let frame = Frame::new(Scene { ram, swap_bits: 0 }, regs, disp3dcnt);
    let mut lines = vec![[Pixel3d::default(); SCREEN_WIDTH]; crate::SCREEN_HEIGHT];
    frame.draw(&SequentialExecutor, &mem.view(), &mut lines);
    lines
}

/// A scene of the unit quad of mode 2 with a direct-colour 8x8 texture.
fn toon_unit_quad() -> Ram {
    textured(&[(
        opaque(1) | MODE_TOON,
        param(0, 0, DIRECT, 0),
        0,
        unit_quad(),
    )])
}

/// The pixel at (20, 20) of the unit quad with the direct-colour texel `texel` (alpha bit set) in
/// mode 2, drawn with texture mapping and `extra` DISP3DCNT bits.
fn textured_pixel(texel: u16, extra: u16, regs: &RenderRegs) -> Pixel3d {
    let bytes: Vec<u8> = (0..64)
        .flat_map(|_| (texel | 0x8000).to_le_bytes())
        .collect();
    let mem = TexMem::new().image(0, &bytes);
    at(
        &draw_textured(&toon_unit_quad(), TEXTURES_ON | extra, &mem, regs),
        20,
        20,
    )
}

#[test]
fn given_a_toon_polygon_when_drawn_then_the_pixel_is_the_table_entry_of_its_vertex_red() {
    let regs = table_with(20, 0x2B5A);
    assert_eq!(untextured(rgb(20, 31, 7), 0, &regs).color, 0x2B5A);
}

#[test]
fn given_a_toon_polygon_when_the_vertex_red_is_zero_then_the_pixel_is_table_entry_zero() {
    let regs = table_with(0, 0x1357);
    assert_eq!(untextured(rgb(0, 31, 31), 0, &regs).color, 0x1357);
}

#[test]
fn given_two_vertex_colours_with_one_red_when_toon_shaded_then_green_and_blue_change_nothing() {
    let regs = table_with(9, 0x0F0F);
    assert_eq!(
        untextured(rgb(9, 0, 0), 0, &regs),
        untextured(rgb(9, 31, 31), 0, &regs)
    );
}

#[test]
fn given_a_highlight_polygon_without_a_texture_when_drawn_then_the_pixel_is_twice_the_table_entry()
{
    // Table entry (4, 8, 12) widens to (9, 17, 25); doubled it is (18, 34, 50) in 6 bits and
    // (9, 17, 25) in 5.
    let regs = table_with(20, rgb(4, 8, 12));
    assert_eq!(
        untextured(rgb(20, 3, 9), HIGHLIGHT, &regs).color,
        rgb(9, 17, 25)
    );
}

#[test]
fn given_a_bright_table_entry_when_highlight_shades_without_a_texture_then_the_sum_is_held_at_63() {
    // Entry 16 widens to 33: 66 is held at 63, 31 in 5 bits. An entry of 0 adds nothing.
    let regs = table_with(20, rgb(16, 0, 31));
    assert_eq!(
        untextured(rgb(20, 3, 9), HIGHLIGHT, &regs).color,
        rgb(31, 0, 31)
    );
}

#[test]
fn given_a_highlight_polygon_when_it_has_no_texture_then_it_looks_like_one_with_a_white_texture() {
    // Every entry the same, so the vertex red of either polygon picks the same colour.
    let mut regs = regs();
    regs.toon_table = [rgb(4, 11, 20); 32];
    assert_eq!(
        untextured(rgb(20, 3, 9), HIGHLIGHT, &regs),
        textured_pixel(WHITE, HIGHLIGHT, &regs)
    );
}

#[test]
fn given_a_modulation_polygon_when_highlight_is_on_then_it_keeps_its_vertex_colour() {
    let regs = table_with(20, 0x2B5A);
    let ram = scene(&[(opaque(1), quad(16, 16, 24, 24, 0, rgb(20, 3, 9)))]);
    let pixel = at(&draw(&ram, HIGHLIGHT, &regs), 20, 20);
    assert_eq!(pixel.color, rgb(20, 3, 9));
}

#[test]
fn given_a_translucent_toon_polygon_when_drawn_then_the_pixel_keeps_the_polygon_alpha() {
    let regs = table_with(20, 0x2B5A);
    let attr = (15 << 16) | FRONT_BACK | (1 << 24) | MODE_TOON;
    let ram = scene(&[(attr, quad(16, 16, 24, 24, 0, rgb(20, 0, 0)))]);
    let pixel = at(&draw(&ram, 0, &regs), 20, 20);
    assert_eq!((pixel.color, pixel.alpha), (0x2B5A, 15));
}

#[test]
fn given_a_textured_toon_polygon_when_drawn_then_the_texel_is_modulated_by_the_table_colour() {
    // Grey texel 16 and table entry 8 widen to 33 and 17: ((33 + 1) x (17 + 1) - 1) / 64 = 9 in
    // 6 bits, 4 in 5.
    let regs = table_with(31, rgb(8, 8, 8));
    assert_eq!(
        textured_pixel(rgb(16, 16, 16), 0, &regs).color,
        rgb(4, 4, 4)
    );
}

#[test]
fn given_a_textured_highlight_polygon_when_drawn_then_the_table_colour_is_added_to_the_modulation()
{
    // The toon result 9 plus the table's 17 is 26 in 6 bits, 13 in 5.
    let regs = table_with(31, rgb(8, 8, 8));
    assert_eq!(
        textured_pixel(rgb(16, 16, 16), HIGHLIGHT, &regs).color,
        rgb(13, 13, 13)
    );
}

#[test]
fn given_a_bright_texel_when_highlight_adds_the_table_colour_then_the_sum_is_held_at_63() {
    // White texel (63) and table entry 20 (41): modulation gives 41, 41 + 41 = 82 is held at 63.
    let regs = table_with(31, rgb(20, 20, 20));
    assert_eq!(
        textured_pixel(WHITE, HIGHLIGHT, &regs).color,
        rgb(31, 31, 31)
    );
    assert_eq!(textured_pixel(WHITE, 0, &regs).color, rgb(20, 20, 20));
}

#[test]
fn given_texture_mapping_off_when_a_toon_polygon_has_a_texture_then_it_shows_the_table_colour() {
    let regs = table_with(31, 0x2B5A);
    let lines = draw_textured(&toon_unit_quad(), 0, &TexMem::new(), &regs);
    assert_eq!(at(&lines, 20, 20).color, 0x2B5A);
}
