// SPDX-License-Identifier: Apache-2.0
//! What the CPUs do while a DMA has the bus. Expected values come from `docs/hw/dma.md` ("How long a
//! transfer takes", "The CPU during a transfer") and `docs/hw/memory-timing.md` ("ARM9": 8 master cycles
//! for a store to a register), never from running the code.

use super::dma::{B_SELF, DST, ENABLE, SRC, WORD, dma_events, rom_with, slot_events};
use crate::cart::test_image::{Image, words};
use crate::cpu::Bus;
use crate::io::DeviceId;
use crate::machine::*;
use crate::scheduler::run_round;

const DMA0SAD: u32 = 0x0400_00B0;
const DMA0CNT: u32 = 0x0400_00B8;
const TM0CNT: u32 = 0x0400_0100;
/// `str r1, [r2]`: the program's DMA start.
const STR_R1_R2: u32 = 0xE582_1000;
/// `ldr r3, [r2]`: DMA0CNT.
const LDR_R3_R2: u32 = 0xE592_3000;
/// `ldr r4, [r5]`: timer 0.
const LDR_R4_R5: u32 = 0xE595_4000;
/// `add r0, r0, #1` and the branch back to it.
const COUNT: [u32; 2] = [0xE280_0001, 0xEAFF_FFFD];
/// 100 words from main RAM to main RAM: 2 + 100 * 18 bus cycles, in master cycles.
const COPY: u32 = ENABLE | WORD | 100;
const COPY_CYCLES: u64 = (2 + 100 * 18) * 2;
/// The master time the store of `COPY` ends and the transfer begins.
const STORED: u64 = 8;

/// A machine whose ARM9 is about to run `program` from its cache with R1 = `COPY` and R2 at
/// DMA0CNT, and whose ARM7 counts in R0. Timer 0 of the ARM9 counts bus cycles from 0.
fn machine(program: &[u32]) -> Machine {
    let mut m = uncached(program);
    m.cache_everything_but_io();
    m
}

/// As [`machine`], with the caches off.
fn uncached(program: &[u32]) -> Machine {
    let mut m = Machine::new();
    m.load_rom(rom_with(program, &COUNT))
        .expect("synthetic image");
    let mut bus = m.bus9();
    bus.write32(DMA0SAD, SRC);
    bus.write32(DMA0SAD + 4, DST);
    bus.write32(TM0CNT, 0x0080_0000);
    let regs = m.arm9.regs_mut();
    regs.set(1, COPY);
    regs.set(2, DMA0CNT);
    regs.set(5, TM0CNT);
    m
}

/// Whole rounds until the master clock is at `time` or past it.
fn run_to(m: &mut Machine, time: u64) {
    while m.scheduler.now() < time {
        run_round(m);
    }
}

fn reg9(m: &Machine, i: usize) -> u32 {
    m.inspect().arm9().regs().get(i)
}

#[test]
fn given_cached_code_when_it_reads_a_timer_during_a_dma_then_the_read_waits_for_the_end() {
    let mut m = machine(&[STR_R1_R2, LDR_R4_R5, B_SELF]);
    run_to(&mut m, STORED + COPY_CYCLES + 100);
    // One tick is two master cycles.
    assert_eq!(u64::from(reg9(&m, 4) & 0xFFFF), (STORED + COPY_CYCLES) / 2);
}

#[test]
fn given_cached_code_when_it_polls_the_channel_it_started_then_the_first_read_finds_it_done() {
    let mut m = machine(&[STR_R1_R2, LDR_R3_R2, B_SELF]);
    run_to(&mut m, STORED + COPY_CYCLES + 100);
    assert_eq!(reg9(&m, 3), COPY & !ENABLE);
}

#[test]
fn given_cached_code_when_it_stays_off_the_bus_then_it_runs_through_the_dma() {
    let mut m = machine(&[STR_R1_R2, COUNT[0], COUNT[1]]);
    run_to(&mut m, STORED + COPY_CYCLES / 2);
    // Two instructions a count, one cycle each.
    let counted = u64::from(reg9(&m, 0));
    assert!(
        counted.abs_diff(COPY_CYCLES / 4) < 64 && m.inspect().dma9().ends(0) != 0,
        "{counted}"
    );
}

