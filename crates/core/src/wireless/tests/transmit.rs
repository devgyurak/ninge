// SPDX-License-Identifier: Apache-2.0
//! Sending frames with nobody on the air (`docs/hw/wireless.md`, "Transmit"). Times are in
//! microseconds.

use super::clock::events_until;
use super::*;

const SENT: u16 = 1 << 1;
const ERROR: u16 = 1 << 3;
const ERRORS_HALF: u16 = 1 << 5;
const SENDING: u16 = 1 << 7;
/// The first byte of a group's address and of a station's.
const GROUP: u16 = 0xFFFF;
const STATION: u16 = 0x0002;
/// The slots' bits in W_TXREQ_SET.
const LOC1: u16 = 1;
const LOC2: u16 = 4;
const LOC3: u16 = 8;

/// A block whose radio waits for frames, with W_IF clear.
fn on_the_air() -> Wireless {
    let mut w = Wireless::new();
    write(&mut w, W_POWER_US, 0);
    write(&mut w, W_MODE_RST, 1);
    write(&mut w, W_POWERSTATE, 2);
    write(&mut w, W_IF, 0xFFFF);
    w
}

/// Puts a frame of `length` bytes, check sequence included, at the byte offset `at` of the RAM.
fn put_frame(w: &mut Wireless, at: u16, rate: u16, length: u16, to: u16) {
    w.set_ram_half(at, 0xFFFF);
    w.set_ram_half(at + 4, 0xFF00);
    w.set_ram_half(at + 8, rate);
    w.set_ram_half(at + 10, length);
    w.set_ram_half(at + 12 + 4, to);
}

#[test]
fn given_a_frame_to_a_group_when_it_is_sent_then_it_takes_its_preamble_and_its_bytes() {
    let mut w = on_the_air();
    put_frame(&mut w, 0x100, 0x0A, 40, GROUP);
    write(&mut w, W_TXBUF_LOC1, 0x8080);
    write(&mut w, W_TXREQ_SET, LOC1);
    let on_air = [W_TXBUSY, W_RF_STATUS].map(|at| read(&mut w, at));
    let events = events_until(&mut w, 2000);
    let after =
        [W_TXSTAT, W_TXBUSY, W_TXBUF_LOC1, W_TXREQ_READ, W_RF_STATUS].map(|at| read(&mut w, at));
    let header = [w.ram_half(0x100), w.ram_half(0x104)];
    assert_eq!(on_air, [1, 3]);
    assert_eq!(events, [(192, SENDING), (192 + 40 * 8, SENT)]);
    assert_eq!((after, header), ([1, 0, 0x0080, 0x11, 1], [1, 0]));
}

/// How long a group frame of 40 bytes takes with hardware header rate `rate` and W_PREAMBLE
/// `preamble`: when its data starts and ends.
fn times_of(rate: u16, preamble: u16) -> (u64, u64) {
    let mut w = on_the_air();
    write(&mut w, W_PREAMBLE, preamble);
    put_frame(&mut w, 0, rate, 40, GROUP);
    write(&mut w, W_TXREQ_SET, LOC1);
    write(&mut w, W_TXBUF_LOC1, 0x8000);
    let events = events_until(&mut w, 2000);
    (events[0].0, events[1].0)
}

#[test]
fn given_each_rate_and_preamble_when_a_frame_is_sent_then_only_2_mbit_can_be_short() {
    let seen = [(0x0A, 0), (0x14, 0), (0x0A, 6), (0x14, 6), (0x14, 2)]
        .map(|(rate, preamble)| times_of(rate, preamble));
    assert_eq!(
        seen,
        [
            (192, 192 + 320),
            (192, 192 + 160),
            (192, 192 + 320),
            (96, 96 + 160),
            (192, 192 + 160)
        ]
    );
}

