// SPDX-License-Identifier: Apache-2.0
//! Halt and the wait SWIs through `Machine`: the ARM9's CP15 wait-for-interrupt, the ARM7's
//! HALTCNT, SWI Halt, WaitByLoop, IntrWait and VBlankIntrWait. Expected values come from
//! `docs/hw/hle-swi.md` ("Halt, and what wakes a CPU", "The wait SWIs"), `docs/hw/cp15.md` ("C7"),
//! `docs/hw/interrupts.md` ("HALTCNT", "Halt") and `docs/hw/scheduler.md` ("Interleaving"),
//! never from running the code.
//!
//! The programs are hand-assembled; the comments name each word. The ARM9 runs with the high
//! vectors (the BIOS), a DTCM at 0x027C0000 for the handler pointer and the IRQ check flags, and
//! its IRQ stack at `SP_IRQ9`; the ARM7 uses its fixed addresses.

use super::bios::{
    BX_LR, DTCM_BASE, ENTRY9, HANDLER, HANDLER7, IE, SP_IRQ9, SYSTEM_FLAGS, SYSTEM_I_CLEAR, TIMER0,
    arm_swi, arm7_running, arm9_running, machine_with, request_timer0_on_arm9, step7, step9,
};
use crate::cpu::{Bank, Bus};
use crate::io::irq::Requests;
use crate::machine::*;
use crate::scheduler::{SLICE, run_round};

/// `mcr p15, 0, r0, c7, c0, 4` and `mcr p15, 0, r0, c7, c8, 2`: the two wait-for-interrupt forms.
const WFI_C0_4: u32 = 0xEE07_0F90;
const WFI_C8_2: u32 = 0xEE07_0F58;
/// `mcr p15, 0, r0, c7, c5, 0`: invalidate the instruction cache, which halts nothing.
const INVALIDATE_ICACHE: u32 = 0xEE07_0F15;
/// `mov r1, #0x66` and `b .`.
const MOV_R1: u32 = 0xE3A0_1066;
const SPIN: u32 = 0xEAFF_FFFE;
/// `mov r2, #0x66`: the marker the ARM7 HALTCNT programs run after the halt.
const MOV_R2: u32 = 0xE3A0_2066;
/// `mov r6, #0x99`, run when a wait returns.
const MOV_R6: u32 = 0xE3A0_6099;

/// The IRQ check flags: the ARM9's at DTCM + 3FF8h, the ARM7's at 0380FFF8h.
const FLAGS9: u32 = DTCM_BASE + 0x3FF8;
const FLAGS7: u32 = 0x0380_FFF8;
const VBLANK: u32 = 1;

// ----------------------------------------------------------------------- CP15 wait-for-interrupt

#[test]
fn given_an_arm9_wfi_at_c7_c0_4_when_executed_then_the_arm9_is_halted() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    step9(&mut m, 1);
    assert!(m.inspect().arm9().halted());
}

#[test]
fn given_an_arm9_wfi_at_c7_c8_2_when_executed_then_the_arm9_is_halted() {
    let mut m = arm9_running(&[WFI_C8_2, MOV_R1, SPIN]);
    step9(&mut m, 1);
    assert!(m.inspect().arm9().halted());
}

#[test]
fn given_a_cache_command_in_c7_when_executed_then_the_arm9_is_not_halted() {
    let mut m = arm9_running(&[INVALIDATE_ICACHE, MOV_R1, SPIN]);
    step9(&mut m, 1);
    assert!(!m.inspect().arm9().halted());
}

#[test]
fn given_a_halted_arm9_with_nothing_pending_when_a_round_runs_then_no_instruction_runs() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    step9(&mut m, 1);
    run_round(&mut m);
    assert_eq!(
        (
            m.inspect().arm9().regs().get(1),
            m.inspect().arm9().halted()
        ),
        (0, true)
    );
}

#[test]
fn given_a_halted_arm9_when_a_round_runs_then_its_clock_skips_to_the_round_target() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    step9(&mut m, 1);
    let started = m.inspect().scheduler().now();
    run_round(&mut m);
    // The round's target is one slice (64 master cycles) ahead: no event is nearer.
    assert_eq!(m.inspect().scheduler().now() - started, 64);
}

/// The master clock after each of `rounds` rounds.
fn clocks_after_rounds(m: &mut Machine, rounds: usize) -> Vec<u64> {
    (0..rounds)
        .map(|_| {
            run_round(m);
            m.inspect().scheduler().now()
        })
        .collect()
}

#[test]
fn given_a_halted_arm9_when_rounds_run_then_the_clock_lands_on_the_first_hblank_event() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    step9(&mut m, 1);
    // HBlank starts at master cycle 3212 of the first line (`display-timing.md`): no round steps
    // over it, so one of them ends exactly there.
    assert!(clocks_after_rounds(&mut m, 60).contains(&3_212));
}

