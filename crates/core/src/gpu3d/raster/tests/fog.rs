// SPDX-License-Identifier: Apache-2.0
//! Fog through the rasterizer, worked out by hand from `docs/hw/render-effects.md` ("Fog").
//!
//! Most tests look at a pixel of the rear plane: its depth is CLEAR_DEPTH times 200h (7FFFh gives
//! FFFFFFh), so the 15-bit depth fog compares is CLEAR_DEPTH itself, and its fog flag is
//! CLEAR_COLOR bit 15. The boundaries are
//! `FOG_OFFSET + FOG_STEP x (n + 1)` with a step of 400h at DISP3DCNT shift 0.

use super::texture::*;
use super::*;
use crate::gpu3d::polygon::Ram;

/// DISP3DCNT bits: edge marking (5), fog alpha only (6), fog enable (7), blending (3).
const EDGE_MARKING: u16 = 1 << 5;
const ALPHA_ONLY: u16 = 1 << 6;
const FOG: u16 = 1 << 7;
/// POLYGON_ATTR bit 15: the polygon takes part in fog.
const FOG_ATTR: u32 = 1 << 15;
/// CLEAR_COLOR bit 15: the rear plane's fog flag.
const REAR_FOG: u32 = 1 << 15;
/// CLEAR_COLOR: white, alpha 31, the fog flag.
const WHITE_FOGGED: u32 = 0x7FFF | REAR_FOG | 31 << 16;

/// Registers with a rear plane as `clear_color` at CLEAR_DEPTH `clear_depth`, FOG_COLOR black at
/// alpha 31, FOG_OFFSET 0 and every density `density`.
fn fog_regs(clear_color: u32, clear_depth: u16, density: u8) -> RenderRegs {
    RenderRegs {
        clear_color,
        clear_depth,
        fog_color: 31 << 16,
        fog_table: [density; 32],
        ..RenderRegs::default()
    }
}

/// The rear plane's pixel at (100, 100) under DISP3DCNT `disp3dcnt` and registers `regs`.
fn rear_pixel(disp3dcnt: u16, regs: &RenderRegs) -> Pixel3d {
    at(&draw(&scene(&[]), disp3dcnt, regs), 100, 100)
}

fn grey(c: u16) -> u16 {
    c | c << 5 | c << 10
}

#[test]
fn given_fog_off_when_the_rear_plane_has_the_fog_flag_then_the_pixel_is_unchanged() {
    let regs = fog_regs(WHITE_FOGGED, 0x7FFF, 64);
    assert_eq!(rear_pixel(0, &regs).color, WHITE);
}

#[test]
fn given_a_clear_fog_flag_when_fog_is_on_then_the_pixel_is_unchanged() {
    let regs = fog_regs(0x7FFF | 31 << 16, 0x7FFF, 64);
    assert_eq!(rear_pixel(FOG, &regs).color, WHITE);
}

#[test]
fn given_a_density_of_64_past_the_last_boundary_when_fog_blends_then_white_goes_half_to_black() {
    // (0 x 64 + 63 x 64) / 128 = 31 in 6 bits, 15 in 5.
    let regs = fog_regs(WHITE_FOGGED, 0x7FFF, 64);
    assert_eq!(rear_pixel(FOG, &regs).color, grey(15));
}

#[test]
fn given_a_density_of_127_when_fog_blends_then_it_counts_as_128_and_the_fog_colour_shows() {
    let mut regs = fog_regs(WHITE_FOGGED, 0x7FFF, 127);
    regs.fog_color = 5 | 20 << 5 | 12 << 10 | 31 << 16;
    assert_eq!(rear_pixel(FOG, &regs).color, 5 | 20 << 5 | 12 << 10);
}