#[test]
fn given_uncached_code_when_it_starts_a_dma_then_it_runs_nothing_until_the_end() {
    let mut m = uncached(&[STR_R1_R2, COUNT[0], COUNT[1]]);
    run_to(&mut m, COPY_CYCLES - 100);
    let during = reg9(&m, 0);
    run_to(&mut m, COPY_CYCLES + 1_000);
    assert_eq!((during, reg9(&m, 0) > 0), (0, true));
}

#[test]
fn given_the_arm7_when_its_dma_has_the_bus_then_it_runs_nothing_until_the_end() {
    let mut m = machine(&[B_SELF]);
    let mut bus = m.bus7(0);
    bus.write32(DMA0SAD, SRC);
    bus.write32(DMA0SAD + 4, DST);
    bus.write32(DMA0CNT, COPY);
    // The start fires at the end of the first round.
    run_round(&mut m);
    let count = |m: &Machine| m.inspect().arm7().regs().get(0);
    let before = count(&m);
    run_to(&mut m, COPY_CYCLES - 100);
    let during = count(&m);
    run_to(&mut m, COPY_CYCLES + 1_000);
    assert_eq!((during, count(&m) > before), (before, true));
}

#[test]
fn given_the_arm7_when_the_arm9s_dma_runs_then_it_does_not_wait() {
    let mut m = machine(&[STR_R1_R2, B_SELF]);
    run_to(&mut m, COPY_CYCLES / 2);
    assert!(m.inspect().arm7().regs().get(0) > 50);
}

#[test]
fn given_a_debugger_step_when_the_instruction_needs_the_bus_a_dma_has_then_the_step_ends_after_it()
{
    let mut m = machine(&[STR_R1_R2, LDR_R4_R5, B_SELF]);
    m.step_arm9();
    m.step_arm9();
    assert_eq!(
        (
            u64::from(reg9(&m, 4) & 0xFFFF),
            m.inspect().dma9().control(0) & ENABLE
        ),
        ((STORED + COPY_CYCLES) / 2, 0)
    );
}

#[test]
fn given_a_breakpoint_on_a_waiting_instruction_when_the_run_resumes_then_it_stops_at_the_next_one()
{
    let mut m = machine(&[STR_R1_R2, LDR_R4_R5, B_SELF]);
    let load = m.inspect().arm9().next_instruction() + 4;
    let stops = StopSet::frame_end()
        .with_breakpoint(true, load)
        .with_breakpoint(true, load + 4);
    let first = m.run_until(crate::Input::new(), &stops);
    let second = m.run_until(crate::Input::new(), &stops.resuming(first));
    let at = |pc| StopReason::Breakpoint { arm9: true, pc };
    assert_eq!((first, second), (at(load), at(load + 4)));
}

#[test]
fn given_a_dma_under_way_when_the_machine_is_saved_and_loaded_then_the_frame_equals_an_uninterrupted_one()
 {
    let mut m = machine(&[STR_R1_R2, LDR_R4_R5, B_SELF]);
    run_to(&mut m, COPY_CYCLES / 2);
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    let result = loaded.load_state(&m.save_state());
    let under_way = loaded.inspect().dma9().ends(0);
    let [a, b] = [&mut m, &mut loaded].map(|machine| {
        machine.run_frame(crate::Input::new());
        machine.save_state()
    });
    assert_eq!(
        (result, under_way, a == b),
        (Ok(()), STORED + COPY_CYCLES, true)
    );
}

// ------------------------------------------------------------ stops and steps during the wait

#[test]
fn given_an_arm9_waiting_for_the_bus_when_a_debugger_steps_it_then_the_poll_reads_the_channel_done()
{
    let mut m = machine(&[STR_R1_R2, LDR_R3_R2, B_SELF]);
    run_to(&mut m, COPY_CYCLES / 2);
    let held = m.arm9_hold_until;
    m.step_arm9();
    assert_eq!((held, reg9(&m, 3)), (STORED + COPY_CYCLES, COPY & !ENABLE));
}

