// SPDX-License-Identifier: Apache-2.0
//! The CPUs' access times. Expected values come from `docs/hw/memory-timing.md` ("ARM7", in bus
//! cycles; `spent` is in master cycles, two for each.

use super::*;
use crate::bus::bench::Bench;
use crate::bus::{Arm7View, TcmConfig};
use crate::cpu::{Bus, Cpu};

const MAIN: u32 = 0x0200_0000;
const WRAM: u32 = 0x0380_0000;
const VRAM: u32 = 0x0600_0000;
const IO: u32 = 0x0400_0000;
const WIFI: u32 = 0x0480_0000;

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
    let mut cost = |access: fn(&mut Arm7View<'_>)| {
        view.begin_step(0, 0);
        view.branch();
        access(&mut view);
        view.timing().spent() / 2
    };
    [
        cost(|view| _ = view.fetch16(MAIN)),
        cost(|view| _ = view.fetch32(MAIN)),
        cost(|view| _ = view.read8(MAIN)),
        cost(|view| _ = view.read16(MAIN)),
        cost(|view| _ = view.read32(MAIN)),
        cost(|view| view.write8(MAIN, 0)),
        cost(|view| view.write16(MAIN, 0)),
        cost(|view| view.write32(MAIN, 0)),
    ]
}

#[test]
fn given_the_arm7_view_when_each_kind_of_access_reaches_main_ram_then_each_is_charged() {
    assert_eq!(costs_through_the_view(), [8, 9, 6, 6, 7, 6, 6, 7]);
}

/// Bus cycles of accesses of (address, size) to the wireless block in one instruction, with
/// WIFIWAITCNT `wait`.
fn wireless_cycles_of(wait: u8, accesses: &[(u32, u32)]) -> u64 {
    let mut timing = Arm7Timing::default();
    timing.begin();
    accesses
        .iter()
        .for_each(|&(addr, size)| timing.wireless_data(addr, size, wait));
    timing.spent() / 2
}

#[test]
fn given_each_wait_setting_when_the_wireless_block_is_read_then_the_cycles_are_the_notes() {
    let window_0 = [0, 1, 2, 3].map(|wait| wireless_cycles_of(wait, &[(WIFI, 2)]));
    let window_1 = [0, 1, 2, 3].map(|wait| wireless_cycles_of(wait << 3, &[(WIFI + 0x8000, 2)]));
    // A word is a first and a following access: window 0 with bit 2, window 1 with bit 5.
    let words = [
        (0, WIFI),
        (4, WIFI),
        (0, WIFI + 0x8000),
        (0x20, WIFI + 0x8000),
    ]
    .map(|(wait, addr)| wireless_cycles_of(wait, &[(addr, 4)]));
    assert_eq!(
        (window_0, window_1, words),
        ([10, 8, 6, 18], [10, 8, 6, 18], [16, 14, 20, 14])
    );
}

#[test]
fn given_a_block_transfer_when_it_reads_the_wireless_block_then_only_its_first_access_is_first() {
    assert_eq!(
        wireless_cycles_of(0x30, &[(WIFI, 4), (WIFI + 4, 4)]),
        10 + 3 * 6
    );
}

#[test]
fn given_the_slowest_waits_when_16_words_move_then_they_are_within_the_bound_of_a_savestate() {
    let words: Vec<_> = (0..16).map(|word| (WIFI + 0x8000 + word * 4, 4)).collect();
    // The two fetches at a new R15 and the instruction's own come from main RAM, 9 each.
    let cycles = wireless_cycles_of(0x18, &words) + 27;
    assert_eq!(
        (cycles, cycles * 2 < MAX_ARM7_STEP),
        (18 + 31 * 10 + 27, true)
    );
}

#[test]
fn given_the_arm7_view_when_it_reads_the_wireless_block_then_wifiwaitcnt_sets_the_time() {
    let mut bench = Bench::new();
    let mut view = bench.arm7(0);
    view.write16(IO + 0x304, 0b11);
    let mut cost = |wait: u16| {
        view.write16(IO + 0x206, wait);
        view.begin_step(0, 0);
        view.read16(WIFI);
        view.timing().spent() / 2
    };
    assert_eq!([cost(0), cost(3)], [10, 18]);
}

// ------------------------------------------------------------------------------- the ARM9