#[test]
fn given_a_halted_arm9_when_ie_and_if_are_nonzero_with_ime_0_and_i_set_then_it_wakes_and_runs_on() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    m.arm9.regs_mut().set_cpsr(0x9F);
    step9(&mut m, 1);
    m.bus9().write32(IE, TIMER0);
    m.io.request_irq(Requests {
        arm9: TIMER0,
        arm7: 0,
    });
    step9(&mut m, 1);
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().arm9().regs().get(1)
        ),
        (false, 0x66)
    );
}

#[test]
fn given_a_halted_arm9_when_ie_and_if_are_nonzero_with_ime_1_and_i_clear_then_the_irq_is_taken() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    m.arm9.regs_mut().set_cpsr(SYSTEM_I_CLEAR);
    step9(&mut m, 1);
    request_timer0_on_arm9(&mut m);
    step9(&mut m, 1);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (m.inspect().arm9().halted(), regs.get(1), regs.cpsr() & 0x1F),
        (false, 0, 0x12)
    );
}

#[test]
fn given_a_halted_arm9_when_if_is_set_but_ie_is_not_then_it_stays_halted() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    step9(&mut m, 1);
    m.io.request_irq(Requests {
        arm9: TIMER0,
        arm7: 0,
    });
    step9(&mut m, 2);
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().arm9().regs().get(1)
        ),
        (true, 0)
    );
}

#[test]
fn given_an_irq_already_pending_and_enabled_when_the_arm9_executes_wfi_then_it_wakes_at_once() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    m.arm9.regs_mut().set_cpsr(0x9F);
    m.bus9().write32(IE, TIMER0);
    m.io.request_irq(Requests {
        arm9: TIMER0,
        arm7: 0,
    });
    step9(&mut m, 3);
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().arm9().regs().get(1)
        ),
        (false, 0x66)
    );
}

#[test]
fn given_a_halted_arm9_when_single_stepped_then_the_clock_advances_by_one_cost_unit() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    step9(&mut m, 1);
    let before = m.inspect().scheduler().now();
    step9(&mut m, 1);
    assert_eq!(m.inspect().scheduler().now() - before, 1);
}

// ------------------------------------------------------------------------------ ARM7 HALTCNT

/// `mov r0, #0x04000000`, `mov r1, #value`, `strb r1, [r0, #0x301]`, then `mov r2, #0x66`.
fn haltcnt_program(value: u32) -> [u32; 5] {
    [0xE3A0_0301, 0xE3A0_1000 | value, 0xE5C0_1301, MOV_R2, SPIN]
}

fn arm7_after_haltcnt_write(value: u32) -> Machine {
    let mut m = arm7_running(&haltcnt_program(value));
    step7(&mut m, 3);
    m
}

#[test]
fn given_a_haltcnt_write_of_80h_when_the_arm7_stores_it_then_the_arm7_is_halted() {
    assert!(arm7_after_haltcnt_write(0x80).inspect().arm7().halted());
}

#[test]
fn given_a_haltcnt_write_with_bits_0_to_5_set_when_the_mode_is_2_then_the_arm7_is_halted() {
    assert!(arm7_after_haltcnt_write(0xBF).inspect().arm7().halted());
}

#[test]
fn given_haltcnt_modes_0_1_and_3_when_written_then_the_arm7_is_not_halted() {
    let halted: Vec<bool> = [0x00, 0x40, 0xC0]
        .iter()
        .map(|&value| arm7_after_haltcnt_write(value).inspect().arm7().halted())
        .collect();
    assert_eq!(halted, [false, false, false]);
}

#[test]
fn given_the_arm9_when_it_writes_0400_0301h_then_nothing_halts() {
    let mut m = arm9_running(&haltcnt_program(0x80));
    step9(&mut m, 3);
    assert_eq!(
        (m.inspect().arm9().halted(), m.inspect().arm7().halted()),
        (false, false)
    );
}

#[test]
fn given_a_halted_arm7_when_a_round_runs_then_its_clock_reaches_the_arm9_clock() {
    let mut m = arm7_after_haltcnt_write(0x80);
    run_round(&mut m);
    assert_eq!(m.inspect().arm7_clock(), m.inspect().scheduler().now());
}

#[test]
fn given_a_halted_arm7_when_ie_and_if_are_nonzero_with_ime_0_then_it_wakes_and_runs_on() {
    let mut m = arm7_after_haltcnt_write(0x80);
    m.bus7(0).write32(IE, TIMER0);
    m.io.request_irq(Requests {
        arm9: 0,
        arm7: TIMER0,
    });
    step7(&mut m, 1);
    assert_eq!(
        (
            m.inspect().arm7().halted(),
            m.inspect().arm7().regs().get(2)
        ),
        (false, 0x66)
    );
}

#[test]
fn given_a_halted_arm7_with_nothing_pending_when_stepped_then_it_stays_halted() {
    let mut m = arm7_after_haltcnt_write(0x80);
    step7(&mut m, 3);
    assert_eq!(
        (
            m.inspect().arm7().halted(),
            m.inspect().arm7().regs().get(2)
        ),
        (true, 0)
    );
}