#[test]
fn given_three_slots_when_all_are_asked_for_then_loc3_goes_first_and_loc1_last() {
    let mut w = on_the_air();
    put_frame(&mut w, 0, 0x14, 10, GROUP);
    write_each(&mut w, &[W_TXBUF_LOC1, W_TXBUF_LOC2, W_TXBUF_LOC3], 0x8000);
    write(&mut w, W_TXREQ_SET, LOC1 | LOC2 | LOC3);
    let mut done = || {
        let end = Device::<false>::slot_due(&w, SLOT_TRANSMIT).expect("a frame is on the air");
        Device::<false>::slot_fire(&mut w, SLOT_TRANSMIT, end);
        let end = Device::<false>::slot_due(&w, SLOT_TRANSMIT).expect("its data is on the air");
        Device::<false>::slot_fire(&mut w, SLOT_TRANSMIT, end);
        (read(&mut w, W_TXSTAT), read(&mut w, W_TXBUSY))
    };
    assert_eq!([done(), done(), done()], [(0x2001, 5), (0x1001, 1), (1, 0)]);
}

#[test]
fn given_a_frame_nobody_acknowledges_when_the_tries_run_out_then_it_has_failed() {
    let mut w = on_the_air();
    write(&mut w, W_TX_RETRYLIMIT, 0x0702);
    put_frame(&mut w, 0, 0x14, 28, STATION);
    write(&mut w, W_TXBUF_LOC2, 0x9000);
    write(&mut w, W_TXREQ_SET, LOC2);
    let events = events_until(&mut w, 20_000);
    // A try: the preamble, 28 bytes at 4 us, and the time of the acknowledgement.
    let each = 192 + 28 * 4 + 10 + 192 + 14 * 4;
    let failed = SENT | ERROR;
    assert_eq!(
        events,
        [
            (192, SENDING),
            (each, failed),
            (each + 192, SENDING),
            (2 * each, failed),
            (2 * each + 192, SENDING),
            (3 * each, failed)
        ]
    );
    let after = [
        W_TXSTAT,
        W_TX_RETRYLIMIT,
        W_TX_ERR_COUNT,
        W_TX_ERR_COUNT,
        W_TX_SEQNO,
    ]
    .map(|at| read(&mut w, at));
    assert_eq!((after, w.ram_half(0)), ([0x1703, 0x0700, 3, 0, 1], 3));
}

#[test]
fn given_80h_errors_when_their_interrupt_is_acknowledged_then_it_stays_until_the_count_is_read() {
    let mut w = on_the_air();
    write(&mut w, W_TX_RETRYLIMIT, 0);
    write(&mut w, W_TX_ERR_COUNT, 0x7F);
    put_frame(&mut w, 0, 0x14, 28, STATION);
    write(&mut w, W_TXBUF_LOC1, 0x8000);
    write(&mut w, W_TXREQ_SET, LOC1);
    let events = events_until(&mut w, 2000);
    w.raise(ERRORS_HALF);
    write(&mut w, W_IF, 0xFFFF);
    let held = read(&mut w, W_IF);
    let count = read(&mut w, W_TX_ERR_COUNT);
    write(&mut w, W_IF, 0xFFFF);
    assert_eq!(
        (events[1].1, held, count, read(&mut w, W_IF)),
        (SENT | ERROR | ERRORS_HALF, ERRORS_HALF, 0x80, 0)
    );
}

/// The sequence control of a group frame after it was sent from LOC1 with slot value `slot`,
/// header byte 4 `byte` and W_TX_HDR_CNT `control`, and W_TX_SEQNO then.
fn numbered_with(slot: u16, byte: u16, control: u16) -> (u16, u16) {
    let mut w = on_the_air();
    w.set(W_TX_SEQNO, 0xFFF);
    write(&mut w, W_TX_HDR_CNT, control);
    put_frame(&mut w, 0, 0x14, 28, GROUP);
    w.set_ram_half(4, byte);
    w.set_ram_half(12 + 22, 0x1235);
    write(&mut w, W_TXBUF_LOC1, slot);
    write(&mut w, W_TXREQ_SET, LOC1);
    events_until(&mut w, 2000);
    (w.ram_half(12 + 22), read(&mut w, W_TX_SEQNO))
}

