// SPDX-License-Identifier: Apache-2.0
//! The ARM7's access times. Expected values come from `docs/hw/memory-timing.md` ("ARM7"), in bus
//! cycles; `spent` is in master cycles, two for each.

use super::*;
use crate::bus::Arm7View;
use crate::bus::bench::Bench;
use crate::cpu::Bus;

const MAIN: u32 = 0x0200_0000;
const WRAM: u32 = 0x0380_0000;
const VRAM: u32 = 0x0600_0000;
const IO: u32 = 0x0400_0000;

/// One access: an opcode fetch or a data access of `size` bytes at `addr`.
#[derive(Clone, Copy, Debug)]
enum Access {
    Fetch(u32, u32),
    Data(u32, u32),
    Branch,
}
use Access::{Branch, Data, Fetch};

/// Bus cycles of an instruction that makes `accesses`, after one that made `before`.
fn cycles_after(before: &[Access], accesses: &[Access]) -> u64 {
    let mut timing = Arm7Timing::default();
    let run = |timing: &mut Arm7Timing, accesses: &[Access]| {
        timing.begin();
        accesses.iter().for_each(|access| match *access {
            Fetch(addr, size) => timing.fetch(addr, size),
            Data(addr, size) => timing.data(addr, size),
            Branch => timing.branch(),
        });
    };
    run(&mut timing, before);
    run(&mut timing, accesses);
    timing.spent() / 2
}

/// Every case whose cycles differ from the expected number: the accesses, what they took, and what
/// they should.
fn wrong_cycles(cases: &[(&[Access], u64)]) -> Vec<(String, u64, u64)> {
    cases
        .iter()
        .map(|(accesses, want)| (format!("{accesses:x?}"), cycles_after(&[], accesses), *want))
        .filter(|(_, got, want)| got != want)
        .collect()
}

#[test]
fn given_each_memory_when_the_arm7_fetches_then_the_cycles_are_the_notes() {
    let wrong = wrong_cycles(&[
        (&[Fetch(MAIN, 4)], 9),
        (&[Fetch(MAIN, 2)], 8),
        (&[Fetch(MAIN, 4), Fetch(MAIN + 4, 4)], 9 + 2),
        (&[Fetch(MAIN, 2), Fetch(MAIN + 2, 2)], 8 + 1),
        (&[Fetch(VRAM, 4)], 2),
        (&[Fetch(VRAM, 2)], 1),
        (&[Fetch(WRAM, 4), Fetch(WRAM + 4, 4)], 2),
        (&[Fetch(0, 4)], 1),
    ]);
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_each_memory_when_the_arm7_accesses_data_then_the_cycles_are_the_notes() {
    let wrong = wrong_cycles(&[
        (&[Data(MAIN, 4)], 7),
        (&[Data(MAIN, 2)], 6),
        (&[Data(MAIN, 1)], 6),
        (&[Data(MAIN, 4), Data(MAIN + 4, 4)], 7 + 2),
        (&[Data(VRAM, 4), Data(VRAM + 4, 4)], 2 + 2),
        (&[Data(VRAM, 2)], 1),
        (&[Data(WRAM, 4)], 1),
        (&[Data(IO, 4)], 1),
    ]);
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_a_misaligned_word_when_the_next_word_follows_then_it_is_sequential() {
    let cycles = cycles_after(&[], &[Data(MAIN + 2, 4), Data(MAIN + 4, 4)]);
    assert_eq!(cycles, 7 + 2);
}

#[test]
fn given_a_word_that_skips_one_when_it_is_read_then_it_is_not_sequential() {
    let cycles = cycles_after(&[], &[Data(MAIN, 4), Data(MAIN + 8, 4)]);
    assert_eq!(cycles, 7 + 7);
}

#[test]
fn given_a_fetch_from_main_ram_when_the_next_instruction_fetches_on_then_it_is_sequential() {
    let cycles = cycles_after(&[Fetch(MAIN, 4)], &[Fetch(MAIN + 4, 4)]);
    assert_eq!(cycles, 2);
}

#[test]
fn given_a_data_access_when_the_next_opcode_is_fetched_then_the_fetch_starts_anew() {
    let before = [Fetch(MAIN, 4), Data(WRAM, 4)];
    assert_eq!(cycles_after(&before, &[Fetch(MAIN + 4, 4)]), 9);
}

#[test]
fn given_a_data_access_when_the_next_instruction_accesses_the_following_word_then_it_starts_anew() {
    assert_eq!(cycles_after(&[Data(MAIN, 4)], &[Data(MAIN + 4, 4)]), 7);
}

#[test]
fn given_fetches_across_a_128_byte_line_of_main_ram_when_they_run_then_the_line_starts_anew() {
    let cycles = cycles_after(&[Fetch(MAIN + 0x7C, 4)], &[Fetch(MAIN + 0x80, 4)]);
    assert_eq!(cycles, 9);
}

#[test]
fn given_the_longest_instruction_when_it_has_run_then_it_is_within_the_bound_of_a_savestate() {
    // LDM of all 16 registers from main RAM, run in main RAM: one fetch, 16 words, two fetches at
    // the new R15.
    let mut accesses = vec![Fetch(MAIN, 4)];
    accesses.extend((0..16).map(|word| Data(MAIN + 0x1000 + word * 4, 4)));
    accesses.extend([Fetch(MAIN + 0x7C, 4), Fetch(MAIN + 0x80, 4)]);
    let cycles = cycles_after(&[], &accesses);
    assert_eq!(
        (cycles, cycles * 2 < MAX_ARM7_STEP),
        (9 + 7 + 30 + 18, true)
    );
}

#[test]
fn given_a_branch_to_the_next_opcode_when_it_refills_then_the_first_fetch_starts_anew() {
    let taken = [Branch, Fetch(MAIN + 4, 4), Fetch(MAIN + 8, 4)];
    assert_eq!(cycles_after(&[Fetch(MAIN, 4)], &taken), 9 + 2);
}

/// What each kind of access costs through the ARM7's bus view, in bus cycles, all in main RAM: the
/// two fetches, then the reads and the writes of a byte, a halfword and a word.
fn costs_through_the_view() -> [u64; 8] {
    let mut bench = Bench::new();
    let mut view = bench.arm7(0);
    let mut cost = |access: &dyn Fn(&mut Arm7View<'_>)| {
        view.begin_step(0, 0);
        view.branch();
        access(&mut view);
        view.timing().spent() / 2
    };
    [
        cost(&|view| _ = view.fetch16(MAIN)),
        cost(&|view| _ = view.fetch32(MAIN)),
        cost(&|view| _ = view.read8(MAIN)),
        cost(&|view| _ = view.read16(MAIN)),
        cost(&|view| _ = view.read32(MAIN)),
        cost(&|view| view.write8(MAIN, 0)),
        cost(&|view| view.write16(MAIN, 0)),
        cost(&|view| view.write32(MAIN, 0)),
    ]
}

#[test]
fn given_the_arm7_view_when_each_kind_of_access_reaches_main_ram_then_each_is_charged() {
    assert_eq!(costs_through_the_view(), [8, 9, 6, 6, 7, 6, 6, 7]);
}
