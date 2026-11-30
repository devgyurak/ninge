// SPDX-License-Identifier: Apache-2.0
//! The two passes of a frame: the draw pass and the resolve pass go through a `ScanlineExecutor`,
//! and each pass's output does not depend on the order the lines are visited in
//! (`docs/hw/rasterizer.md`, "Edge marking and fog read neighbours").

use super::*;
use crate::gpu3d::executor::ScanlineExecutor;
use crate::gpu3d::raster::resolve::resolve_line;
use crate::gpu3d::raster::work::WorkLine;

/// An executor that visits the lines from the last to the first: any dependence of a line on the
/// order shows as a difference from the sequential one.
struct ReverseExecutor;

impl ScanlineExecutor for ReverseExecutor {
    fn for_each_line<T, F>(&self, lines: &mut [T], draw: F)
    where
        T: Send,
        F: Fn(usize, &mut T) + Sync,
    {
        lines
            .iter_mut()
            .enumerate()
            .rev()
            .for_each(|(y, line)| draw(y, line));
    }
}

/// A scene with overlapping opaque, translucent and textureless polygons over several lines.
fn busy_scene() -> Ram {
    scene(&[
        (opaque(1), quad(10, 10, 90, 80, 0, RED)),
        (opaque(2), quad(50, 40, 130, 120, -500, GREEN)),
        (
            (15 << 16) | FRONT_BACK | (3 << 24),
            quad(30, 60, 160, 150, -900, 0x7C00),
        ),
    ])
}

fn frame_of(ram: &Ram) -> Frame {
    Frame::new(Scene { ram, swap_bits: 0 }, &regs(), 0b1000)
}

/// The draw pass over a fresh work buffer, through `executor`.
fn drawn<E: ScanlineExecutor>(frame: &Frame, executor: &E) -> Vec<WorkLine> {
    let mut work = vec![[WorkPixel::default(); SCREEN_WIDTH]; crate::SCREEN_HEIGHT];
    executor.for_each_line(&mut work, |y, line| {
        frame.draw_line(y, &no_textures(), line);
    });
    work
}

/// The resolve pass over `work`, through `executor`.
fn resolved<E: ScanlineExecutor>(frame: &Frame, work: &[WorkLine], executor: &E) -> Vec<Line3d> {
    let mut lines = vec![[Pixel3d::default(); SCREEN_WIDTH]; crate::SCREEN_HEIGHT];
    executor.for_each_line(&mut lines, |y, line| {
        resolve_line(y, work, &frame.resolve, line)
    });
    lines
}

/// All lines of `frame` through `executor`.
fn render<E: ScanlineExecutor>(frame: &Frame, executor: &E) -> Vec<Line3d> {
    let mut lines = vec![[Pixel3d::default(); SCREEN_WIDTH]; crate::SCREEN_HEIGHT];
    frame.draw(executor, &no_textures(), &mut lines);
    lines
}

/// The work lines as comparable values: colour, alpha, depth and ID of every pixel.
fn flat(work: &[WorkLine]) -> Vec<(u8, u8, u8, u8, u32, u8)> {
    work.iter()
        .flatten()
        .map(|p| {
            (
                p.color6[0],
                p.color6[1],
                p.color6[2],
                p.alpha,
                p.depth,
                p.id,
            )
        })
        .collect()
}

#[test]
fn given_the_lines_visited_in_reverse_when_the_draw_pass_runs_then_the_work_buffer_is_the_same() {
    let frame = frame_of(&busy_scene());
    assert_eq!(
        flat(&drawn(&frame, &ReverseExecutor)),
        flat(&drawn(&frame, &SequentialExecutor))
    );
}

#[test]
fn given_the_lines_visited_in_reverse_when_the_resolve_pass_runs_then_the_output_is_the_same() {
    let frame = frame_of(&busy_scene());
    let work = drawn(&frame, &SequentialExecutor);
    assert!(
        resolved(&frame, &work, &ReverseExecutor) == resolved(&frame, &work, &SequentialExecutor)
    );
}

#[test]
fn given_both_passes_through_the_reverse_executor_when_a_frame_is_drawn_then_it_equals_the_sequential_frame()
 {
    let ram = busy_scene();
    let mut lines = vec![[Pixel3d::default(); SCREEN_WIDTH]; crate::SCREEN_HEIGHT];
    frame_of(&ram).draw(&ReverseExecutor, &no_textures(), &mut lines);
    assert!(lines == draw(&ram, 0b1000, &regs()));
}

#[test]
fn given_a_drawn_frame_when_the_work_buffer_is_read_then_each_line_holds_its_own_polygons() {
    // The draw pass finishes every line before the resolve pass starts, so the resolve pass can read
    // any of them: line 10 holds the first quad's polygon ID and line 5, above it, the rear plane's.
    let frame = frame_of(&busy_scene());
    let work = drawn(&frame, &SequentialExecutor);
    assert_eq!(work[10][20].id, 1);
    assert_eq!(work[5][20].id, 0);
}

/// `quad` moved half a pixel to the right, so a left edge lies inside a pixel.
fn half_a_pixel_right(mut quad: Vec<Vertex>) -> Vec<Vertex> {
    quad.iter_mut().for_each(|v| v.x += 48);
    quad
}

/// The indices of the lines on which `a` and `b` differ.
fn differing_lines(a: &[Line3d], b: &[Line3d]) -> Vec<usize> {
    a.iter()
        .zip(b)
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .map(|(y, _)| y)
        .collect()
}

#[test]
fn given_edge_marking_fog_and_anti_aliasing_on_when_the_lines_are_visited_in_reverse_then_the_frame_is_the_same()
 {
    // DISP3DCNT: blending (3), anti-aliasing (4), edge marking (5), fog (7).
    let disp3dcnt = 0b1011_1000;
    let fog_bit = 1 << 15;
    // The left edges lie between pixels (half a pixel in 1/32 steps), so anti-aliasing has partial
    // pixels to draw.
    let ram = scene(&[
        (
            opaque(1) | fog_bit,
            half_a_pixel_right(quad(10, 10, 90, 80, 0, RED)),
        ),
        (
            opaque(9) | fog_bit,
            half_a_pixel_right(quad(50, 40, 130, 120, -500, GREEN)),
        ),
        (
            (15 << 16) | FRONT_BACK | (3 << 24) | fog_bit,
            quad(30, 60, 160, 150, -900, 0x7C00),
        ),
    ]);
    let mut regs = regs();
    regs.clear_color |= fog_bit;
    regs.fog_table = [64; 32];
    regs.fog_color = 0x1F << 16 | 0x03FF;
    regs.edge_color = [0x1234; 8];
    let frame = Frame::new(
        Scene {
            ram: &ram,
            swap_bits: 0,
        },
        &regs,
        disp3dcnt,
    );
    let reversed = render(&frame, &ReverseExecutor);
    let sequential = render(&frame, &SequentialExecutor);
    assert_eq!(differing_lines(&reversed, &sequential), Vec::<usize>::new());
}
