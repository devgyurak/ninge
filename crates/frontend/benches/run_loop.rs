// SPDX-License-Identifier: Apache-2.0
//! Cost of `Machine::run_frame` on our own `smoke` test ROM, where both CPUs spin, and on our 3D
//! test ROMs, where the software rasterizer draws a frame each time (#272, #52).
//!
//! The scheduler (#21) replaced a fixed ARM9 step loop with rounds that also run the ARM7,
//! so the frame now executes more instructions. Criterion reports the time per frame; compare
//! per instruction (`docs/hw/scheduler.md`: 1,120,380 ARM9 instructions per frame,
//! plus 560,190 ARM7 instructions once the ARM7 runs).

use criterion::{Criterion, criterion_group, criterion_main};
use ninge::executor::FrameExecutor;
use ninge_core::Machine;
use std::hint::black_box;
use std::path::PathBuf;

fn rom(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testroms/build")
        .join(format!("{name}.nds"));
    std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}; run ./scripts/build_testroms.sh first",
            path.display()
        )
    })
}

fn bench(c: &mut Criterion) {
    let mut machine = Machine::new();
    machine
        .load_rom(rom("smoke"))
        .expect("smoke ROM has a valid header");
    let mut group = c.benchmark_group("run_loop");
    group.bench_function("run_frame_smoke", |b| {
        b.iter(|| {
            machine.run_frame(ninge_core::Input::new());
            black_box(machine.frame_count())
        });
    });
    group.finish();
}

/// Frames run before timing, so the ROM has set up its scene and the 3D engine draws every frame.
const WARM_UP_FRAMES: usize = 10;
/// The 3D test ROMs with the most effects on: the frame time is mostly the rasterizer's.
const ROMS_3D: [&str; 6] = [
    "gxtest",
    "gxaa",
    "gxfog",
    "gxshadow",
    "gxtexalpha",
    "gxtoon",
];
/// Pool sizes timed beside the sequential draw (`--3d-threads`).
const POOL_THREADS: [usize; 3] = [2, 4, 8];

/// `run_frame_with` on `rom` through `executor`, named `label` in the group.
fn bench_executor(
    group: &mut criterion::BenchmarkGroup<'_, criterion::measurement::WallTime>,
    rom_name: &str,
    label: &str,
    executor: &FrameExecutor,
) {
    let mut machine = Machine::new();
    machine
        .load_rom(rom(rom_name))
        .expect("test ROM has a valid header");
    (0..WARM_UP_FRAMES).for_each(|_| machine.run_frame_with(ninge_core::Input::new(), executor));
    group.bench_function(format!("{rom_name}/{label}"), |b| {
        b.iter(|| {
            machine.run_frame_with(ninge_core::Input::new(), executor);
            black_box(machine.frame_count())
        });
    });
}

fn bench_3d(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_3d");
    ROMS_3D.iter().for_each(|name| {
        bench_executor(&mut group, name, "sequential", &FrameExecutor::sequential());
        POOL_THREADS.iter().for_each(|&threads| {
            let executor = FrameExecutor::with_threads(threads).expect("a thread pool");
            bench_executor(&mut group, name, &format!("pool-{threads}"), &executor);
        });
    });
    group.finish();
}

criterion_group!(benches, bench, bench_3d);
criterion_main!(benches);