#[test]
fn given_a_halted_cpu_when_a_state_is_saved_and_loaded_then_it_is_halted_again() {
    let mut m = arm7_after_haltcnt_write(0x80);
    run_round(&mut m);
    let mut loaded = Machine::new();
    loaded.load_rom(m.rom().to_vec()).expect("same image");
    let result = loaded.load_state(&m.save_state());
    assert_eq!((result, loaded.inspect().arm7().halted()), (Ok(()), true));
}

// -------------------------------------------------------------------------------- SWI Halt, 03h

#[test]
fn given_swi_halt_when_executed_then_it_returns_and_the_cpu_is_halted() {
    let mut m = arm9_running(&[arm_swi(0x06_0000), MOV_R1, SPIN]);
    step9(&mut m, 2);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            regs.cpsr(),
            regs.get(15),
            regs.get(1)
        ),
        (true, SYSTEM_FLAGS, ENTRY9 + 4 + 8, 0)
    );
}

#[test]
fn given_swi_halt_on_the_arm9_when_an_enabled_irq_is_pending_then_the_next_instruction_runs() {
    let mut m = arm9_running(&[arm_swi(0x06_0000), MOV_R1, SPIN]);
    step9(&mut m, 2);
    m.bus9().write32(IE, TIMER0);
    m.io.request_irq(Requests {
        arm9: TIMER0,
        arm7: 0,
    });
    step9(&mut m, 1);
    assert_eq!(m.inspect().arm9().regs().get(1), 0x66);
}

#[test]
fn given_swi_halt_on_the_arm7_when_executed_then_the_arm7_is_halted_and_nothing_else() {
    let mut m = arm7_running(&[arm_swi(0x06_0000), MOV_R1, SPIN]);
    step7(&mut m, 2);
    assert_eq!(
        (
            m.inspect().arm7().halted(),
            m.inspect().arm9().halted(),
            m.inspect().swi_record7().last_unimplemented()
        ),
        (true, false, None)
    );
}

// ----------------------------------------------------------------------------------- WaitByLoop

/// `swi 0x030000` after `load_count`, which puts the count in `r0`; then `mov r1, #0x66`, `b .`.
fn wait_by_loop_program(load_count: u32) -> [u32; 4] {
    [load_count, arm_swi(0x03_0000), MOV_R1, SPIN]
}

/// `mov r0, #count`, for a count below 100h.
const fn mov_r0(count: u32) -> u32 {
    0xE3A0_0000 | count
}

/// `mov r0, #0x80000000` and `mvn r0, #0` (-1).
const MOV_R0_MIN: u32 = 0xE3A0_0102;
const MVN_R0_0: u32 = 0xE3E0_0000;
/// The steps before the loop: the instruction that loads the count, the `swi`, the SWI trap.
const WAIT_ENTRY_STEPS: usize = 3;
/// R15 at the last address of a pass (`+34h`, trap `+3Ch`), in each CPU's BIOS.
const WAIT_LAST_PC9: u32 = 0xFFFF_003C;
/// R15 at the `mov r1` after the `swi`: the second word of the program, + 8 for the pipeline.
const AFTER_SWI_PC9: u32 = ENTRY9 + 8 + 8;
const AFTER_SWI_PC7: u32 = 0x0238_0000 + 8 + 8;
/// Supervisor mode with I set, the mode and I bits of the CPSR.
const MODE_AND_I: u32 = 0x9F;
const SVC_I_SET: u32 = 0x93;

#[test]
fn given_swi_waitbyloop_when_it_has_returned_then_the_cpu_runs_on_and_the_number_is_implemented() {
    let mut m = arm9_running(&wait_by_loop_program(mov_r0(1)));
    step9(&mut m, WAIT_ENTRY_STEPS + 4 + 1);
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().arm9().regs().get(1),
            m.inspect().swi_record9().last(),
            m.inspect().swi_record9().last_unimplemented(),
        ),
        (false, 0x66, Some(3), None)
    );
}

#[test]
fn given_waitbyloop_with_a_count_of_3_when_eleven_loop_steps_ran_then_the_arm9_is_in_the_last_pass()
{
    // `hle-swi.md`, "The wait SWIs": four steps a pass, and the fourth subtracts 1 from R0.
    let mut m = arm9_running(&wait_by_loop_program(mov_r0(3)));
    step9(&mut m, WAIT_ENTRY_STEPS + 11);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (regs.get(15), regs.get(0), regs.cpsr() & MODE_AND_I),
        (WAIT_LAST_PC9, 1, SVC_I_SET)
    );
}

#[test]
fn given_waitbyloop_with_a_count_of_3_when_twelve_loop_steps_ran_then_the_caller_resumes_with_r0_zero()
 {
    let mut m = arm9_running(&wait_by_loop_program(mov_r0(3)));
    step9(&mut m, WAIT_ENTRY_STEPS + 12);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (regs.get(15), regs.get(0), regs.cpsr()),
        (AFTER_SWI_PC9, 0, SYSTEM_FLAGS)
    );
}

