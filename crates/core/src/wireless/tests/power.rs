// SPDX-License-Identifier: Apache-2.0
//! The radio's power and the resets in W_MODE_RST.

use super::*;

const OFF: u16 = 0x0200;
const POWERED: u16 = 0x0800;

/// A block whose radio has power, with W_IF clear.
fn running() -> Wireless {
    let mut w = Wireless::new();
    write(&mut w, W_POWER_US, 0);
    write(&mut w, W_MODE_RST, 1);
    write(&mut w, W_POWERSTATE, 2);
    write(&mut w, W_IF, 0xFFFF);
    w
}

#[test]
fn given_the_clock_and_the_transmitter_on_when_power_is_asked_for_then_the_radio_has_it() {
    let mut w = Wireless::new();
    write(&mut w, W_POWER_US, 0);
    write(&mut w, W_MODE_RST, 1);
    let before = w.radio_on();
    write(&mut w, W_POWERSTATE, 2);
    let after = (w.radio_on(), read(&mut w, W_POWERSTATE), read(&mut w, W_IF));
    assert_eq!((before, after), (false, (true, 2, POWERED)));
}

#[test]
fn given_an_early_request_when_the_clock_and_the_transmitter_come_on_then_it_is_granted_last() {
    let mut w = Wireless::new();
    write(&mut w, W_POWERSTATE, 2);
    let asked = read(&mut w, W_POWERSTATE);
    write(&mut w, W_POWER_US, 0);
    let clocked = read(&mut w, W_POWERSTATE);
    write(&mut w, W_MODE_RST, 1);
    assert_eq!(
        (asked, clocked, read(&mut w, W_POWERSTATE)),
        (OFF | 2, OFF | 2, 2)
    );
}

#[test]
fn given_a_running_radio_when_it_is_forced_off_then_it_stops_until_it_is_asked_for_again() {
    let mut w = running();
    write(&mut w, W_TXREQ_SET, 0xF);
    write(&mut w, W_POWERFORCE, 0x8001);
    let off = [W_POWERSTATE, W_TXREQ_READ, W_RF_PINS, W_RF_STATUS].map(|at| read(&mut w, at));
    write(&mut w, W_MODE_RST, 1);
    let still = w.radio_on();
    write(&mut w, W_POWERSTATE, 2);
    assert_eq!((off, still, w.radio_on()), ([OFF, 0, 0x46, 9], false, true));
}

#[test]
fn given_w_powerforce_without_bit_15_when_it_is_written_then_the_radio_keeps_its_state() {
    let mut w = running();
    write(&mut w, W_POWERFORCE, 0x0001);
    assert_eq!((w.radio_on(), read(&mut w, W_POWERFORCE)), (true, 1));
}

#[test]
fn given_the_radio_off_when_w_powerforce_clears_the_state_then_it_is_on_with_no_interrupt() {
    let mut w = Wireless::new();
    write(&mut w, W_POWERFORCE, 0x8000);
    assert_eq!((w.radio_on(), read(&mut w, W_IF)), (true, 0));
}

#[test]
fn given_written_registers_when_bit_14_of_w_mode_rst_is_written_then_its_set_is_put_back() {
    let mut w = Wireless::new();
    write_each(&mut w, &[0x018, 0x02C, W_RXBUF_BEGIN, 0x0D0, W_IE], 0x1234);
    write(&mut w, W_MODE_RST, 0x4000);
    let seen = [0x018, 0x02C, W_RXBUF_BEGIN, 0x0D0, W_IE].map(|at| read(&mut w, at));
    assert_eq!(seen, [0, 0x0707, 0x4000, 0x0401, 0x1234]);
}

#[test]
fn given_written_registers_when_bit_13_of_w_mode_rst_is_written_then_its_set_is_put_back() {
    let mut w = Wireless::new();
    write_each(&mut w, &[0x018, W_RXBUF_WR_ADDR, 0x0C0, 0x278], 0x0123);
    write(&mut w, W_MODE_RST, 0x2000);
    let seen = [0x018, W_RXBUF_WR_ADDR, 0x0C0, 0x278].map(|at| read(&mut w, at));
    assert_eq!(seen, [0x0123, 0, 0, 0xF]);
}

#[test]
fn given_the_transmitter_when_it_is_enabled_then_the_radio_pins_go_idle_once() {
    let mut w = Wireless::new();
    write(&mut w, W_MODE_RST, 1);
    let first = read(&mut w, W_RF_PINS);
    w.set(W_RF_PINS, 0x87);
    write(&mut w, W_MODE_RST, 1);
    assert_eq!((first, read(&mut w, W_RF_PINS)), (0x46, 0x87));
}
