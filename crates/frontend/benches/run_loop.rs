// SPDX-License-Identifier: Apache-2.0
//! Cost of `Machine::run_frame` on our own `smoke` test ROM, where both CPUs spin, and on our 3D
//! test ROMs, where the software rasterizer draws a frame each time (#272, #52).
//!
//! The scheduler (#21) replaced a fixed ARM9 step loop with rounds that also run the ARM7,
//! so the frame now executes more instructions. Criterion reports the time per frame; compare
//! per instruction (`docs/hw/scheduler.md`: 1,120,380 ARM9 instructions per frame,
//! plus 560,190 ARM7 instructions once the ARM7 runs).

use criterion::{Criterion, criterion_group, criterion_main};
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

fn bench_3d(c: &mut Criterion) {
    let mut group = c.benchmark_group("render_3d");
    ROMS_3D.iter().for_each(|name| {
        let mut machine = Machine::new();
        machine
            .load_rom(rom(name))
            .expect("test ROM has a valid header");
        (0..WARM_UP_FRAMES).for_each(|_| machine.run_frame(ninge_core::Input::new()));
        group.bench_function(*name, |b| {
            b.iter(|| {
                machine.run_frame(ninge_core::Input::new());
                black_box(machine.frame_count())
            });
        });
    });
    group.finish();
}

criterion_group!(benches, bench, bench_3d);
criterion_main!(benches);