#[test]
fn given_waitbyloop_with_a_count_of_3_on_the_arm7_when_it_returns_then_its_clock_moved_by_52_cycles()
 {
    // In bus cycles of 2 master cycles (`memory-timing.md`, "ARM7"): the `mov` in main RAM is a
    // first fetch, 9; the `swi` a following fetch, 2, and two from the BIOS, 1 each. The trap and
    // the loop are the BIOS's own work: 1 and 4 * 3.
    let mut m = arm7_running(&wait_by_loop_program(mov_r0(3)));
    let started = m.inspect().arm7_clock();
    step7(&mut m, WAIT_ENTRY_STEPS + 12);
    let regs = m.inspect().arm7().regs();
    assert_eq!(
        (
            m.inspect().arm7_clock() - started,
            regs.get(15),
            regs.get(0)
        ),
        (2 * (9 + 4 + 1 + 12), AFTER_SWI_PC7, 0)
    );
}

/// What a WaitByLoop call with the count `load_count` loads did: whether the ARM9 was still in
/// the BIOS one step before `loop_steps` loop steps had run, then R15 and R0 after them.
fn wait_by_loop_outcome(load_count: u32, loop_steps: usize) -> (bool, u32, u32) {
    let mut m = arm9_running(&wait_by_loop_program(load_count));
    step9(&mut m, WAIT_ENTRY_STEPS + loop_steps - 1);
    let waiting = m.inspect().arm9().regs().get(15) == WAIT_LAST_PC9;
    step9(&mut m, 1);
    let regs = m.inspect().arm9().regs();
    (waiting, regs.get(15), regs.get(0))
}

/// The counts whose pass count or final R0 is easy to get wrong (`hle-swi.md`, "The wait SWIs"):
/// (the instruction loading the count, the loop steps the call takes, R0 afterwards). Returns the
/// rows that differ.
fn wait_by_loop_count_failures() -> Vec<u32> {
    let table = [
        (mov_r0(1), 4, 0),
        (mov_r0(2), 8, 0),
        (mov_r0(0xFF), 4 * 0xFF, 0),
        // Zero or less makes one pass; R0 is the count minus one, wrapped.
        (mov_r0(0), 4, 0xFFFF_FFFF),
        (MVN_R0_0, 4, 0xFFFF_FFFE),
        (MOV_R0_MIN, 4, 0x7FFF_FFFF),
    ];
    table
        .iter()
        .filter(|&&(load, steps, r0)| {
            wait_by_loop_outcome(load, steps) != (true, AFTER_SWI_PC9, r0)
        })
        .map(|&(load, ..)| load)
        .collect()
}

#[test]
fn given_waitbyloop_counts_at_the_edges_when_each_call_runs_then_every_pass_count_and_r0_match() {
    assert_eq!(wait_by_loop_count_failures(), Vec::<u32>::new());
}

#[test]
fn given_an_interrupt_raised_inside_waitbyloop_when_the_loop_goes_on_then_it_is_not_taken() {
    // `hle-swi.md`, "The wait SWIs": the delay runs with I set, as the SWI entry left it.
    let mut m = arm9_running(&wait_by_loop_program(mov_r0(2)));
    m.arm9.regs_mut().set_cpsr(SYSTEM_I_CLEAR);
    step9(&mut m, WAIT_ENTRY_STEPS);
    request_timer0_on_arm9(&mut m);
    step9(&mut m, 7);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (regs.get(15), regs.cpsr() & MODE_AND_I),
        (WAIT_LAST_PC9, SVC_I_SET)
    );
}

#[test]
fn given_an_interrupt_raised_inside_waitbyloop_when_the_call_returned_then_the_caller_takes_it() {
    let mut m = arm9_running(&wait_by_loop_program(mov_r0(2)));
    m.arm9.regs_mut().set_cpsr(SYSTEM_I_CLEAR);
    step9(&mut m, WAIT_ENTRY_STEPS);
    request_timer0_on_arm9(&mut m);
    // The eight loop steps return to the caller; the next step enters the IRQ from there, with
    // `LR_irq` 4 past the instruction after the `swi` (`arm-exceptions-modes.md`).
    step9(&mut m, 8 + 1);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (regs.cpsr() & 0x1F, regs.banked(Bank::Irq, 14)),
        (0x12, ENTRY9 + 8 + 4)
    );
}

/// The ARM9 answers IPCSYNC for ever: `r3 = 0x04000180`, then `ldrh r0, [r3]`,
/// `and r0, r0, #0xF`, `mov r0, r0, lsl #8`, `strh r0, [r3]`, `b` back to the `ldrh`: what the
/// other CPU sent comes back to it (`ipc.md`).
const ANSWER_IPCSYNC: [u32; 7] = [
    0xE3A0_3301, // mov r3, #0x04000000
    0xE383_3F60, // orr r3, r3, #0x180
    0xE1D3_00B0, // ldrh r0, [r3]
    0xE200_000F, // and r0, r0, #0xF
    0xE1A0_0400, // mov r0, r0, lsl #8
    0xE1C3_00B0, // strh r0, [r3]
    0xEAFF_FFFA, // b to the ldrh
];