#[test]
fn given_a_breakpoint_on_an_instruction_that_waits_over_frame_ends_when_resumed_then_it_is_not_hit_again()
 {
    // 262,144 words take more than eight frames.
    let mut m = machine(&[STR_R1_R2, LDR_R3_R2, B_SELF]);
    m.arm9.regs_mut().set(1, ENABLE | WORD | 0x4_0000);
    let load = m.inspect().arm9().next_instruction() + 4;
    let stops = StopSet::frame_end().with_breakpoint(true, load);
    assert_eq!(
        (breakpoint_hits(&mut m, &stops, 12), reg9(&m, 3) & ENABLE),
        (1, 0)
    );
    assert_ne!(reg9(&m, 3), 0);
}

/// How many of `calls` runs, each resumed from the one before, end at a breakpoint.
fn breakpoint_hits(m: &mut Machine, stops: &StopSet, calls: u32) -> usize {
    let mut last = StopReason::FrameEnd;
    (0..calls)
        .filter(|_| {
            last = m.run_until(crate::Input::new(), &stops.resuming(last));
            last != StopReason::FrameEnd
        })
        .count()
}

#[test]
fn given_an_arm7_transfer_put_off_by_another_channel_when_the_arm7_is_stepped_then_it_waits_for_both()
 {
    let mut m = machine(&[B_SELF]);
    arm7_copy(&mut m, 1, COPY);
    run_round(&mut m);
    // Channel 0 goes first, so channel 1's end moves by the time of channel 0's transfer.
    arm7_copy(&mut m, 0, COPY);
    let before = m.inspect().arm7().next_instruction();
    m.step_arm7();
    assert_eq!(
        (
            m.inspect().dma7().ends(0),
            m.inspect().dma7().ends(1),
            m.inspect().arm7_clock() >= 2 * COPY_CYCLES,
            m.inspect().arm7().next_instruction() != before
        ),
        (0, 0, true, true)
    );
}

/// The ARM7's channel `n` starts a copy from `SRC` to `DST` with `control`.
fn arm7_copy(m: &mut Machine, n: u32, control: u32) {
    let clock = m.inspect().arm7_clock();
    let mut bus = m.bus7(clock);
    bus.write32(DMA0SAD + 12 * n, SRC);
    bus.write32(DMA0SAD + 4 + 12 * n, DST);
    bus.write32(DMA0CNT + 12 * n, control);
}

#[test]
fn given_an_arm9_past_the_end_of_the_arm7s_dma_when_the_arm7_catches_up_then_it_waits_for_the_end_event()
 {
    // Enable still reads set there, so a store that starts the channel again would be lost.
    let mut m = machine(&[B_SELF]);
    arm7_copy(&mut m, 0, COPY);
    run_round(&mut m);
    let past = m.inspect().dma7().ends(0) + 5;
    let now = m.scheduler.now();
    m.scheduler.advance(past - now);
    let before = m.inspect().arm7().next_instruction();
    crate::scheduler::Participants::run_arm7_until(&mut m, past);
    assert_eq!(
        (
            m.inspect().arm7_clock(),
            m.inspect().arm7().next_instruction()
        ),
        (past, before)
    );
}

// ------------------------------------------------------------------ what a refused step undoes

/// `stmia r6, {r0, r7}`.
const STM_R0_R7: u32 = 0xE886_0081;