#[test]
fn given_the_ways_to_keep_a_sequence_number_when_a_frame_is_sent_then_each_keeps_it() {
    let seen = [
        numbered_with(0x8000, 0, 0),
        numbered_with(0xA000, 0, 0),
        numbered_with(0x8000, 1, 0),
        numbered_with(0x8000, 0, 4),
    ];
    let kept = (0x1235, 0xFFF);
    assert_eq!(seen, [(0xFFF5, 0), kept, kept, kept]);
}

#[test]
fn given_a_header_byte_above_2_when_a_frame_is_sent_then_only_w_txstat_calls_it_failed() {
    let mut w = on_the_air();
    put_frame(&mut w, 0, 0x14, 28, GROUP);
    w.set_ram_half(4, 3);
    write(&mut w, W_TXBUF_LOC1, 0x8000);
    write(&mut w, W_TXREQ_SET, LOC1);
    events_until(&mut w, 2000);
    assert_eq!((read(&mut w, W_TXSTAT), w.ram_half(0)), (3, 1));
}

#[test]
fn given_a_filled_slot_when_something_it_needs_is_missing_then_it_waits_for_it() {
    let needs: [(u16, u16, u16); 3] = [
        (W_MODE_RST, 0, 1),
        (W_POWERFORCE, 0x8001, 0x8000),
        (W_TXREQ_RESET, 1, 0),
    ];
    let seen = needs.map(|(register, without, with)| {
        let mut w = on_the_air();
        put_frame(&mut w, 0, 0x14, 28, GROUP);
        write(&mut w, register, without);
        write(&mut w, W_TXBUF_LOC1, 0x8000);
        let waits = w.transmitter.due().is_none();
        write(&mut w, register, with);
        write(&mut w, W_TXREQ_SET, LOC1);
        (waits, w.transmitter.due().is_some())
    });
    assert_eq!(seen, [(true, true); 3]);
}

#[test]
fn given_a_frame_on_the_air_when_the_radio_is_turned_off_then_nothing_more_comes_of_it() {
    let mut w = on_the_air();
    put_frame(&mut w, 0, 0x14, 28, GROUP);
    write(&mut w, W_TXBUF_LOC1, 0x8000);
    write(&mut w, W_TXREQ_SET, LOC1);
    write(&mut w, W_POWERFORCE, 0x8001);
    let events = events_until(&mut w, 2000);
    assert_eq!((events, read(&mut w, W_TXBUSY)), (vec![], 0));
}

// -------------------------------------------------------------------------------- the beacon slot

/// The events of a forced beacon time with a beacon to `to` in its slot, and W_TXSTAT, W_TXBUSY just
/// after the beacon time, W_TXBUF_BEACON and W_TX_ERR_COUNT after them.
fn beacon_sent(report: u16, to: u16, until: u64) -> (Vec<(u64, u16)>, [u16; 4]) {
    let mut w = on_the_air();
    write(&mut w, W_TXSTATCNT, report);
    put_frame(&mut w, 0, 0x14, 40, to);
    write(&mut w, W_TXBUF_BEACON, 0x8000);
    write(&mut w, W_US_COMPARECNT, 2);
    write(&mut w, W_IF, 0xFFFF);
    let busy = read(&mut w, W_TXBUSY);
    let events = events_until(&mut w, until);
    let stat = read(&mut w, W_TXSTAT);
    let slot = read(&mut w, W_TXBUF_BEACON);
    (events, [stat, busy, slot, read(&mut w, W_TX_ERR_COUNT)])
}