/// The ARM7 sends 5 through IPCSYNC, waits by loop with a count of 250 and reads the answer once
/// into `r1`: `r8 = 0x04000180`, `mov r0, #0x500`, `strh r0, [r8]`, `mov r0, #250`, `swi 3`,
/// `ldrh r1, [r8]`, `and r1, r1, #0xF`, `b .`.
const ASK_THEN_WAIT_BY_LOOP: [u32; 9] = [
    0xE3A0_8301, // mov r8, #0x04000000
    0xE388_8F60, // orr r8, r8, #0x180
    0xE3A0_0C05, // mov r0, #0x500
    0xE1C8_00B0, // strh r0, [r8]
    0xE3A0_00FA, // mov r0, #250
    0xEF03_0000, // swi 0x030000
    0xE1D8_10B0, // ldrh r1, [r8]
    0xE201_100F, // and r1, r1, #0xF
    SPIN,
];

fn run_rounds(m: &mut Machine, rounds: usize) {
    (0..rounds).for_each(|_| run_round(m));
}

#[test]
fn given_an_arm7_that_waits_by_loop_for_an_ipcsync_answer_when_the_wait_ends_then_the_answer_is_there()
 {
    // The wait is 1,000 ARM7 instructions, 2,000 master cycles: far longer than the slice the
    // ARM9 needs to see the 5 and answer it (`scheduler.md`, "Interleaving"). With no delay the
    // ARM7 reads before the ARM9 has run again and sees 0.
    let mut m = machine_with(&ANSWER_IPCSYNC, &ASK_THEN_WAIT_BY_LOOP);
    run_rounds(&mut m, 2_200 / SLICE as usize);
    let regs = m.inspect().arm7().regs();
    assert_eq!((regs.get(1), regs.get(0)), (5, 0));
}

/// An ARM9 five steps into the loop of a WaitByLoop call with a count of 3.
fn machine_in_wait_by_loop() -> Machine {
    let mut m = arm9_running(&wait_by_loop_program(mov_r0(3)));
    step9(&mut m, WAIT_ENTRY_STEPS + 5);
    m
}

/// Runs `m` past the end of the call and returns its state.
fn finish_wait_by_loop(m: &mut Machine) -> Vec<u8> {
    step9(m, 20);
    m.save_state()
}

#[test]
fn given_a_machine_saved_inside_waitbyloop_when_loaded_and_continued_then_it_equals_an_uninterrupted_run()
 {
    let mut uninterrupted = machine_in_wait_by_loop();
    let saved = uninterrupted.save_state();
    let mut resumed = Machine::new();
    resumed
        .load_rom(uninterrupted.rom().to_vec())
        .expect("same image");
    let loaded = resumed.load_state(&saved);
    let a = finish_wait_by_loop(&mut uninterrupted);
    let b = finish_wait_by_loop(&mut resumed);
    assert_eq!((loaded, a == b), (Ok(()), true));
}

// ------------------------------------------------------------------- IntrWait, VBlankIntrWait

/// The user handler: `<prefix>`, then the flag word gets `bit`, IF bit `bit` is acknowledged (the
/// flag word is in the IE/IF format), `bx lr`. The prefix loads `r0` with the address 0xFF8 below
/// the flag word: `mov r0, #0x027C0000` and `add r0, r0, #0x3000` on the ARM9 (DTCM + 3000h),
/// `mov r0, #0x03800000` and `orr r0, r0, #0xF000` on the ARM7.
fn handler(prefix: &[u32], bit: u32) -> Vec<u32> {
    let [load, store] = [0xE590_1FF8, 0xE580_1FF8];
    prefix
        .iter()
        .copied()
        .chain([
            load,
            0xE381_1000 | bit, // orr r1, r1, #bit
            store,
            0xE3A0_2301,       // mov r2, #0x04000000
            0xE3A0_3000 | bit, // mov r3, #bit
            0xE582_3214,       // str r3, [r2, #0x214]
            BX_LR,
        ])
        .collect()
}

const ARM9_HANDLER_PREFIX: [u32; 2] = [0xE3A0_079F, 0xE280_0A03];
const ARM7_HANDLER_PREFIX: [u32; 2] = [0xE3A0_0638, 0xE380_0A0F];

/// `mov r0, #discard`, `mov r1, #flags`, `swi n`, `mov r6, #0x99`, `b .`.
fn wait_program(discard: u32, flags: u32, number: u32) -> [u32; 5] {
    [
        0xE3A0_0000 | discard,
        0xE3A0_1000 | flags,
        arm_swi(number << 16),
        MOV_R6,
        SPIN,
    ]
}

