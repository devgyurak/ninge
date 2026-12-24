// SPDX-License-Identifier: Apache-2.0
//! The network settings a host keeps (`docs/hw/firmware.md`, "Network settings").

use super::dma::machine;
use super::*;
use crate::cpu::Bus;
use crate::spi::{NETWORK_SETTINGS_LEN, NetworkSettingsError};

const SPICNT: u32 = 0x0400_01C0;
const SPIDATA: u32 = 0x0400_01C2;
/// SPICNT: on, the firmware, 4 MHz; and with the select held after a byte.
const LAST: u16 = 0x8100;
const HELD: u16 = 0x8900;

/// The program sends the firmware `bytes` in one selection from time `start`, a byte every 1000 cycles.
fn send(m: &mut Machine, start: u64, bytes: &[u8]) {
    let last = bytes.len() - 1;
    for (i, &byte) in bytes.iter().enumerate() {
        let now = start + 1000 * i as u64;
        let control = if i == last { LAST } else { HELD };
        m.bus7(now).write16(SPICNT, control);
        m.bus7(now).write16(SPIDATA, byte.into());
    }
}

/// The program writes `value` at `address` of the firmware.
fn program(m: &mut Machine, address: u32, value: u8) {
    let [_, high, middle, low] = address.to_be_bytes();
    send(m, 0, &[0x06]);
    send(m, 1000, &[0x0A, high, middle, low, value]);
}

fn settings(address: u8) -> Vec<u8> {
    let mut settings = vec![0x5A; NETWORK_SETTINGS_LEN];
    settings[0] = 0x02;
    settings[5] = address;
    settings
}

#[test]
fn given_settings_of_an_earlier_run_when_they_are_put_in_then_they_are_what_the_machine_holds() {
    let mut m = machine();
    let result = m.insert_network_settings(&settings(7));
    assert_eq!((result, m.network_settings()), (Ok(()), settings(7)));
    assert_eq!(m.firmware_generation(), 0);
}

#[test]
fn given_settings_of_another_length_when_they_are_put_in_then_the_firmware_stays() {
    let mut m = machine();
    let before = m.network_settings();
    let result = m.insert_network_settings(&[0x02; 6]);
    assert_eq!(result, Err(NetworkSettingsError::BadLength(6)));
    assert_eq!(m.network_settings(), before);
}

#[test]
fn given_a_program_that_writes_a_slot_when_the_host_looks_then_the_count_and_the_byte_changed() {
    let mut m = machine();
    let before = (m.firmware_generation(), m.network_settings()[6]);
    program(&mut m, 0x3_FA00, 0x77);
    let after = (m.firmware_generation(), m.network_settings()[6]);
    assert_eq!((before, after), ((0, 0), (1, 0x77)));
}

#[test]
fn given_a_state_when_it_is_loaded_then_the_firmwares_count_goes_up() {
    let mut m = machine();
    let state = m.save_state();
    program(&mut m, 0x3_FA00, 0x77);
    m.load_state(&state).expect("our own state");
    assert_eq!((m.firmware_generation(), m.network_settings()[6]), (2, 0));
}
