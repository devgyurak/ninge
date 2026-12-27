// SPDX-License-Identifier: Apache-2.0
//! When the rendering engine draws a frame and whether its picture survives a savestate
//! (`docs/hw/rasterizer.md`, "When the hardware draws", "Where the buffer lives and whether it is
//! saved"). The rear plane stands in for a scene: CLEAR_COLOR is a register the program writes at
//! a time of its choosing, and the picture shows it wherever no polygon draws.

use super::timing::{line_start, machine, run_to};
use crate::Input;
use crate::cpu::Bus;
use crate::gpu2d::Pixel3d;
use crate::machine::*;

const CLEAR_COLOR: u32 = 0x0400_0350;
const RENDER_START: u64 = 214;
const LINES: u64 = 263;
/// Opaque red.
const RED: u32 = (31 << 16) | 0x1F;
const GREEN: u32 = (31 << 16) | 0x3E0;

fn set_clear(m: &mut Machine, value: u32) {
    m.bus9().write32(CLEAR_COLOR, value);
}

fn pixel(m: &Machine) -> Pixel3d {
    m.frame3d[0]
}

fn red() -> Pixel3d {
    Pixel3d {
        color: 0x1F,
        alpha: 31,
    }
}

#[test]
fn given_a_clear_colour_written_in_vblank_when_line_214_starts_then_the_picture_has_it() {
    let mut m = machine();
    run_to(&mut m, line_start(200));
    set_clear(&mut m, RED);
    run_to(&mut m, line_start(RENDER_START));
    assert_eq!(pixel(&m), red());
}

#[test]
fn given_a_clear_colour_written_in_vblank_when_the_line_before_214_ends_then_the_picture_is_unchanged()
 {
    let mut m = machine();
    run_to(&mut m, line_start(200));
    set_clear(&mut m, RED);
    run_to(&mut m, line_start(RENDER_START) - 1);
    assert_eq!(pixel(&m), Pixel3d::default());
}

#[test]
fn given_a_clear_colour_written_after_line_214_when_the_frame_ends_then_the_picture_is_unchanged() {
    let mut m = machine();
    run_to(&mut m, line_start(RENDER_START + 1));
    set_clear(&mut m, RED);
    run_to(&mut m, line_start(LINES - 1));
    assert_eq!(pixel(&m), Pixel3d::default());
}

#[test]
fn given_a_clear_colour_written_after_line_214_when_the_next_frame_reaches_214_then_it_shows() {
    let mut m = machine();
    run_to(&mut m, line_start(RENDER_START + 1));
    set_clear(&mut m, RED);
    run_to(&mut m, line_start(LINES + RENDER_START));
    assert_eq!(pixel(&m), red());
}

#[test]
fn given_a_state_saved_between_line_192_and_214_when_loaded_and_run_on_then_it_matches_a_run_without_a_stop()
 {
    let mut whole = machine();
    run_to(&mut whole, line_start(200));
    set_clear(&mut whole, RED);
    let bytes = whole.save_state();
    run_to(&mut whole, line_start(LINES + 10));

    let mut resumed = machine();
    resumed
        .load_state(&bytes)
        .expect("a state this build saved");
    run_to(&mut resumed, line_start(LINES + 10));
    assert_eq!(
        (
            resumed.frame3d == whole.frame3d,
            resumed.save_state() == whole.save_state()
        ),
        (true, true)
    );
}

#[test]
fn given_a_state_saved_after_the_draw_when_loaded_then_the_picture_comes_back_as_it_was() {
    let mut saved = machine();
    set_clear(&mut saved, GREEN);
    run_to(&mut saved, line_start(RENDER_START + 1));
    let mut loaded = machine();
    loaded
        .load_state(&saved.save_state())
        .expect("a state this build saved");
    assert_eq!(loaded.frame3d, saved.frame3d);
}