#[test]
fn given_a_depth_between_two_boundaries_when_fog_blends_then_the_density_is_interpolated() {
    // CLEAR_DEPTH 4608 is the depth. Boundary 0 is 1024, the step 1024: 4608 lies 512 past boundary
    // 3 (4096), between entries 3 (12) and 4 (24), so the density is 12 + 12 x 512 / 1024 = 18 and
    // white goes to 63 x (128 - 18) / 128 = 54, 27 in 5 bits (entry 3 alone would give 28).
    let mut regs = fog_regs(WHITE_FOGGED, 4608, 0);
    regs.fog_table = std::array::from_fn(|n| 4 * n as u8);
    regs.fog_table[4] = 24;
    assert_eq!(rear_pixel(FOG, &regs).color, grey(27));
}

#[test]
fn given_a_fog_offset_when_the_depth_is_below_the_moved_first_boundary_then_density_0_is_used() {
    // FOG_OFFSET 1000h moves boundary 0 to 1400h = 5120: depth 4608 is before it, so density 64 of
    // entry 0 applies, where without the offset it lies past boundary 3 and entry 3 (0) does.
    let mut regs = fog_regs(WHITE_FOGGED, 4608, 0);
    regs.fog_table[0] = 64;
    regs.fog_offset = 0x1000;
    assert_eq!(rear_pixel(FOG, &regs).color, grey(15));
}

#[test]
fn given_a_depth_before_the_first_boundary_when_fog_blends_then_density_0_of_the_table_is_used() {
    // CLEAR_DEPTH 512 is below boundary 0 (1024): density 64 of entry 0, not entry 1.
    let mut regs = fog_regs(WHITE_FOGGED, 512, 0);
    regs.fog_table[0] = 64;
    regs.fog_table[1] = 0;
    assert_eq!(rear_pixel(FOG, &regs).color, grey(15));
}

#[test]
fn given_a_depth_before_the_first_boundary_when_fog_blends_the_alpha_then_the_fog_alpha_reads_as_31()
 {
    // The rear plane's alpha is 0 and the fog alpha 8: at density 64 the alpha is (31 x 64) / 128 =
    // 15 here, where past the first boundary it is (8 x 64) / 128 = 4.
    let mut regs = fog_regs(REAR_FOG | 0x7FFF, 512, 64);
    regs.fog_color = 8 << 16;
    let before = rear_pixel(FOG, &regs).alpha;
    regs.clear_depth = 4608;
    let after = rear_pixel(FOG, &regs).alpha;
    assert_eq!((before, after), (15, 4));
}

#[test]
fn given_alpha_only_mode_when_fog_blends_then_the_colour_stays_and_the_alpha_changes() {
    // Fog alpha 0 at density 64 halves the alpha 31 to 15; the white colour is unchanged.
    let mut regs = fog_regs(WHITE_FOGGED, 0x7FFF, 64);
    regs.fog_color = 0;
    let pixel = rear_pixel(FOG | ALPHA_ONLY, &regs);
    assert_eq!((pixel.color, pixel.alpha), (WHITE, 15));
}

#[test]
fn given_a_shift_of_11_when_the_depth_is_zero_then_the_last_density_is_used() {
    // The step is 0, so every boundary is FOG_OFFSET (0) and the last density applies.
    let mut regs = fog_regs(WHITE_FOGGED, 0, 0);
    regs.fog_table[31] = 127;
    assert_eq!(rear_pixel(FOG | 11 << 8, &regs).color, 0);
}

/// The pixel at (20, 20) of the polygons `polygons` over a fogged white rear plane at the far
/// depth, with table density 127 (so a fogged pixel shows the fog colour, black).
fn over_rear(polygons: &[(u32, Vec<Vertex>)], disp3dcnt: u16) -> Pixel3d {
    let regs = fog_regs(WHITE_FOGGED, 0x7FFF, 127);
    at(&draw(&scene(polygons), FOG | disp3dcnt, &regs), 20, 20)
}

/// An opaque 16..24 quad of attributes `attr` near the far plane (depth beyond every boundary).
fn far_quad(attr: u32, z: i32, color: u16) -> (u32, Vec<Vertex>) {
    (attr, quad(16, 16, 24, 24, z, color))
}