/// An ARM9 about to run `program` with the BIOS vectors, a DTCM holding the handler pointer and
/// the user handler that raises `bit` in the flag word.
fn arm9_waiting(program: &[u32], bit: u32) -> Machine {
    let mut m = arm9_running(program);
    m.arm9.write_cp15(9, 1, 0, 0x027C_000A);
    m.arm9.write_cp15(1, 0, 0, (1 << 13) | (1 << 16));
    m.bus9().write32(DTCM_BASE + 0x3FFC, HANDLER);
    handler(&ARM9_HANDLER_PREFIX, bit)
        .iter()
        .enumerate()
        .for_each(|(i, &word)| m.bus9().write32(HANDLER + 4 * i as u32, word));
    m.arm9.regs_mut().set_cpsr(SYSTEM_FLAGS | 0x80);
    m.arm9.regs_mut().set_banked(Bank::Irq, 13, SP_IRQ9);
    m
}

fn arm7_waiting(program: &[u32], bit: u32) -> Machine {
    let mut m = arm7_running(program);
    m.bus7(0).write32(0x0380_FFFC, HANDLER7);
    handler(&ARM7_HANDLER_PREFIX, bit)
        .iter()
        .enumerate()
        .for_each(|(i, &word)| m.bus7(0).write32(HANDLER7 + 4 * i as u32, word));
    m.arm7.regs_mut().set_cpsr(SYSTEM_FLAGS | 0x80);
    m
}

/// Raises the timer 0 request for the ARM9 and enables it, as the source the handler serves.
fn raise_arm9(m: &mut Machine) {
    m.bus9().write32(IE, TIMER0);
    m.io.request_irq(Requests {
        arm9: TIMER0,
        arm7: 0,
    });
}

fn raise_arm7(m: &mut Machine) {
    m.bus7(0).write32(IE, TIMER0);
    m.io.request_irq(Requests {
        arm9: 0,
        arm7: TIMER0,
    });
}

#[test]
fn given_intrwait_with_nothing_set_when_executed_then_the_arm9_halts_in_the_wait_loop() {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    step9(&mut m, 5);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            regs.cpsr() & 0x1F,
            regs.cpsr() & 0x80,
            regs.get(6)
        ),
        (true, 0x13, 0, 0)
    );
}

#[test]
fn given_intrwait_when_executed_then_ime_is_forced_to_1() {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    step9(&mut m, 4);
    assert!(m.inspect().irq9().ime());
}

#[test]
fn given_intrwait_halted_when_the_enabled_irq_arrives_then_the_handler_runs_and_the_wait_returns() {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    step9(&mut m, 5);
    raise_arm9(&mut m);
    step9(&mut m, 40);
    let regs = m.inspect().arm9().regs();
    assert_eq!(
        (
            regs.get(6),
            regs.cpsr(),
            m.inspect().arm9().halted(),
            m.inspect().arm9_peek32(FLAGS9)
        ),
        (0x99, SYSTEM_FLAGS | 0x80, false, 0)
    );
}

#[test]
fn given_intrwait_returning_when_the_flag_word_held_other_bits_then_only_the_waited_bits_clear() {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    m.bus9().write32(FLAGS9, 0x108);
    step9(&mut m, 5);
    assert_eq!(
        (
            m.inspect().arm9().regs().get(6),
            m.inspect().arm9_peek32(FLAGS9)
        ),
        (0, 0x100)
    );
}

#[test]
fn given_intrwait_with_the_flag_already_set_and_r0_0_when_executed_then_it_returns_at_once() {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    m.bus9().write32(FLAGS9, 8);
    step9(&mut m, 6);
    assert_eq!(
        (
            m.inspect().arm9().regs().get(6),
            m.inspect().arm9().halted(),
            m.inspect().arm9_peek32(FLAGS9)
        ),
        (0x99, false, 0)
    );
}

#[test]
fn given_intrwait_with_r0_1_when_old_flags_are_set_then_they_are_discarded_and_it_waits() {
    let mut m = arm9_waiting(&wait_program(1, 8, 4), 8);
    m.bus9().write32(FLAGS9, 0x108);
    step9(&mut m, 5);
    assert_eq!(
        (m.inspect().arm9().halted(), m.inspect().arm9_peek32(FLAGS9)),
        (true, 0x100)
    );
}

#[test]
fn given_intrwait_when_it_waits_then_ie_and_if_are_not_changed_by_the_bios() {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    step9(&mut m, 5);
    let irq = m.inspect().irq9();
    assert_eq!((irq.ie(), irq.if_()), (0, 0));
}

#[test]
fn given_vblankintrwait_when_executed_with_other_register_values_then_it_waits_for_vblank_with_r0_1()
 {
    let mut m = arm9_waiting(
        &[0xE3A0_0000, 0xE3A0_1008, arm_swi(0x05_0000), MOV_R6, SPIN],
        VBLANK,
    );
    m.bus9().write32(FLAGS9, 0x8);
    step9(&mut m, 5);
    // R0 = 1 and R1 = 1 are forced: the V-blank bit is waited for and the old flags are
    // discarded, so the unrelated bit 3 stays and the wait halts.
    assert_eq!(
        (m.inspect().arm9().halted(), m.inspect().arm9_peek32(FLAGS9)),
        (true, 0x8)
    );
}