/// CP15 with both caches and the protection unit on and region 1, main RAM's 4 MiB, cached for
/// opcodes and data and buffered; region 0 is all 4 GiB and is not.
fn cached_main_ram() -> Cpu<true> {
    let mut cpu = Cpu::new();
    cpu.write_cp15(6, 0, 0, 0x3F);
    cpu.write_cp15(6, 1, 0, MAIN | 0x2B);
    cpu.write_cp15(2, 0, 0, 2);
    cpu.write_cp15(2, 0, 1, 2);
    cpu.write_cp15(3, 0, 0, 2);
    cpu.write_cp15(1, 0, 0, 1 << 12 | 1 << 2 | 1);
    cpu
}

/// Whether an opcode, a read and a write at `addr` are served without the bus.
fn served(cpu: &Cpu<true>, addr: u32) -> [bool; 3] {
    let served = CacheMap::from_cp15(cpu.cp15()).served(addr);
    [CODE, READ, WRITE].map(|bit| served & bit != 0)
}

#[test]
fn given_a_cached_region_when_its_edges_are_looked_up_then_only_the_inside_is_served() {
    let cpu = cached_main_ram();
    let seen = [MAIN - 1, MAIN, MAIN + 0x3F_FFFF, MAIN + 0x40_0000, IO].map(|at| served(&cpu, at));
    let (no, yes) = ([false; 3], [true; 3]);
    assert_eq!(seen, [no, yes, yes, no, no]);
}

#[test]
fn given_an_uncached_region_over_a_cached_one_when_looked_up_then_the_higher_region_decides() {
    let mut cpu = cached_main_ram();
    // Region 2: 4 KiB at 02001000h.
    cpu.write_cp15(6, 2, 0, (MAIN + 0x1000) | 0x17);
    let seen = [MAIN + 0xFFF, MAIN + 0x1000, MAIN + 0x2000].map(|at| served(&cpu, at)[0]);
    assert_eq!(seen, [true, false, true]);
}

#[test]
fn given_each_enable_bit_off_when_main_ram_is_looked_up_then_only_what_it_gates_goes_to_the_bus() {
    let served_with = |control: u32| {
        let mut cpu = cached_main_ram();
        cpu.write_cp15(1, 0, 0, control);
        served(&cpu, MAIN)
    };
    let seen = [1 << 12 | 1 << 2, 1 << 2 | 1, 1 << 12 | 1].map(served_with);
    assert_eq!(
        seen,
        [
            [false, false, false],
            [false, true, true],
            [true, false, true]
        ]
    );
}

#[test]
fn given_the_bios_region_when_it_is_cached_then_its_opcodes_are_served() {
    let mut cpu = cached_main_ram();
    // Region 3: 32 KiB at FFFF0000h.
    cpu.write_cp15(6, 3, 0, 0xFFFF_0000 | 0x1D);
    cpu.write_cp15(2, 0, 1, 1 << 3);
    let seen = [0xFFFF_0000, 0xFFFF_7FFF, 0xFFFF_8000, 0x8000_0000].map(|at| served(&cpu, at)[0]);
    assert_eq!(seen, [true, true, false, false]);
}

/// Master cycles of an ARM9 instruction that makes `accesses`, through a bus view that follows `cpu`'s
/// CP15; the data accesses are reads.
fn arm9_cycles(cpu: &Cpu<true>, accesses: &[Access]) -> u64 {
    let mut bench = Bench::new();
    let mut view = bench.arm9(TcmConfig::NONE);
    view.follow_cp15(cpu.cp15());
    accesses.iter().for_each(|access| match *access {
        Fetch(addr, 2) => _ = view.fetch16(addr),
        Fetch(addr, _) => _ = view.fetch32(addr),
        Data(addr, 1) => _ = view.read8(addr),
        Data(addr, 2) => _ = view.read16(addr),
        Data(addr, _) => _ = view.read32(addr),
        Branch => view.branch(),
    });
    view.spent()
}

/// As [`wrong_cycles`], for the ARM9.
fn wrong_arm9_cycles(cpu: &Cpu<true>, cases: &[(&[Access], u64)]) -> Vec<(String, u64, u64)> {
    cases
        .iter()
        .map(|(accesses, want)| (format!("{accesses:x?}"), arm9_cycles(cpu, accesses), *want))
        .filter(|(_, got, want)| got != want)
        .collect()
}