#[test]
fn given_an_opaque_polygon_with_the_fog_bit_when_drawn_then_its_pixel_is_fogged() {
    let polygon = far_quad(opaque(1) | FOG_ATTR, 12285, RED);
    assert_eq!(over_rear(&[polygon], 0).color, 0);
}

#[test]
fn given_an_opaque_polygon_without_the_fog_bit_when_drawn_over_a_fogged_rear_then_its_pixel_is_not()
{
    // The opaque pixel replaces the rear plane's flag with the polygon's.
    let polygon = far_quad(opaque(1), 12285, RED);
    assert_eq!(over_rear(&[polygon], 0).color, RED);
}

#[test]
fn given_a_translucent_polygon_without_the_fog_bit_when_it_covers_a_fogged_pixel_then_the_flag_is_cleared()
 {
    let opaque_far = far_quad(opaque(1) | FOG_ATTR, 12285, RED);
    let translucent = far_quad((15 << 16) | FRONT_BACK | (2 << 24), 12282, GREEN);
    assert_eq!(over_rear(&[opaque_far, translucent], 0).color, GREEN);
}

#[test]
fn given_a_translucent_polygon_with_the_fog_bit_when_it_covers_a_fogged_pixel_then_the_flag_stays()
{
    let opaque_far = far_quad(opaque(1) | FOG_ATTR, 12285, RED);
    let translucent = far_quad((15 << 16) | FRONT_BACK | (2 << 24) | FOG_ATTR, 12282, GREEN);
    assert_eq!(over_rear(&[opaque_far, translucent], 0).color, 0);
}

#[test]
fn given_a_translucent_polygon_with_the_fog_bit_when_it_covers_an_unfogged_pixel_then_the_flag_stays_clear()
 {
    let opaque_far = far_quad(opaque(1), 12285, RED);
    let translucent = far_quad((15 << 16) | FRONT_BACK | (2 << 24) | FOG_ATTR, 12282, GREEN);
    assert_eq!(over_rear(&[opaque_far, translucent], 0).color, GREEN);
}

#[test]
fn given_edge_marking_and_fog_when_an_outline_pixel_is_marked_then_the_edge_colour_is_fogged_too() {
    // Edge colour black and fog white at density 64: the marked pixel ends as (63 x 64) / 128 = 31
    // in 6 bits, 15 in 5, which it would not if fog ran first and the edge colour replaced it.
    let mut regs = fog_regs(0x7FFF | 31 << 16, 0x7FFF, 64);
    regs.fog_color = 0x7FFF | 31 << 16;
    let ram = scene(&[(opaque(1) | FOG_ATTR, quad(10, 10, 20, 20, 12285, RED))]);
    let lines = draw(&ram, FOG | EDGE_MARKING, &regs);
    assert_eq!(at(&lines, 10, 15).color, grey(15));
}

#[test]
fn given_the_rear_bitmap_when_a_depth_entry_has_bit_15_then_that_pixel_starts_fogged() {
    // Colour entries are white and solid; depth entries are far, with the fog flag on the left
    // half.
    let color: Vec<u8> = (0..256 * 256)
        .flat_map(|_| 0xFFFFu16.to_le_bytes())
        .collect();
    let depth: Vec<u8> = (0..256 * 256)
        .flat_map(|i| [0xFFFFu16, 0x7FFF][usize::from(i % 256 >= 128)].to_le_bytes())
        .collect();
    let mem = TexMem::new()
        .image(0x4_0000, &color)
        .image(0x6_0000, &depth);
    let regs = fog_regs(0x7FFF | 31 << 16, 0, 127);
    let ram = Ram::default();
    let frame = Frame::new(
        Scene {
            ram: &ram,
            swap_bits: 0,
        },
        &regs,
        FOG | 1 << 14,
    );
    let mut lines = vec![[Pixel3d::default(); SCREEN_WIDTH]; crate::SCREEN_HEIGHT];
    frame.draw(&SequentialExecutor, &mem.view(), &mut lines);
    assert_eq!(
        (at(&lines, 20, 20).color, at(&lines, 200, 20).color),
        (0, WHITE)
    );
}