#[test]
fn given_vblankintrwait_halted_when_a_vblank_irq_arrives_then_it_returns() {
    let mut m = arm9_waiting(
        &[0xE3A0_0000, 0xE3A0_1008, arm_swi(0x05_0000), MOV_R6, SPIN],
        VBLANK,
    );
    step9(&mut m, 5);
    m.bus9().write32(IE, 1);
    m.io.request_irq(Requests {
        arm9: VBLANK,
        arm7: 0,
    });
    step9(&mut m, 40);
    assert_eq!(m.inspect().arm9().regs().get(6), 0x99);
}

#[test]
fn given_vblankintrwait_on_the_arm7_halted_when_a_vblank_irq_arrives_then_it_returns() {
    let mut m = arm7_waiting(
        &[0xE3A0_0000, 0xE3A0_1008, arm_swi(0x05_0000), MOV_R6, SPIN],
        VBLANK,
    );
    step7(&mut m, 5);
    m.bus7(0).write32(IE, 1);
    m.io.request_irq(Requests {
        arm9: 0,
        arm7: VBLANK,
    });
    step7(&mut m, 40);
    assert_eq!(
        (
            m.inspect().arm7().regs().get(6),
            m.inspect().arm7_peek32(0, FLAGS7)
        ),
        (0x99, 0)
    );
}

#[test]
fn given_intrwait_on_the_arm7_halted_when_the_irq_arrives_then_the_flag_is_consumed_and_it_returns()
{
    let mut m = arm7_waiting(&wait_program(0, 8, 4), 8);
    step7(&mut m, 5);
    raise_arm7(&mut m);
    step7(&mut m, 40);
    assert_eq!(
        (
            m.inspect().arm7().regs().get(6),
            m.inspect().arm7().halted(),
            m.inspect().arm7_peek32(0, FLAGS7)
        ),
        (0x99, false, 0)
    );
}

#[test]
fn given_intrwait_on_the_arm7_when_executed_then_it_halts_in_svc_mode_with_irqs_open() {
    let mut m = arm7_waiting(&wait_program(0, 8, 4), 8);
    step7(&mut m, 5);
    let regs = m.inspect().arm7().regs();
    assert_eq!(
        (m.inspect().arm7().halted(), regs.cpsr() & 0x9F),
        (true, 0x13)
    );
}

// --------------------------------------------------------------- savestate while waiting (§5.5)

fn waiting_machine() -> Machine {
    let mut m = arm9_waiting(&wait_program(0, 8, 4), 8);
    step9(&mut m, 5);
    m
}

/// Runs `m` through the wake-up: the request arrives and the program runs to its end.
fn wake_and_finish(m: &mut Machine) -> Vec<u8> {
    raise_arm9(m);
    step9(m, 40);
    m.save_state()
}

#[test]
fn given_a_machine_saved_while_waiting_when_loaded_and_continued_then_it_equals_an_uninterrupted_run()
 {
    let mut uninterrupted = waiting_machine();
    let saved = uninterrupted.save_state();
    let mut resumed = Machine::new();
    resumed
        .load_rom(uninterrupted.rom().to_vec())
        .expect("same image");
    let loaded = resumed.load_state(&saved);
    let a = wake_and_finish(&mut uninterrupted);
    let b = wake_and_finish(&mut resumed);
    assert_eq!((loaded, a == b), (Ok(()), true));
}

#[test]
fn given_a_machine_saved_while_waiting_when_loaded_then_it_is_still_halted() {
    let waiting = waiting_machine();
    let mut resumed = Machine::new();
    resumed
        .load_rom(waiting.rom().to_vec())
        .expect("same image");
    let loaded = resumed.load_state(&waiting.save_state());
    assert_eq!((loaded, resumed.inspect().arm9().halted()), (Ok(()), true));
}

#[test]
fn given_the_same_wait_run_twice_when_saved_then_the_bytes_are_identical() {
    let a = wake_and_finish(&mut waiting_machine());
    let b = wake_and_finish(&mut waiting_machine());
    assert_eq!(a, b);
}

// ------------------------------------------------------------- whole frames with a halted CPU

#[test]
fn given_a_halted_arm9_when_a_frame_runs_then_the_frame_completes_and_the_cpu_stays_halted() {
    let mut m = machine_with(&[WFI_C0_4, MOV_R1, SPIN], &[SPIN]);
    m.run_frame(crate::Input::new());
    assert_eq!((m.frame_count(), m.inspect().arm9().halted()), (1, true));
}

#[test]
fn given_a_halted_arm7_when_a_frame_runs_then_the_frame_completes_and_the_arm7_clock_is_not_behind()
{
    let mut m = machine_with(&[SPIN], &haltcnt_program(0x80));
    m.run_frame(crate::Input::new());
    assert_eq!(
        (
            m.frame_count(),
            m.inspect().arm7().halted(),
            m.inspect().arm7_clock() >= m.inspect().scheduler().now()
        ),
        (1, true, true)
    );
}