#[test]
fn given_a_beacon_in_its_slot_when_the_beacon_time_comes_then_it_goes_out_and_stays() {
    let end = 192 + 160;
    assert_eq!(
        [
            beacon_sent(0, GROUP, 2000),
            beacon_sent(0x8000, GROUP, 2000)
        ],
        [
            (vec![(192, SENDING)], [0, 0x10, 0x8000, 0]),
            (vec![(192, SENDING), (end, SENT)], [0x0301, 0x10, 0x8000, 0])
        ]
    );
}

#[test]
fn given_a_beacon_to_one_station_when_nobody_answers_then_it_is_tried_without_an_error_interrupt() {
    let each = 192 + 160 + 10 + 192 + 56;
    let (events, state) = beacon_sent(0, STATION, 2 * each);
    assert_eq!(
        (events, state),
        (
            vec![(192, SENDING), (each + 192, SENDING)],
            [0, 0x10, 0x8000, 2]
        )
    );
}

#[test]
fn given_a_transmission_too_far_ahead_when_the_state_is_checked_then_it_is_refused() {
    let mut w = on_the_air();
    put_frame(&mut w, 0, 0x14, 28, GROUP);
    write(&mut w, W_TXBUF_LOC1, 0x8000);
    write(&mut w, W_TXREQ_SET, LOC1);
    let fresh = Checked::well_formed(&w, StateTimes::at(0));
    let lagging = Checked::well_formed(&w, StateTimes::at(1 << 30));
    assert_eq!((fresh, lagging), (true, false));
}

/// Ends the preamble of the frame on the air.
fn end_preamble(w: &mut Wireless) {
    let end = Device::<false>::slot_due(w, SLOT_TRANSMIT).expect("a frame is on the air");
    Device::<false>::slot_fire(w, SLOT_TRANSMIT, end);
}

/// The last 20 bytes a frame of 48 puts on the air from `slot` with the counter at 1000h when it
/// is sent, and whether the RAM kept what the program wrote. `start` sends it up to its data.
fn body_on_the_air(slot: u16, start: impl Fn(&mut Wireless)) -> (Vec<u8>, bool) {
    let mut w = on_the_air();
    put_frame(&mut w, 0, 0x14, 48, GROUP);
    write(&mut w, W_US_COUNT, 0x1000);
    write(&mut w, W_US_COUNTCNT, 1);
    write(&mut w, slot, 0x8000);
    start(&mut w);
    let frame = w.sent_for_test().expect("its data is on the air");
    let kept = (36..56).step_by(2).all(|at| w.ram_half(at) == 0);
    (frame[24..].to_vec(), kept)
}

#[test]
fn given_a_beacon_when_it_goes_out_then_it_has_the_count_of_that_moment_and_the_ram_does_not() {
    let (body, kept) = body_on_the_air(W_TXBUF_BEACON, |w| {
        write(w, W_US_COMPARECNT, 2);
        end_preamble(w);
    });
    // The preamble and the 24 bytes before it, at 4 us a byte.
    let count = 0x1000_u64 + 192 + 24 * 4;
    assert_eq!(body, [&count.to_le_bytes()[..], &[0; 12]].concat());
    assert!(kept);
}

#[test]
fn given_a_frame_of_another_slot_when_it_goes_out_then_its_body_is_the_programs() {
    let (body, kept) = body_on_the_air(W_TXBUF_LOC1, |w| {
        write(w, W_TXREQ_SET, LOC1);
        end_preamble(w);
    });
    assert_eq!((body, kept), (vec![0; 20], true));
}

#[test]
fn given_a_beacon_on_the_air_when_its_length_is_written_over_then_the_count_stops_at_the_start() {
    let (body, _) = body_on_the_air(W_TXBUF_BEACON, |w| {
        write(w, W_US_COMPARECNT, 2);
        end_preamble(w);
        // Longer than the time since power-on, as far as the length says now.
        w.set_ram_half(10, 0x3FFF);
    });
    assert_eq!(body[..8], 0x1000_u64.to_le_bytes());
}