#[test]
fn given_a_store_that_leaves_the_dtcm_when_the_bus_is_taken_then_it_runs_whole_after_the_end() {
    // The DTCM is over the 16 KiB at 02100000h; the second word of the store lies behind it.
    let mut m = machine(&[STR_R1_R2, STM_R0_R7, B_SELF]);
    let last = 0x0210_3FFC;
    m.arm9.write_cp15(9, 1, 0, 0x0210_0000 | 5 << 1);
    let control = m.arm9.cp15().control();
    m.arm9.write_cp15(1, 0, 0, control | 1 << 16);
    m.arm9.write_cp15(3, 0, 0, 0);
    let regs = m.arm9.regs_mut();
    regs.set(0, 0x1111_1111);
    regs.set(6, last);
    regs.set(7, 0x2222_2222);
    let words = |m: &Machine| (m.inspect().arm9_peek32(last + 4), reg9(m, 6));
    run_to(&mut m, COPY_CYCLES / 2);
    let during = words(&m);
    run_to(&mut m, COPY_CYCLES + 200);
    assert_eq!(
        (during, words(&m), m.inspect().arm9_peek32(last)),
        ((0, last), (0x2222_2222, last), 0x1111_1111)
    );
}

#[test]
fn given_vectors_in_the_itcm_when_an_irq_comes_during_a_dma_then_the_handler_runs_before_its_end() {
    let mut m = machine(&[STR_R1_R2, B_SELF]);
    // The ITCM at 0, low vectors, and a handler that counts in R0 without the bus.
    m.arm9.write_cp15(9, 1, 1, 0x20);
    let control = m.arm9.cp15().control();
    m.arm9.write_cp15(1, 0, 0, (control | 1 << 18) & !(1 << 13));
    let mut bus = m.bus9();
    bus.write32(0x18, COUNT[0]);
    bus.write32(0x1C, COUNT[1]);
    // Timer 1 overflows after 256 ticks and raises IF bit 4.
    bus.write32(0x0400_0210, 1 << 4);
    bus.write32(0x0400_0208, 1);
    bus.write32(TM0CNT + 4, 0x00C0_FF00);
    let cpsr = m.arm9.regs().cpsr();
    m.arm9.regs_mut().set_cpsr(cpsr & !(1 << 7));
    run_to(&mut m, COPY_CYCLES / 2);
    assert!(reg9(&m, 0) > 100 && m.inspect().dma9().ends(0) != 0);
}

// ------------------------------------------- a start queued in a round a stop interrupts

/// `subs r0, r0, #1` and the `bne` back to it: two cycles a pass, from the cache.
const WAIT: [u32; 2] = [0xE250_0001, 0x1AFF_FFFD];
const DISPSTAT: u32 = 0x0400_0004;
/// DISPSTAT bit 1, set while the line is in HBlank (`display-timing.md`).
const IN_HBLANK: u16 = 1 << 1;
/// One halfword, at once.
const ONE_HALFWORD: u32 = ENABLE | 1;
/// Passes of `WAIT` that bring the ARM9 to its store four cycles before the first HBlank: the
/// store takes eight, so it begins before the HBlank and ends after it.
const PASSES: u32 = ((crate::scheduler::HBLANK_START_CYCLES - 4) / 2) as u32;

/// The ARM7's work RAM, where an opcode fetch takes one bus cycle: the ARM7 then overshoots a
/// round's end by less than the ARM9's store takes (`memory-timing.md`, "ARM7").
const ARM7_WORK_RAM: u32 = 0x0380_0000;

/// A machine stopped in the ARM7's part of the round in which the ARM9 started a DMA that copies
/// DISPSTAT to `DST`. The ARM9's store began before the line's HBlank and ended after it, so the
/// start (queued for the cycle after the store began) and the HBlank are both still to fire, and
/// the ARM7 has yet to catch up.
fn stopped_with_a_start_before_the_hblank() -> (Machine, StopReason) {
    stopped_after_a_store_before_the_hblank(ONE_HALFWORD, DMA0CNT)
}

