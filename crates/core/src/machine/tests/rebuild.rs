// SPDX-License-Identifier: Apache-2.0
//! The event queue after a savestate load (#112). The queue is not saved; a load rebuilds it from
//! the device state and `now`, so a loaded machine must hold the same events, in the same firing
//! order, as the machine that was never interrupted, and must stay identical to it afterwards.
//! Expected values come from `docs/hw/scheduler.md` ("Events": ties go by the kind's priority,
//! line start before timer overflow, ARM9 timer 0-3 before ARM7 timer 0-3, never by scheduling
//! order; "Savestate checks": the queue is derived, a waiting DMA start is due at `now`),
//! `docs/hw/timers.md` ("Clock": one F/1 tick is 2 master cycles) and `docs/hw/dma.md`
//! ("Starting": VBlank at line 192, which begins at `192 * LINE_CYCLES`), never from running the
//! code. The programs are `b .` spins.

use crate::cart::test_image::{Image, words};
use crate::cpu::Bus;
use crate::io::DeviceId;
use crate::machine::*;
use crate::scheduler::{EventKind, LINE_CYCLES, run_round};

const B_SELF: u32 = 0xEAFF_FFFE;
const TM0CNT_L: u32 = 0x0400_0100;
const START: u16 = 0x80;
/// Reload `FFF0h`: 16 ticks of 2 master cycles to the first overflow.
const RELOAD_16_TICKS: u16 = 0xFFF0;
/// Reload `EF5Ch`: 4,260 ticks (`10000h - EF5Ch`), so an overflow 8,520 master cycles after the
/// start, exactly two lines (`LINE_CYCLES` is 4,260).
const RELOAD_TWO_LINES: u16 = 0xEF5C;

const SRC: u32 = 0x0220_0000;
const DST: u32 = 0x0230_0000;
const DMA0SAD: u32 = 0x0400_00B0;
const DMA0DAD: u32 = 0x0400_00B4;
const DMA0CNT: u32 = 0x0400_00B8;
/// Enable, word-sized, ARM9 VBlank start (bits 27-29 = 1), 4 units.
const VBLANK_COPY_4_WORDS: u32 = (1 << 31) | (1 << 26) | (1 << 27) | 4;

fn machine() -> Machine {
    let mut m = uncached_machine();
    m.cache_everything();
    m
}

/// As [`machine`], with the caches off: each ARM9 instruction takes many cycles, so the ARM9 runs past
/// an event before it stops for it.
fn uncached_machine() -> Machine {
    let mut image = Image::valid();
    image.arm9_code = words(&[B_SELF]);
    image.arm7_code = words(&[B_SELF]);
    let mut m = Machine::new();
    m.load_rom(image.build()).expect("synthetic image");
    m
}

fn step(m: &mut Machine, steps: u64) {
    (0..steps).for_each(|_| m.step_arm9());
}

/// Starts ARM9 timer `index` at F/1 with `reload`, at the current master time.
fn start_timer9(m: &mut Machine, index: u32, reload: u16) {
    m.bus9().write16(TM0CNT_L + 4 * index, reload);
    m.bus9().write16(TM0CNT_L + 4 * index + 2, START);
}

fn rounds(m: &mut Machine, count: u32) {
    (0..count).for_each(|_| run_round(m));
}

/// Whole rounds until the machine is at the start of `line` in frame 0.
fn run_until_line(m: &mut Machine, line: u16) {
    (0..200_000).for_each(|_| {
        if m.frame_count() != 0 || m.inspect().vcount() != line {
            run_round(m);
        }
    });
}

/// The pending events as `(time, kind)`, in firing order.
fn pending_pairs(m: &Machine) -> Vec<(u64, EventKind)> {
    m.inspect()
        .scheduler()
        .pending()
        .iter()
        .map(|event| (event.time, event.kind))
        .collect()
}

/// What a save, a load onto a fresh machine with the same ROM, and a shared continuation show.
#[derive(Debug, PartialEq, Eq)]
struct Resumed {
    /// The loaded machine's queue right after the load.
    loaded_pending: Vec<(u64, EventKind)>,
    /// The uninterrupted machine's queue at the save point.
    original_pending: Vec<(u64, EventKind)>,
    /// Whether the savestate bytes are equal after both ran `more`.
    bytes_equal_after: bool,
}

