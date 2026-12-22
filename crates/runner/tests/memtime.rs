// SPDX-License-Identifier: Apache-2.0
//! How long the ARM7's accesses take, observed through our own `memtime` test ROM
//! (`testroms/memtime/`): timer 1's counts, in bus cycles, around 64 instructions of one kind.
//! Every count includes the same start and read of the timer, so the tests compare differences. The
//! expected ones come from `docs/hw/memory-timing.md`, "ARM7", never from running the ROM. The note
//! says what a DS Lite gave for loops of the same kind.

use ninge_core::Machine;
use ninge_runner::golden::{assert_deterministic, assert_savestate_round_trip};
use ninge_runner::{load_rom_file, testrom_path};

const RECORD: u32 = 0x0200_5000;
const SENTINEL_SLOT: u32 = 8;

fn boot() -> Machine {
    let rom = load_rom_file(&testrom_path("memtime")).expect("memtime ROM is built");
    let mut machine = Machine::new();
    machine
        .load_rom(rom)
        .expect("memtime ROM has a valid header");
    (0..2).for_each(|_| machine.run_frame(ninge_core::Input::new()));
    machine
}

fn slot(machine: &Machine, slot: u32) -> u32 {
    machine.inspect().arm9_peek32(RECORD + slot * 4)
}

/// The count in slot `more` less the one in slot `less`.
fn difference(more: u32, less: u32) -> u32 {
    let machine = boot();
    slot(&machine, more).wrapping_sub(slot(&machine, less))
}

#[test]
fn given_the_memtime_rom_when_two_frames_run_then_it_wrote_its_sentinel() {
    assert_eq!(slot(&boot(), SENTINEL_SLOT), 0x600D_F00D);
}

#[test]
fn given_64_ldms_from_main_ram_when_each_loads_8_words_more_then_they_take_1024_cycles_more() {
    assert_eq!(difference(1, 0), 64 * 8 * 2);
}

#[test]
fn given_64_ldms_from_vram_when_each_loads_8_words_more_then_they_take_1024_cycles_more() {
    assert_eq!(difference(3, 2), 64 * 8 * 2);
}

#[test]
fn given_64_ldrs_when_they_read_main_ram_instead_of_wram_then_they_take_384_cycles_more() {
    assert_eq!(difference(4, 5), 64 * (7 - 1));
}

#[test]
fn given_code_in_main_ram_when_64_more_instructions_run_then_they_take_142_cycles_more() {
    // 64 following fetches, and a first one instead of two of them: one every 32 words.
    assert_eq!(difference(7, 6), 64 * 2 + 2 * (9 - 2));
}

#[test]
fn given_the_memtime_rom_when_run_twice_then_the_final_savestate_bytes_match() {
    assert_deterministic("memtime", 2);
}

#[test]
fn given_the_memtime_rom_when_resumed_after_1_frame_then_it_matches_an_uninterrupted_run() {
    assert_savestate_round_trip("memtime", 1, 1);
}