#[test]
fn given_a_state_saved_at_a_frame_end_stop_when_loaded_and_run_on_then_it_matches_a_run_without_a_stop()
 {
    let mut whole = machine();
    run_to(&mut whole, line_start(200));
    set_clear(&mut whole, RED);
    whole.run_frame(Input::new());
    let bytes = whole.save_state();
    whole.run_frame(Input::new());

    let mut resumed = machine();
    resumed
        .load_state(&bytes)
        .expect("a state this build saved");
    resumed.run_frame(Input::new());
    assert_eq!(
        (
            resumed.frame3d == whole.frame3d,
            resumed.save_state() == whole.save_state()
        ),
        (true, true)
    );
}

#[test]
fn given_a_state_saved_at_an_instruction_stop_beside_line_214_when_loaded_and_run_on_then_it_matches_a_run_without_a_stop()
 {
    let mut whole = machine();
    set_clear(&mut whole, RED);
    run_to(&mut whole, line_start(RENDER_START) - 3);
    // A few instructions: the stop lands on an instruction boundary a hair before the draw.
    let stop = whole.run_until(
        Input::new(),
        &StopSet::frame_end().with_instruction_limit(3),
    );
    let bytes = whole.save_state();
    run_to(&mut whole, line_start(LINES + 10));

    let mut resumed = machine();
    resumed
        .load_state(&bytes)
        .expect("a state this build saved");
    run_to(&mut resumed, line_start(LINES + 10));
    assert_eq!(
        (
            stop,
            resumed.frame3d == whole.frame3d,
            resumed.save_state() == whole.save_state()
        ),
        (StopReason::InstructionLimit, true, true)
    );
}

/// An executor that visits the lines from the last to the first.
struct ReverseExecutor;

impl crate::gpu3d::ScanlineExecutor for ReverseExecutor {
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

/// An executor that draws no line at all: it shows that the machine uses the one it is given.
struct IdleExecutor;

impl crate::gpu3d::ScanlineExecutor for IdleExecutor {
    fn for_each_line<T, F>(&self, _lines: &mut [T], _draw: F)
    where
        T: Send,
        F: Fn(usize, &mut T) + Sync,
    {
    }
}

/// A machine with CLEAR_COLOR set in VBlank, as the frame tests above do.
fn machine_with_clear() -> Machine {
    let mut m = machine();
    run_to(&mut m, line_start(200));
    set_clear(&mut m, RED);
    m
}

/// Runs `frames` frames of `m` through `executor`.
fn run_frames<E: crate::gpu3d::ScanlineExecutor>(m: &mut Machine, frames: usize, executor: &E) {
    (0..frames).for_each(|_| m.run_frame_with(Input::new(), executor));
}

#[test]
fn given_a_custom_executor_when_frames_run_then_the_picture_and_savestate_equal_run_frame() {
    let mut plain = machine_with_clear();
    let mut custom = machine_with_clear();
    run_frames(&mut plain, 3, &crate::gpu3d::SequentialExecutor);
    run_frames(&mut custom, 3, &ReverseExecutor);
    assert_eq!(
        (
            custom.frame3d == plain.frame3d,
            custom.save_state() == plain.save_state()
        ),
        (true, true)
    );
}

#[test]
fn given_an_executor_that_draws_no_line_when_a_frame_runs_then_the_picture_is_left_empty() {
    let mut m = machine_with_clear();
    m.run_frame_with(Input::new(), &IdleExecutor);
    assert_eq!(pixel(&m), Pixel3d::default());
}

#[test]
fn given_two_frames_run_with_different_executors_when_they_end_then_the_state_equals_run_frame() {
    let mut whole = machine_with_clear();
    run_frames(&mut whole, 2, &crate::gpu3d::SequentialExecutor);
    let mut mixed = machine_with_clear();
    mixed.run_frame_with(Input::new(), &ReverseExecutor);
    mixed.run_frame(Input::new());
    assert_eq!(mixed.save_state(), whole.save_state());
}