/// Saves `original`, loads it onto a fresh machine holding the same ROM, then runs `more` on the
/// loaded machine and on a clone of `original`.
fn resume(original: &Machine, more: impl Fn(&mut Machine)) -> Resumed {
    let mut loaded = Machine::new();
    loaded
        .load_rom(original.rom().to_vec())
        .expect("the ROM loaded before");
    loaded
        .load_state(&original.save_state())
        .expect("a state saved by the same build loads");
    let loaded_pending = pending_pairs(&loaded);
    let mut uninterrupted = original.clone();
    more(&mut loaded);
    more(&mut uninterrupted);
    Resumed {
        loaded_pending,
        original_pending: pending_pairs(original),
        bytes_equal_after: loaded.save_state() == uninterrupted.save_state(),
    }
}

fn timer9(index: u8) -> EventKind {
    EventKind::Slot {
        device: DeviceId::Timers,
        arm9: true,
        slot: index,
    }
}

// ------------------------------------------------- (a) two timers tied, set in reverse order

/// Timers 1 then 0 started at the same time with the same period, both overflowed once at 32
/// and rescheduled for 64; the clock is at 33.
fn two_timers_started_in_reverse() -> Machine {
    let mut m = machine();
    start_timer9(&mut m, 1, RELOAD_16_TICKS);
    start_timer9(&mut m, 0, RELOAD_16_TICKS);
    step(&mut m, 33);
    m
}

#[test]
fn given_two_tied_timers_started_in_reverse_index_order_when_saved_and_loaded_then_the_queue_is_in_index_order_and_equals_the_uninterrupted_one()
 {
    let r = resume(&two_timers_started_in_reverse(), |m| step(m, 200));
    let expected = vec![(64, timer9(0)), (64, timer9(1))];
    assert_eq!(
        (
            r.loaded_pending.iter().filter(|(t, _)| *t == 64).count(),
            r.loaded_pending[..2].to_vec(),
            r.original_pending[..2].to_vec(),
            r.bytes_equal_after
        ),
        (2, expected.clone(), expected, true)
    );
}

#[test]
fn given_two_timers_started_in_opposite_orders_at_the_same_time_when_saved_then_the_bytes_are_identical()
 {
    // The device state is the same and the queue is rebuilt, so the scheduling history cannot
    // show in the savestate (`scheduler.md`, "Savestate checks").
    let mut index_order = machine();
    start_timer9(&mut index_order, 0, RELOAD_16_TICKS);
    start_timer9(&mut index_order, 1, RELOAD_16_TICKS);
    let mut reverse_order = machine();
    start_timer9(&mut reverse_order, 1, RELOAD_16_TICKS);
    start_timer9(&mut reverse_order, 0, RELOAD_16_TICKS);
    assert!(index_order.save_state() == reverse_order.save_state());
}

// ------------------------------------------- (b) a timer and the line start due at one time

/// Timer 0 started at time 0 overflows at 8,520, the same time as the second line start after
/// it, which is queued later (at 4,260) than the timer's event; the clock is at 8,519.
fn timer_tied_with_a_line_start() -> Machine {
    let mut m = machine();
    start_timer9(&mut m, 0, RELOAD_TWO_LINES);
    step(&mut m, 2 * LINE_CYCLES - 1);
    m
}

#[test]
fn given_a_timer_and_a_line_start_due_at_the_same_time_when_saved_and_loaded_then_the_line_start_is_first_and_the_queue_equals_the_uninterrupted_one()
 {
    let r = resume(&timer_tied_with_a_line_start(), |m| step(m, 5000));
    let at_tie = |pending: &[(u64, EventKind)]| {
        pending
            .iter()
            .filter(|(time, _)| *time == 2 * LINE_CYCLES)
            .map(|&(_, kind)| kind)
            .collect::<Vec<_>>()
    };
    let expected = vec![EventKind::Line(LineEvent::Start), timer9(0)];
    assert_eq!(
        (
            at_tie(&r.loaded_pending),
            at_tie(&r.original_pending),
            r.bytes_equal_after
        ),
        (expected.clone(), expected, true)
    );
}

// ------------------------------------------- (c) a handler-scheduled DMA start waiting at now

/// An ARM9 VBlank channel after line 192 began: the line start's handler queued the transfer's
/// start, due at the line start, which is `now`, and it has not run yet.
fn dma_start_waiting_at_now() -> Machine {
    let mut m = machine();
    (0..4).for_each(|i| m.bus9().write32(SRC + 4 * i, i + 1));
    m.bus9().write32(DMA0SAD, SRC);
    m.bus9().write32(DMA0DAD, DST);
    m.bus9().write32(DMA0CNT, VBLANK_COPY_4_WORDS);
    run_until_line(&mut m, 192);
    m
}

