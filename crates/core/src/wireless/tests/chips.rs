// SPDX-License-Identifier: Apache-2.0
//! The baseband and RF chips behind their serial ports.

use super::*;

/// A block whose baseband port is on.
fn with_baseband() -> Wireless {
    let mut w = Wireless::new();
    write(&mut w, W_BB_POWER, 0);
    write(&mut w, W_POWER_US, 0);
    w
}

fn write_baseband(w: &mut Wireless, index: u16, value: u16) {
    write(w, W_BB_WRITE, value);
    write(w, W_BB_CNT, 0x5000 | index);
}

fn read_baseband(w: &mut Wireless, index: u16) -> u16 {
    write(w, W_BB_CNT, 0x6000 | index);
    read(w, W_BB_READ)
}

#[test]
fn given_a_baseband_register_when_it_is_written_then_it_reads_back() {
    let mut w = with_baseband();
    write_baseband(&mut w, 0x01, 0x12);
    write_baseband(&mut w, 0x68, 0xAB);
    let seen = [0x01, 0x68].map(|index| read_baseband(&mut w, index));
    assert_eq!(seen, [0x12, 0xAB]);
}

#[test]
fn given_read_only_baseband_registers_when_they_are_written_then_they_keep_their_values() {
    let mut w = with_baseband();
    let seen = [0x00, 0x0D, 0x27, 0x5D, 0x64, 0x69, 0xFF].map(|index| {
        write_baseband(&mut w, index, 0x55);
        read_baseband(&mut w, index)
    });
    assert_eq!(seen, [0x6D, 0, 0, 0x01, 0xFF, 0, 0]);
}

#[test]
fn given_the_baseband_port_off_when_a_transfer_is_asked_for_then_nothing_happens() {
    let after = |port: u16, clock: u16| {
        let mut w = with_baseband();
        write(&mut w, W_BB_POWER, port);
        write(&mut w, W_POWER_US, clock);
        write_baseband(&mut w, 0x01, 0x12);
        write(&mut w, W_BB_POWER, 0);
        write(&mut w, W_POWER_US, 0);
        read_baseband(&mut w, 0x01)
    };
    assert_eq!([after(0x8000, 0), after(0, 1), after(0, 0)], [0, 0, 0x12]);
}

#[test]
fn given_an_rf_register_when_18_bits_are_written_then_they_read_back() {
    let mut w = Wireless::new();
    // Register 5: 2ABCDh, its top two bits in W_RF_DATA2.
    write(&mut w, W_RF_DATA1, 0xABCD);
    write(&mut w, W_RF_DATA2, 5 << 2 | 0b10);
    write(&mut w, W_RF_DATA1, 0);
    write(&mut w, W_RF_DATA2, 1 << 7 | 5 << 2);
    let seen = (read(&mut w, W_RF_DATA1), read(&mut w, W_RF_DATA2) & 0b11);
    assert_eq!(seen, (0xABCD, 0b10));
}

#[test]
fn given_chips_that_cannot_exist_when_the_state_is_checked_then_they_are_refused() {
    // An RF register with a 19th bit.
    let mut wide = Chips::new();
    wide.rf[0] = 1 << 18;
    let mut short = Chips::new();
    short.baseband.pop();
    let seen = [Chips::new(), wide, short].map(|chips| chips.well_formed());
    assert_eq!(seen, [true, false, false]);
}
