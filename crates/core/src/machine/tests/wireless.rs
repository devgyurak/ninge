// SPDX-License-Identifier: Apache-2.0
//! The wireless block through `Machine` (`docs/hw/wireless.md`): its place on the ARM7's bus, the
//! power bit in POWCNT2, its interrupt and the savestate.

use super::dma::machine;
use super::*;
use crate::cpu::Bus;
use crate::input::Input;
use crate::io::irq::{IF_ADDR, WIFI_IRQ};

const POWCNT2: u32 = 0x0400_0304;
const RAM: u32 = 0x0480_4000;
const W_IE: u32 = 0x0480_8012;
const W_IF_SET: u32 = 0x0480_821C;

/// A machine whose wireless block answers.
fn powered() -> Machine {
    let mut m = machine();
    m.bus7(0).write16(POWCNT2, 0b11);
    m
}

#[test]
fn given_the_wireless_ram_when_each_cpu_writes_it_then_only_the_arm7_reaches_it() {
    let mut m = powered();
    m.bus7(0).write32(RAM, 0x1122_3344);
    m.bus9().write32(RAM, 0xFFFF_FFFF);
    let seen = (m.bus7(0).read32(RAM), m.bus9().read32(RAM));
    assert_eq!(seen, (0x1122_3344, 0));
}

#[test]
fn given_powcnt2_bit_1_when_it_is_cleared_and_set_then_the_block_stops_answering_and_keeps_its_ram()
{
    let mut m = powered();
    m.bus7(0).write16(RAM, 0x1234);
    m.bus7(0).write16(POWCNT2, 0b01);
    let off = m.bus7(0).read16(RAM);
    m.bus7(0).write16(POWCNT2, 0b11);
    assert_eq!((off, m.bus7(0).read16(RAM)), (0, 0x1234));
}

#[test]
fn given_the_address_past_the_two_windows_when_the_arm7_reads_it_then_it_is_0() {
    let mut m = powered();
    let seen = [0x0480_FFFE, 0x0481_0000].map(|addr| m.bus7(0).read16(addr));
    assert_eq!(seen, [0xFFFF, 0]);
}

#[test]
fn given_an_enabled_wireless_flag_when_it_is_set_then_bit_24_of_the_arm7s_if_is_set_once() {
    let mut m = powered();
    m.bus7(0).write16(W_IE, 1);
    m.bus7(0).write16(W_IF_SET, 1);
    let raised = m.bus7(0).read32(IF_ADDR);
    m.bus7(0).write32(IF_ADDR, WIFI_IRQ);
    m.bus7(0).write16(W_IF_SET, 1);
    assert_eq!((raised, m.bus7(0).read32(IF_ADDR)), (WIFI_IRQ, 0));
}

/// A machine whose wireless block counts microseconds and has a beacon every 5 ms.
fn with_beacons() -> Machine {
    let mut m = powered();
    [
        (0x036, 0),
        (0x08C, 5),
        (0x11C, 5),
        (0x012, 0x4000),
        (0x0EA, 1),
        (0x0E8, 1),
    ]
    .into_iter()
    .for_each(|(register, value)| m.bus7(0).write16(0x0480_8000 + register, value));
    m
}

#[test]
fn given_beacons_every_5_ms_when_a_frame_has_run_then_the_arm7_has_its_interrupt() {
    let mut m = with_beacons();
    m.run_frame(Input::default());
    assert_eq!(m.bus7(0).read32(IF_ADDR) & WIFI_IRQ, WIFI_IRQ);
}

#[test]
fn given_running_beacon_timers_when_the_state_is_loaded_then_the_next_frames_are_the_same() {
    let mut m = with_beacons();
    m.run_frame(Input::default());
    let mut loaded = machine();
    loaded
        .load_state(&m.save_state())
        .expect("a state just saved loads");
    let frame = |m: &mut Machine| {
        m.run_frame(Input::default());
        m.save_state()
    };
    assert!((frame(&mut m), frame(&mut m)) == (frame(&mut loaded), frame(&mut loaded)));
}

#[test]
fn given_a_used_wireless_block_when_the_state_is_saved_and_loaded_then_it_is_the_same() {
    let mut m = powered();
    m.bus7(0).write16(RAM, 0x1234);
    m.bus7(0).write16(W_IE, 0x5678);
    let state = m.save_state();
    let mut loaded = machine();
    loaded.load_state(&state).expect("a state just saved loads");
    assert_eq!(loaded.inspect().wireless(), m.inspect().wireless());
}
