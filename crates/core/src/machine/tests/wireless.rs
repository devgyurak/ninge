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

const REGISTERS: u32 = 0x0480_8000;
const ACCESS_POINT: [u8; 6] = [0x02, 0, 0, 0, 0, 0xFE];
const STATION: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];

/// A machine with the access point on the air, whose program has turned the radio on and listens as
/// [`STATION`] with a ring from the middle of the RAM.
fn on_the_network() -> Machine {
    let mut m = powered();
    m.set_access_point(true);
    [
        (0x036, 0),
        (0x004, 1),
        (0x03C, 2),
        (0x018, 0x1102),
        (0x01A, 0x3322),
        (0x01C, 0x5544),
        (0x020, 0x0002),
        (0x022, 0),
        (0x024, 0xFE00),
        (0x050, 0x5000),
        (0x052, 0x5F00),
        (0x056, 0x0800),
        (0x05A, 0x0800),
        (0x0D0, 0x0400),
        (0x030, 0x8001),
    ]
    .into_iter()
    .for_each(|(register, value)| m.bus7(0).write16(REGISTERS + register, value));
    m
}

/// The program sends a frame with this frame control and body, and a video frame runs.
fn send(m: &mut Machine, control: u16, body: &[u8]) {
    let mut frame = control.to_le_bytes().to_vec();
    frame.extend([0, 0]);
    frame.extend(ACCESS_POINT);
    frame.extend(STATION);
    frame.extend(ACCESS_POINT);
    frame.extend([0, 0]);
    frame.extend(body);
    m.bus7(0).write16(RAM + 8, 0x14);
    m.bus7(0).write16(RAM + 10, frame.len() as u16 + 4);
    frame
        .chunks(2)
        .zip((RAM + 12..).step_by(2))
        .for_each(|(pair, at)| {
            let half = u16::from_le_bytes([pair[0], pair[1]]);
            m.bus7(0).write16(at, half);
        });
    m.bus7(0).write16(REGISTERS + 0x0A0, 0x8000);
    m.bus7(0).write16(REGISTERS + 0x0AE, 1);
    m.run_frame(Input::default());
}

/// A machine whose program has joined the network.
fn joined() -> Machine {
    let mut m = on_the_network();
    send(&mut m, 0x00B0, &[0, 0, 1, 0, 0, 0]);
    send(&mut m, 0x0000, b"\x01\x00\x0A\x00\x01\x01\x82\x00\x05ninge");
    m
}

fn write_cursor(m: &mut Machine) -> u16 {
    m.bus7(0).read16(REGISTERS + 0x054)
}

#[test]
fn given_a_program_in_the_network_when_it_sends_data_then_the_host_has_it_for_one_frame() {
    let mut m = joined();
    let station = m.inspect().wireless().station();
    send(&mut m, 0x0108, &[0xAA, 0xAA, 3, 0, 0, 0, 0x08, 0x00, 1, 2]);
    let sent = m.network_frames().to_vec();
    m.run_frame(Input::default());
    let ethernet = [&ACCESS_POINT[..], &STATION, &[0x08, 0x00, 1, 2]].concat();
    assert_eq!(station, Some(crate::wireless::Station::Associated));
    assert_eq!((sent, m.network_frames().len()), (vec![ethernet], 0));
}

#[test]
fn given_a_program_in_the_network_when_the_host_has_a_frame_then_it_is_in_the_ring_a_frame_later() {
    let mut m = joined();
    let before = write_cursor(&mut m);
    m.receive_network_frame(&[&STATION[..], &ACCESS_POINT, &[0x08, 0x00, 1, 2]].concat());
    let waits = write_cursor(&mut m);
    m.run_frame(Input::default());
    // 12 bytes of header, 24 of 802.11 and 10 of data, padded to 48.
    assert_eq!((waits, write_cursor(&mut m)), (before, before + 24));
}

#[test]
fn given_a_frame_that_waits_when_the_state_is_saved_and_loaded_then_the_runs_stay_equal() {
    let mut m = joined();
    m.receive_network_frame(&[&STATION[..], &ACCESS_POINT, &[0x08, 0x00, 1, 2]].concat());
    let mut loaded = machine();
    loaded.load_state(&m.save_state()).expect("our own state");
    m.run_frame(Input::default());
    loaded.run_frame(Input::default());
    assert_eq!(write_cursor(&mut m), write_cursor(&mut loaded));
    assert_eq!(m.save_state(), loaded.save_state());
}

#[test]
fn given_no_access_point_when_the_program_and_the_host_send_then_nothing_goes_through() {
    let mut m = on_the_network();
    m.set_access_point(false);
    send(&mut m, 0x00B0, &[0, 0, 1, 0, 0, 0]);
    m.receive_network_frame(&[0xFF; 60]);
    m.run_frame(Input::default());
    let station = m.inspect().wireless().station();
    assert_eq!((station, write_cursor(&mut m)), (None, 0x0800));
}