// ------------------------------------------------- review follow-ups: event before halt, DMA halt

/// The ARM9 starts timer 0 itself, inside the round, and then waits: `mov r0, #0x04000000`,
/// `add r0, r0, #0x100`, `mov r1, #0xC00000`, `orr r1, r1, #0xFF00`, `orr r1, r1, #0xF0`,
/// `str r1, [r0]`, then WFI and the marker. TM0CNT = 00C0FFF0h: reload FFF0h, enabled, IRQ on
/// overflow, prescaler F/1, so it overflows after the WFI, inside the round's slice.
const START_TIMER_THEN_WAIT: [u32; 9] = [
    0xE3A0_0301,
    0xE280_0C01,
    0xE3A0_18C0,
    0xE381_1CFF,
    0xE381_10F0,
    0xE580_1000,
    WFI_C0_4,
    MOV_R1,
    SPIN,
];

#[test]
fn given_the_arm9_starts_a_timer_and_halts_in_one_round_when_the_round_ends_then_the_clock_stops_at_the_overflow()
 {
    let mut m = arm9_running(&START_TIMER_THEN_WAIT);
    m.cache_everything();
    run_round(&mut m);
    // The clock stops at the overflow, inside the slice, not at the slice's end.
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().scheduler().now() < SLICE
        ),
        (true, true)
    );
}

#[test]
fn given_the_arm9_starts_a_timer_with_its_irq_enabled_and_halts_when_rounds_run_then_the_overflow_wakes_it()
 {
    let mut m = arm9_running(&START_TIMER_THEN_WAIT);
    m.arm9.regs_mut().set_cpsr(0x9F);
    m.bus9().write32(IE, TIMER0);
    clocks_after_rounds(&mut m, 3);
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().arm9().regs().get(1)
        ),
        (false, 0x66)
    );
}

/// An ARM7 whose DMA channel 0 copies one halfword, 8000h, to POSTFLG/HALTCNT, so the high byte
/// (HALTCNT) is mode 2. Returns whether the ARM7 is halted after the first round in which it is.
fn arm7_halted_by_dma() -> bool {
    let mut m = arm7_running(&[SPIN]);
    m.bus7(0).write16(0x0220_0000, 0x8000);
    m.bus7(0).write32(0x0400_00B0, 0x0220_0000);
    m.bus7(0).write32(0x0400_00B4, 0x0400_0300);
    m.bus7(0).write32(0x0400_00B8, (1 << 31) | 1);
    (0..8).any(|_| {
        run_round(&mut m);
        m.inspect().arm7().halted()
    })
}

#[test]
fn given_a_dma_unit_writing_haltcnt_when_the_transfer_ends_then_the_arm7_is_halted_at_once() {
    assert!(arm7_halted_by_dma());
}

#[test]
fn given_a_halted_arm9_when_a_frame_latch_meets_the_keypad_condition_then_it_wakes_and_runs_on() {
    let mut m = arm9_running(&[WFI_C0_4, MOV_R1, SPIN]);
    m.arm9.regs_mut().set_cpsr(0x9F);
    step9(&mut m, 1);
    m.bus9().write32(IE, 1 << 12);
    // KEYCNT: IRQ enable, OR mode, A selected. Nothing is held yet, so nothing is requested.
    m.bus9().write16(0x0400_0132, 0x4001);
    // A request at the frame latch, outside any CPU access, takes the events' path.
    m.io.latch_input(crate::input::Input::new().with_buttons(crate::input::Buttons::A));
    step9(&mut m, 1);
    assert_eq!(
        (
            m.inspect().arm9().halted(),
            m.inspect().arm9().regs().get(1)
        ),
        (false, 0x66)
    );
}

#[test]
fn given_a_halt_written_through_the_arm7_bus_when_the_view_is_asked_then_it_reports_it_once() {
    let mut m = Machine::new();
    let mut bus = m.bus7(0);
    bus.write8(0x0400_0301, 0x80);
    assert_eq!((bus.take_halt(), bus.take_halt()), (true, false));
}

#[test]
fn given_a_halfword_write_over_haltcnt_when_the_view_is_asked_then_it_reports_the_halt() {
    let mut m = Machine::new();
    let mut bus = m.bus7(0);
    bus.write16(0x0400_0300, 0x8000);
    assert!(bus.take_halt());
}

#[test]
fn given_a_word_write_over_haltcnt_when_the_view_is_asked_then_it_reports_the_halt() {
    let mut m = Machine::new();
    let mut bus = m.bus7(0);
    bus.write32(0x0400_0300, 0x0000_8000);
    assert!(bus.take_halt());
}

#[test]
fn given_a_halt_then_a_plain_write_when_the_view_is_asked_then_the_halt_is_still_reported() {
    let mut m = Machine::new();
    let mut bus = m.bus7(0);
    bus.write8(0x0400_0301, 0x80);
    bus.write8(0x0200_0000, 1);
    assert!(bus.take_halt());
}