#[test]
fn given_a_vblank_dma_start_queued_by_the_line_handler_when_saved_and_loaded_then_the_start_is_due_at_now_and_the_run_equals_the_uninterrupted_one()
 {
    let original = dma_start_waiting_at_now();
    let now = 192 * LINE_CYCLES;
    let r = resume(&original, |m| rounds(m, 3));
    let dma_start = EventKind::Slot {
        device: DeviceId::Dma,
        arm9: true,
        slot: 0,
    };
    let is_dma = |pending: &[(u64, EventKind)]| {
        pending
            .iter()
            .filter(|(_, kind)| *kind == dma_start)
            .map(|&(time, _)| time)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (
            original.inspect().scheduler().now(),
            is_dma(&r.loaded_pending),
            is_dma(&r.original_pending),
            r.bytes_equal_after
        ),
        (now, vec![now], vec![now], true)
    );
}

#[test]
fn given_a_vblank_dma_start_waiting_at_now_when_loaded_and_a_round_runs_then_the_words_are_copied()
{
    // The rebuilt start must actually fire: the copy is the observable (`dma.md`, "Starting").
    let original = dma_start_waiting_at_now();
    let mut loaded = machine();
    loaded.load_state(&original.save_state()).expect("loads");
    run_round(&mut loaded);
    let copied: Vec<u32> = (0..4)
        .map(|i| loaded.inspect().arm9_peek32(DST + 4 * i))
        .collect();
    assert_eq!(copied, vec![1, 2, 3, 4]);
}

// ------------------------------------------------- (d) an ARM7 timer started while it lagged

/// An ARM7 write at master time 20 while the clock is at 33 starts the timer from 20, so its
/// overflow lies at 52, after `now`, and is queued there (`timers.md`, "Model").
fn arm7_timer_started_while_lagging() -> Machine {
    let mut m = machine();
    step(&mut m, 33);
    m.bus7(20).write16(TM0CNT_L, RELOAD_16_TICKS);
    m.bus7(20).write16(TM0CNT_L + 2, START);
    m
}

#[test]
fn given_an_arm7_timer_started_while_lagging_when_saved_and_loaded_then_the_queue_and_the_continuation_equal_the_uninterrupted_ones()
 {
    let m = arm7_timer_started_while_lagging();
    let resumed = resume(&m, |m| step(m, 200));
    assert_eq!(
        (
            resumed.loaded_pending == resumed.original_pending,
            resumed.bytes_equal_after
        ),
        (true, true)
    );
}

// ------------------------------------------- (e) a DMA unit that enables a chained immediate DMA

const DMA1SAD: u32 = 0x0400_00BC;
const DMA1DAD: u32 = 0x0400_00C0;
const DMA1CNT: u32 = 0x0400_00C4;
/// Enable, word-sized, Immediate start (bits 27-29 = 0), 1 unit.
const IMMEDIATE_COPY_1_WORD: u32 = (1 << 31) | (1 << 26) | 1;

/// Channel 0's one unit copies a control word into DMA1CNT, which enables channel 1 (Immediate).
/// The clock is at the round boundary right after channel 0 ran, with channel 1's start queued
/// and not yet fired (`dma.md`, "Starting": Immediate starts when the enable write retires).
fn dma_unit_that_chains_an_immediate_channel() -> Machine {
    let mut m = machine();
    m.bus9().write32(SRC, IMMEDIATE_COPY_1_WORD);
    m.bus9().write32(DMA1SAD, SRC);
    m.bus9().write32(DMA1DAD, DST);
    m.bus9().write32(DMA0SAD, SRC);
    m.bus9().write32(DMA0DAD, DMA1CNT);
    m.bus9().write32(DMA0CNT, IMMEDIATE_COPY_1_WORD);
    run_round(&mut m);
    m
}

#[test]
fn given_an_arm9_dma_unit_that_enables_an_immediate_channel_when_saved_and_loaded_then_the_run_matches_an_uninterrupted_one()
 {
    let original = dma_unit_that_chains_an_immediate_channel();
    let chained_start = EventKind::Slot {
        device: DeviceId::Dma,
        arm9: true,
        slot: 1,
    };
    let resumed = resume(&original, |m| rounds(m, 3));
    assert_eq!(
        (
            resumed
                .original_pending
                .iter()
                .any(|&(_, kind)| kind == chained_start),
            resumed.loaded_pending,
            resumed.bytes_equal_after
        ),
        (true, resumed.original_pending, true)
    );
}