/// As [`stopped_with_a_start_before_the_hblank`], for an ARM9 that stores `value` at `address`.
fn stopped_after_a_store_before_the_hblank(value: u32, address: u32) -> (Machine, StopReason) {
    let mut image = Image::valid();
    image.arm9_code = words(&[WAIT[0], WAIT[1], STR_R1_R2, B_SELF]);
    image.arm7_code = words(&COUNT);
    image.arm7.entry = ARM7_WORK_RAM;
    image.arm7.ram_address = ARM7_WORK_RAM;
    let mut m = Machine::new();
    m.load_rom(image.build()).expect("synthetic image");
    m.cache_everything_but_io();
    let mut bus = m.bus9();
    bus.write32(DMA0SAD, DISPSTAT);
    bus.write32(DMA0SAD + 4, DST);
    let regs = m.arm9.regs_mut();
    regs.set(0, PASSES);
    regs.set(1, value);
    regs.set(2, address);
    let store = m.inspect().arm9().next_instruction() + 8;
    let at_store = m.run_until(
        crate::Input::new(),
        &StopSet::frame_end().with_breakpoint(true, store),
    );
    let in_the_arm7 = StopSet::frame_end()
        .with_breakpoint(false, ARM7_WORK_RAM)
        .with_breakpoint(false, ARM7_WORK_RAM + 4);
    let reason = m.run_until(crate::Input::new(), &in_the_arm7.resuming(at_store));
    (m, reason)
}

/// `machine` run to the end of its frame: its savestate and the halfword the DMA stored.
fn frame_finished(machine: &mut Machine) -> (Vec<u8>, u16) {
    machine.run_until(crate::Input::new(), &StopSet::frame_end());
    (machine.save_state(), machine.bus9().read16(DST))
}

#[test]
fn given_the_stop_helper_when_it_returns_then_a_start_and_the_hblank_are_both_still_to_fire() {
    let (m, reason) = stopped_with_a_start_before_the_hblank();
    assert_eq!(
        (
            matches!(reason, StopReason::Breakpoint { arm9: false, .. }),
            m.inspect().dma9().pending(0),
            m.scheduler.now() > crate::scheduler::HBLANK_START_CYCLES,
            m.inspect().dispstat9() & IN_HBLANK,
        ),
        (true, true, true, 0)
    );
}

#[test]
fn given_a_start_queued_before_an_hblank_when_a_stop_in_the_arm7_is_saved_and_loaded_then_the_frame_equals_the_one_not_saved()
 {
    // The start was queued before the HBlank, so the transfer reads DISPSTAT with the HBlank flag
    // clear; a load keeps that order (`scheduler.md`, "Savestate checks").
    let (mut m, _) = stopped_with_a_start_before_the_hblank();
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    let result = loaded.load_state(&m.save_state());
    let (kept, kept_read) = frame_finished(&mut m);
    let (resumed, resumed_read) = frame_finished(&mut loaded);
    assert_eq!(
        (
            result,
            kept_read & IN_HBLANK,
            resumed_read & IN_HBLANK,
            resumed == kept
        ),
        (Ok(()), 0, 0, true)
    );
}

#[test]
fn given_a_start_queued_before_now_when_the_stop_is_saved_and_loaded_then_the_start_is_queued_where_it_was()
 {
    // The store began four cycles before the HBlank; its start is queued one cycle later.
    let (m, _) = stopped_with_a_start_before_the_hblank();
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    let result = loaded.load_state(&m.save_state());
    let queued = crate::scheduler::HBLANK_START_CYCLES - 3;
    assert_eq!(
        (result, dma_events(&m), dma_events(&loaded)),
        (Ok(()), vec![(queued, true, 0)], vec![(queued, true, 0)])
    );
}

#[test]
fn given_an_overflow_before_the_hblank_when_a_stop_in_the_arm7_is_saved_and_loaded_then_it_is_queued_where_it_was()
 {
    // Timer 0 starts one tick from its overflow, which falls before the HBlank the store runs over.
    const ONE_TICK_LEFT: u32 = 0x0080_FFFF;
    let (m, _) = stopped_after_a_store_before_the_hblank(ONE_TICK_LEFT, TM0CNT);
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    let result = loaded.load_state(&m.save_state());
    let queued = slot_events(&m, DeviceId::Timers);
    assert_eq!(
        (
            result,
            queued.len(),
            queued[0].0 < crate::scheduler::HBLANK_START_CYCLES,
            slot_events(&loaded, DeviceId::Timers),
        ),
        (Ok(()), 1, true, queued)
    );
}
