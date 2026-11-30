// SPDX-License-Identifier: Apache-2.0
//! Tests of `executor`: the pool visits every line once, and a frame drawn on a pool is the frame
//! drawn in order, savestate included (the #52 parity condition), over our own 3D test ROMs
//! (`testroms/`, built by `scripts/build_testroms.sh`).

use super::*;
use ninge_core::{Input, Machine, Screen};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The default pool size for each core count, worked out by hand: the cores less the frontend's
/// four threads, never below one.
fn default_threads_mismatches() -> Vec<(usize, usize, usize)> {
    let cases: [(usize, usize); 8] = [
        (0, 1),
        (1, 1),
        (4, 1),
        (5, 1),
        (6, 2),
        (8, 4),
        (12, 8),
        (usize::MAX, usize::MAX - 4),
    ];
    cases
        .iter()
        .map(|&(available, want)| (available, default_threads(available), want))
        .filter(|(_, got, want)| got != want)
        .collect()
}

#[test]
fn given_core_counts_when_the_default_pool_is_sized_then_it_is_cores_less_four_and_at_least_one() {
    assert_eq!(default_threads_mismatches(), vec![]);
}

/// A line as the executor test sees it: how many times it was drawn and the `y` it was drawn as.
type Visit = (usize, usize);

/// The lines of `executor` over `count` lines whose visit is not exactly once at their own index.
fn visit_mismatches<E: ScanlineExecutor>(executor: &E, count: usize) -> Vec<(usize, Visit)> {
    let mut lines: Vec<Visit> = vec![(0, usize::MAX); count];
    executor.for_each_line(&mut lines, |y, line| {
        line.0 += 1;
        line.1 = y;
    });
    lines
        .iter()
        .enumerate()
        .filter(|&(index, &visit)| visit != (1, index))
        .map(|(index, &visit)| (index, visit))
        .collect()
}

#[test]
fn given_a_pool_of_three_when_192_lines_are_drawn_then_each_is_visited_once_with_its_own_y() {
    let executor = RayonExecutor::new(3).expect("a pool of 3 threads");
    assert_eq!(visit_mismatches(&executor, 192), vec![]);
}

#[test]
fn given_a_pool_when_a_count_that_is_not_a_multiple_of_the_task_size_is_drawn_then_each_line_is_visited_once()
 {
    let executor = RayonExecutor::new(4).expect("a pool of 4 threads");
    assert_eq!(visit_mismatches(&executor, 197), vec![]);
}

#[test]
fn given_a_pool_when_no_line_is_drawn_then_nothing_is_visited() {
    let executor = RayonExecutor::new(2).expect("a pool of 2 threads");
    assert_eq!(visit_mismatches(&executor, 0), vec![]);
}

#[test]
fn given_a_frame_executor_for_each_thread_count_when_built_then_one_thread_is_sequential() {
    let kinds: Vec<(usize, bool)> = [0, 1, 2, 3]
        .iter()
        .map(|&threads| {
            let executor = FrameExecutor::with_threads(threads).expect("an executor");
            (threads, matches!(executor, FrameExecutor::Parallel(_)))
        })
        .collect();
    assert_eq!(kinds, vec![(0, false), (1, false), (2, true), (3, true)]);
}

#[test]
fn given_the_thread_count_is_one_when_the_option_is_applied_then_no_pool_is_started() {
    let executor = FrameExecutor::from_option(Some(1)).expect("an executor");
    assert!(matches!(executor, FrameExecutor::Sequential(_)));
}

#[test]
fn given_a_parallel_frame_executor_when_192_lines_are_drawn_then_each_is_visited_once() {
    let executor = FrameExecutor::with_threads(2).expect("an executor");
    assert_eq!(visit_mismatches(&executor, 192), vec![]);
}

/// 3D test ROMs, each with an effect or a texture format the draw pass has its own path for (not
/// `gxtest`, whose picture is the rear plane alone).
const ROMS: [&str; 12] = [
    "gxaa",
    "gxedgemark",
    "gxfog",
    "gxshadow",
    "gxtexalpha",
    "gxtoon",
    "gxrearbmp",
    "gxalpha",
    "gxdepth",
    "gxtexpal",
    "gxtexwrap",
    "gxtex4x4",
];
/// Frames each ROM runs: enough for it to set up its scene and draw it several times.
const FRAMES: usize = 12;

fn machine_of(name: &str) -> Machine {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/build")
        .join(format!("{name}.nds"));
    let rom = std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}; run ./scripts/build_testroms.sh first",
            path.display()
        )
    });
    let mut machine = Machine::new();
    machine.load_rom(rom).expect("a valid test ROM header");
    machine
}

/// What a run leaves: both screens and the savestate bytes.
type Outcome = (Vec<u32>, Vec<u32>, Vec<u8>);

fn run_with<E: ScanlineExecutor>(name: &str, executor: &E) -> Outcome {
    let mut machine = machine_of(name);
    (0..FRAMES).for_each(|_| machine.run_frame_with(Input::new(), executor));
    (
        machine.frame(Screen::Top).to_vec(),
        machine.frame(Screen::Bottom).to_vec(),
        machine.save_state(),
    )
}

/// The distinct colours on either screen of `outcome`.
fn colours(outcome: &Outcome) -> usize {
    outcome
        .0
        .iter()
        .chain(&outcome.1)
        .collect::<BTreeSet<_>>()
        .len()
}

/// The ROMs whose run on `threads` threads differs from the run in order, or whose run shows a
/// single colour (so that the comparison would prove nothing).
fn parity_failures(threads: usize) -> Vec<String> {
    let pool = FrameExecutor::with_threads(threads).expect("a pool");
    ROMS.iter()
        .map(|&name| {
            (
                name,
                run_with(name, &SequentialExecutor),
                run_with(name, &pool),
            )
        })
        .filter_map(
            |(name, ordered, pooled)| match (ordered == pooled, colours(&ordered) > 1) {
                (true, true) => None,
                (false, _) => Some(format!(
                    "{name}: a pool of {threads} differs from the order"
                )),
                (true, false) => Some(format!("{name}: the picture is one colour")),
            },
        )
        .collect()
}

#[test]
fn given_the_3d_test_roms_when_run_on_two_threads_then_frames_and_savestates_equal_the_sequential_run()
 {
    assert_eq!(parity_failures(2), Vec::<String>::new());
}

#[test]
fn given_the_3d_test_roms_when_run_on_five_threads_then_frames_and_savestates_equal_the_sequential_run()
 {
    assert_eq!(parity_failures(5), Vec::<String>::new());
}
