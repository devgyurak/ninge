// SPDX-License-Identifier: Apache-2.0
//! The address map, the register table, W_IF and the interrupt, and W_RANDOM.

use super::*;

/// Every register whose value after a write of `value` over its power-on state differs from
/// `want(writable bits, power-on value)`, the ones a write does more to left out.
fn wrong_after_writing(value: u16, want: impl Fn(u16, u16) -> u16) -> Vec<(u16, u16)> {
    const ACTING: [u16; 5] = [W_MODE_RST, W_IF, W_POWERSTATE, W_POWERFORCE, W_RF_DATA2];
    (0..REGISTERS_BYTES)
        .step_by(2)
        .filter(|offset| !ACTING.contains(offset))
        .filter_map(|offset| Some((offset, register(offset)?)))
        .filter_map(|(offset, spec)| {
            let mut w = Wireless::new();
            write(&mut w, offset, value);
            let got = w.get(offset);
            (got != want(spec.writable, spec.reset)).then_some((offset, got))
        })
        .collect()
}

#[test]
fn given_every_register_when_ones_are_written_then_only_the_writable_bits_are_set() {
    let wrong = wrong_after_writing(0xFFFF, |writable, reset| writable | reset);
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_every_register_when_zero_is_written_then_only_the_read_only_bits_stay() {
    let wrong = wrong_after_writing(0, |writable, reset| reset & !writable);
    assert_eq!(wrong, vec![]);
}

#[test]
fn given_the_power_on_state_when_registers_of_the_note_are_read_then_they_hold_its_reset_values() {
    let mut w = Wireless::new();
    let seen = [
        W_ID,
        0x02C,
        W_POWER_US,
        W_POWERSTATE,
        W_RXBUF_BEGIN,
        W_RXBUF_END,
        0x08C,
        W_TXREQ_READ,
        0x0D0,
        0x0DA,
        0x0F0,
        0x134,
        W_BB_POWER,
        W_RF_PINS,
        W_RF_STATUS,
        0x268,
    ]
    .map(|offset| read(&mut w, offset));
    assert_eq!(
        seen,
        [
            0x1440, 0x0707, 1, 0x0200, 0x4000, 0x4800, 0x0064, 0x0010, 0x0401, 0x0602, 0xFC00,
            0xFFFF, 0x800D, 4, 9, 5
        ]
    );
}

#[test]
fn given_a_register_when_it_is_read_through_every_mirror_then_each_shows_it() {
    let mut w = Wireless::new();
    write(&mut w, W_IE, 0x1234);
    let seen = [
        0x0012, 0x1012, 0x6012, 0x7012, 0x8012, 0x9012, 0xE012, 0xF012,
    ]
    .map(|offset| read_at(&mut w, offset, Width::Half, 0));
    assert_eq!(seen, [0x1234; 8]);
}

#[test]
fn given_the_ram_when_it_is_written_in_one_window_then_the_other_reads_it() {
    let mut w = Wireless::new();
    write_at(&mut w, RAM + 0x1FFC, Width::Word, 0x1122_3344, 0);
    let seen = read_at(&mut w, REGS + RAM + 0x1FFC, Width::Word, 0);
    assert_eq!(seen, 0x1122_3344);
}

#[test]
fn given_addresses_nothing_uses_when_they_are_read_then_they_read_ones() {
    let mut w = Wireless::new();
    let seen = [0x2000, 0x3FFE, 0x8002, 0x8014, 0x8300, 0x8FFE]
        .map(|offset| read_at(&mut w, offset, Width::Half, 0));
    assert_eq!(seen, [0xFFFF; 6]);
}

#[test]
fn given_a_register_and_the_ram_when_a_byte_is_written_then_neither_changes() {
    let mut w = Wireless::new();
    write_at(&mut w, REGS + u32::from(W_IE), Width::Byte, 0xFF, 0);
    write_at(&mut w, RAM, Width::Byte, 0xFF, 0);
    let seen = (read(&mut w, W_IE), read_at(&mut w, RAM, Width::Half, 0));
    assert_eq!(seen, (0, 0));
}

#[test]
fn given_a_register_when_its_bytes_are_read_then_each_is_its_half() {
    let mut w = Wireless::new();
    write(&mut w, W_IE, 0x1234);
    let at = REGS + u32::from(W_IE);
    let seen = [at, at + 1].map(|offset| read_at(&mut w, offset, Width::Byte, 0));
    assert_eq!(seen, [0x34, 0x12]);
}

#[test]
fn given_write_only_registers_when_they_are_read_then_the_ports_they_mirror_answer() {
    let mut w = Wireless::new();
    write(&mut w, W_TXBUF_WR_ADDR, 0x0122);
    write(&mut w, W_TXBUF_TIM, 0x0033);
    write(&mut w, 0x238, 0x4455);
    let seen = [
        0x078,
        W_TXREQ_RESET,
        W_TXREQ_SET,
        0x20C,
        W_TXBUF_RESET,
        W_BB_CNT,
        W_BB_WRITE,
        0x178,
        W_IF_SET,
        0x228,
        0x298,
        0x2A8,
        0x2B0,
    ]
    .map(|offset| read(&mut w, offset));
    assert_eq!(
        seen,
        [
            0x0122, 0x0050, 0x0050, 0x0050, 0, 0x00B5, 0, 0x0800, 0, 0, 0x0033, 0x4455, 0x0033
        ]
    );
}

#[test]
fn given_the_block_without_power_when_it_is_accessed_then_it_reads_0_and_keeps_what_it_held() {
    let mut w = Wireless::new();
    write(&mut w, W_IE, 0x1234);
    let at = REGS + u32::from(W_IE);
    let read_off = Device::<false>::read(&mut w, at, Width::Half, unpowered()).0;
    let peeked_off = Device::<false>::peek(&w, at, Width::Half, unpowered());
    Device::<false>::write(&mut w, at, Width::Half, 0xFFFF, unpowered());
    assert_eq!((read_off, peeked_off, read(&mut w, W_IE)), (0, 0, 0x1234));
}

#[test]
fn given_the_ram_locked_when_the_cpu_writes_it_then_it_keeps_its_value() {
    let mut w = Wireless::new();
    write_at(&mut w, RAM, Width::Half, 0x1234, 0);
    write(&mut w, W_RAM_DISABLE, 1);
    write_at(&mut w, RAM, Width::Half, 0x5678, 0);
    let locked = read_at(&mut w, RAM, Width::Half, 0);
    write(&mut w, W_RAM_DISABLE, 0);
    assert_eq!(
        (locked, read_at(&mut w, RAM, Width::Half, 0)),
        (0xFFFF, 0x1234)
    );
}

// ------------------------------------------------------------------------------- interrupts

#[test]
fn given_an_enabled_cause_when_it_is_set_twice_then_only_the_rise_interrupts() {
    let mut w = Wireless::new();
    write(&mut w, W_IE, 0x0003);
    let seen = [1, 2].map(|flag| interrupts(write(&mut w, W_IF_SET, flag)));
    assert_eq!((seen, read(&mut w, W_IF)), ([true, false], 3));
}

#[test]
fn given_a_flag_already_set_when_its_enable_is_written_then_it_interrupts() {
    let mut w = Wireless::new();
    let set = interrupts(write(&mut w, W_IF_SET, 0x8000));
    let enabled = interrupts(write(&mut w, W_IE, 0x8000));
    assert_eq!((set, enabled), (false, true));
}

#[test]
fn given_two_enabled_flags_when_one_is_acknowledged_then_the_next_cause_does_not_interrupt() {
    let mut w = Wireless::new();
    write(&mut w, W_IE, 0x0007);
    write(&mut w, W_IF_SET, 0x0003);
    write(&mut w, W_IF, 0x0001);
    let still_up = interrupts(write(&mut w, W_IF_SET, 0x0004));
    write(&mut w, W_IF, 0xFFFF);
    let after_all = interrupts(write(&mut w, W_IF_SET, 0x0004));
    assert_eq!((still_up, after_all), (false, true));
}

#[test]
fn given_w_if_set_when_ones_are_written_then_bit_10_stays_clear() {
    let mut w = Wireless::new();
    write(&mut w, W_IF_SET, 0xFFFF);
    assert_eq!(read(&mut w, W_IF), 0xFBFF);
}

#[test]
fn given_a_word_that_acknowledges_and_enables_when_written_then_the_low_half_acts_first() {
    let mut w = Wireless::new();
    write(&mut w, W_IF_SET, 0x0001);
    // W_IF bit 0 acknowledged, then W_IE bit 0 enabled: nothing is left to interrupt.
    let at = REGS + u32::from(W_IF);
    let effect = write_at(&mut w, at, Width::Word, 0x0001_0001, 0);
    assert_eq!((interrupts(effect), read(&mut w, W_IF)), (false, 0));
}

// ----------------------------------------------------------------------------------- W_RANDOM

#[test]
fn given_two_reads_of_w_random_when_time_passes_then_each_gives_the_value_the_last_one_latched() {
    let mut w = Wireless::new();
    let at = REGS + u32::from(W_RANDOM);
    let seen = [2, 4, 6, 6].map(|now| read_at(&mut w, at, Width::Half, now));
    // From 1: rotated left is 2, and bit 0 of 1 gives 3; then 6 ^ 1 = 7; then Eh ^ 1 = Fh.
    assert_eq!(seen, [1, 3, 7, 15]);
}

#[test]
fn given_the_random_sequence_when_its_period_has_passed_then_it_starts_again() {
    let period = 2 * 0x5FD;
    let seen = [1, 100, 2 * 0x5FC].map(|now| {
        (
            random::random_at(now) == random::random_at(now + period),
            random::random_at(now) == random::random_at(now + 2),
        )
    });
    assert_eq!(seen, [(true, false); 3]);
}

// ---------------------------------------------------------------------------------- savestate

#[test]
fn given_a_bit_no_register_has_when_the_state_is_checked_then_it_is_refused() {
    let times = StateTimes::at(0);
    let mut extra_bit = Wireless::new();
    extra_bit.set(W_RANDOM, 0x0800);
    let mut short_ram = Wireless::new();
    short_ram.ram.pop();
    let mut short_registers = Wireless::new();
    short_registers.registers.pop();
    let seen = [Wireless::new(), extra_bit, short_ram, short_registers]
        .map(|w| Checked::well_formed(&w, times));
    assert_eq!(seen, [true, false, false, false]);
}