// ------------------------------------- a stop in a round whose ARM9 ran past an event (#321)

/// Runs `m` one instruction at a time for `stops` stops and, at each stop with an event before `now`
/// that has not fired, saves and loads it. Returns how many such stops there were and the ones after
/// which the loaded machine does not have the same queue.
fn stops_a_load_changes(m: &mut Machine, stops: u32) -> (u32, Vec<String>) {
    let one = StopSet::frame_end().with_instruction_limit(1);
    let mut late = 0;
    let mut changed = Vec::new();
    for _ in 0..stops {
        m.run_until(crate::Input::new(), &one);
        let now = m.scheduler.now();
        let queue = pending_pairs(m);
        if m.round.is_none() || queue.first().is_none_or(|&(time, _)| time >= now) {
            continue;
        }
        late += 1;
        let mut loaded = Machine::new();
        loaded.load_rom(m.rom().to_vec()).expect("same image");
        let result = loaded.load_state(&m.save_state());
        if result.is_err() || pending_pairs(&loaded) != queue {
            changed.push(format!("{:?} at {now}: {result:?}", queue[0]));
        }
    }
    (late, changed)
}

#[test]
fn given_an_uncached_arm9_past_an_event_when_saved_mid_round_and_loaded_then_the_event_is_still_queued()
 {
    let mut m = uncached_machine();
    let (late, changed) = stops_a_load_changes(&mut m, 1500);
    assert_eq!((late > 0, changed), (true, Vec::<String>::new()));
}

#[test]
fn given_an_uncached_arm9_past_an_event_when_resumed_from_a_save_then_the_frame_equals_an_uninterrupted_one()
 {
    let mut m = uncached_machine();
    let mut resumed = resume_at_the_first_late_event(&mut m);
    let both = [&mut m, &mut resumed].map(|machine| {
        machine.run_frame(crate::Input::new());
        (machine.audio().len(), machine.save_state())
    });
    assert!(both[0] == both[1]);
}

/// Runs `m` one instruction at a time to the first stop with a late event, and returns a machine that
/// loaded its state there.
fn resume_at_the_first_late_event(m: &mut Machine) -> Machine {
    let one = StopSet::frame_end().with_instruction_limit(1);
    let is_late = |m: &Machine| {
        m.round.is_some()
            && pending_pairs(m)
                .first()
                .is_some_and(|e| e.0 < m.scheduler.now())
    };
    while !is_late(m) {
        m.run_until(crate::Input::new(), &one);
    }
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    loaded
        .load_state(&m.save_state())
        .expect("a mid-round state loads");
    // The audio of the frame is output, not state: take what the first machine has so far.
    loaded.audio = m.audio.clone();
    loaded
}

#[test]
fn given_a_dma_that_ended_just_before_a_stop_when_saved_mid_round_and_loaded_then_its_end_keeps_its_time()
 {
    // Immediate copies of 1 to 39 words, each stopped as an ARM9 instruction of 5 cycles leaves it.
    let failures: Vec<String> = (1..40).filter_map(dma_end_a_load_moves).collect();
    assert_eq!(failures, Vec::<String>::new());
}

/// Stops the machine in a round whose ARM9 ran past the end of a DMA of `words` words and loads its
/// state; what differs, if the queue is not the same.
fn dma_end_a_load_moves(words: u32) -> Option<String> {
    let mut m = machine();
    m.bus9().write32(0x0400_00B0, 0x0220_0000);
    m.bus9().write32(0x0400_00B4, 0x0230_0000);
    m.bus9().write32(0x0400_00B8, 1 << 31 | 1 << 26 | words);
    rounds(&mut m, 1);
    let ends = m.inspect().dma9().ends(0);
    // As an instruction of 5 cycles leaves it: the ARM9 is past the end, the round not over.
    let now = m.scheduler.now();
    m.scheduler.advance(ends + 5 - now);
    m.arm7_clock = ends;
    m.round = Some(crate::scheduler::Round {
        target: ends,
        stop: Some(ends + 5),
    });
    let queued = |m: &Machine| {
        pending_pairs(m)
            .into_iter()
            .find(|(_, kind)| matches!(kind, EventKind::Slot { device, .. } if *device == crate::io::DeviceId::Dma))
            .map(|(time, _)| time)
    };
    let want = queued(&m);
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    let result = loaded.load_state(&m.save_state());
    let got = queued(&loaded).filter(|_| result.is_ok());
    (got != want || want != Some(ends)).then(|| format!("{words}: {want:?} {got:?}"))
}