#[test]
fn given_no_cache_when_the_arm9_accesses_each_memory_then_the_cycles_are_the_notes() {
    let wrong = wrong_arm9_cycles(
        &Cpu::new(),
        &[
            (&[Fetch(MAIN, 4)], 18),
            (&[Fetch(MAIN, 4), Fetch(MAIN + 4, 4)], 36),
            (&[Fetch(MAIN, 2)], 9),
            (&[Fetch(VRAM, 4)], 10),
            (&[Fetch(WRAM, 4)], 8),
            (&[Data(MAIN, 4), Data(MAIN + 4, 4)], 20 + 4),
            (&[Data(MAIN, 2), Data(MAIN + 2, 2)], 18 + 2),
            (&[Data(VRAM, 4), Data(VRAM + 4, 4)], 10 + 4),
            (&[Data(VRAM, 2)], 8),
            (&[Data(IO, 4), Data(IO + 4, 4)], 8 + 2),
            (&[Data(IO, 1)], 8),
        ],
    );
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_main_ram_cached_when_the_arm9_accesses_it_then_opcodes_are_free_and_data_takes_a_cycle() {
    let wrong = wrong_arm9_cycles(
        &cached_main_ram(),
        &[
            (&[Fetch(MAIN, 4)], 0),
            (&[Fetch(MAIN, 4), Data(MAIN + 0x100, 4)], 1),
            (&[Data(MAIN, 4), Data(MAIN + 4, 4)], 2),
            (&[Fetch(MAIN, 4), Data(IO, 4)], 8),
        ],
    );
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_the_longest_arm9_instruction_when_it_has_run_then_it_is_within_the_bound() {
    let mut accesses = vec![Fetch(MAIN, 4)];
    accesses.extend((0..16).map(|word| Data(MAIN + 0x1000 + word * 4, 4)));
    accesses.extend([Fetch(MAIN, 4), Fetch(MAIN + 4, 4)]);
    let cycles = arm9_cycles(&Cpu::new(), &accesses);
    assert_eq!((cycles, cycles < MAX_ARM9_STEP), (3 * 18 + 20 + 60, true));
}

/// A CPU with a DTCM of 16 KiB at 0B000000h and an ITCM of `512 << size` bytes at 0.
fn with_tcms(size: u32) -> Cpu<true> {
    let mut cpu = Cpu::new();
    cpu.write_cp15(9, 1, 0, 0x0B00_0000 | 5 << 1);
    cpu.write_cp15(9, 1, 1, size << 1);
    cpu.write_cp15(1, 0, 0, 1 << 16 | 1 << 18);
    cpu
}

#[test]
fn given_the_tcms_when_the_arm9_accesses_them_then_opcodes_are_free_and_data_takes_a_cycle() {
    let wrong = wrong_arm9_cycles(
        &with_tcms(6),
        &[
            (&[Fetch(0, 4), Fetch(4, 4)], 0),
            (&[Fetch(0, 4), Data(0x0B00_0000, 4)], 1),
            (&[Data(0x100, 4), Data(0x104, 4)], 2),
            (&[Fetch(0, 4), Data(0x0B00_4000, 4)], 8),
        ],
    );
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_an_itcm_smaller_than_a_page_when_code_leaves_it_then_the_opcode_goes_to_the_bus() {
    // 512 bytes: the rest of the page is not the ITCM's.
    let cycles = arm9_cycles(&with_tcms(0), &[Fetch(0x1FC, 4), Fetch(0x200, 4)]);
    assert_eq!(cycles, 8);
}

// -------------------------------------------------------------------------------- DMA

/// Every ARM9 word (`true`) or halfword transfer whose bus cycles differ from the expected number.
fn wrong_dma_cycles(cases: &[(bool, u32, u32, u32, u64)]) -> Vec<(u32, u32, u32, u64, u64)> {
    cases
        .iter()
        .map(|&(word, from, to, count, want)| {
            let got = dma_cycles(true, from, to, count, word) / 2;
            (from, to, count, got, want)
        })
        .filter(|(.., got, want)| got != want)
        .collect()
}

#[test]
fn given_each_pair_of_memories_when_an_arm9_dma_moves_units_then_the_cycles_are_the_notes() {
    // `dma.md`, "How long a transfer takes": 2 cycles, and the reads and the writes.
    let wrong = wrong_dma_cycles(&[
        (true, MAIN, MAIN, 32_768, 2 + 32_768 * 18),
        (false, MAIN, MAIN, 4, 2 + 4 * 16),
        (true, MAIN, WRAM, 4, 2 + (9 + 3 * 2) + (4 + 3)),
        (true, MAIN, VRAM, 4, 2 + (9 + 3 * 2) + (5 + 3 * 2)),
        (false, IO, 0x0500_0000, 4, 2 + (4 + 3) + (4 + 3)),
        (true, WRAM, 0x0500_0000, 1, 2 + 4 + 5),
    ]);
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_an_arm7_dma_when_it_moves_words_then_no_first_access_waits_3_cycles_more() {
    let cycles = dma_cycles(false, WRAM, VRAM, 4, true) / 2;
    assert_eq!(cycles, 2 + 4 + 4 * 2);
}
