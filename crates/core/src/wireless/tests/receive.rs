// SPDX-License-Identifier: Apache-2.0
//! Receiving frames (`docs/hw/wireless.md`, "Receive"). Times are in microseconds.

use super::clock::events_until;
use super::*;

const RECEIVED: u16 = 1 << 0;
const RECEIVING: u16 = 1 << 6;
pub(super) const STATION: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
const NETWORK: [u8; 6] = [0x02, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE];
const EVERYBODY: [u8; 6] = [0xFF; 6];
const OTHER: [u8; 6] = [0x02, 0, 0, 0, 0, 9];
/// Frame control: a beacon, an authentication, data from an access point.
const BEACON: u16 = 0x0080;
const AUTHENTICATION: u16 = 0x00B0;
const DATA: u16 = 0x0208;
/// The ring the tests use, in halfwords: 0C00h-0DFFh.
const RING: u16 = 0x0600;

pub(super) fn write_address(w: &mut Wireless, first: u16, address: [u8; 6]) {
    write(w, first, u16::from_le_bytes([address[0], address[1]]));
    write(w, first + 2, u16::from_le_bytes([address[2], address[3]]));
    write(w, first + 4, u16::from_le_bytes([address[4], address[5]]));
}

/// A station of [`NETWORK`] that listens, with an empty ring of 200h bytes.
pub(super) fn listening() -> Wireless {
    let mut w = Wireless::new();
    write(&mut w, W_POWER_US, 0);
    write(&mut w, W_MODE_RST, 1);
    write(&mut w, W_POWERSTATE, 2);
    write_address(&mut w, W_MACADDR, STATION);
    write_address(&mut w, W_BSSID, NETWORK);
    write(&mut w, W_RXBUF_BEGIN, 0x4C00);
    write(&mut w, W_RXBUF_END, 0x4E00);
    write(&mut w, W_RXBUF_WR_ADDR, RING);
    write(&mut w, W_RXBUF_READCSR, RING);
    write(&mut w, W_RXFILTER, 0x0400);
    write(&mut w, W_RXCNT, 0x8001);
    write(&mut w, W_IF, 0xFFFF);
    w
}

/// A frame to `to` from the access point of `network`, with a body of `body` bytes counting from 1.
fn frame(control: u16, to: [u8; 6], network: [u8; 6], body: u8) -> Vec<u8> {
    let mut bytes = control.to_le_bytes().to_vec();
    bytes.extend([0, 0]);
    bytes.extend(to);
    bytes.extend(network);
    bytes.extend(network);
    bytes.extend([0, 0]);
    bytes.extend(1..=body);
    bytes
}

/// Lets the radio hear `frame` whole; whether it was acknowledged.
fn hear(w: &mut Wireless, frame: Vec<u8>) -> bool {
    w.receive(frame, true, false, 0);
    let mut acknowledged = false;
    while w.receiver.is_busy() {
        w.receive_step();
        acknowledged |= w.get(W_RF_STATUS) == 8;
    }
    acknowledged
}

/// The ring's halfwords from its beginning.
fn ring_start(w: &Wireless, count: u16) -> Vec<u16> {
    (0..count).map(|i| w.ram_half(2 * (RING + i))).collect()
}

#[test]
fn given_a_frame_to_the_station_when_it_comes_in_then_its_phases_take_their_time() {
    let mut w = listening();
    w.receive(frame(DATA, STATION, NETWORK, 6), true, false, 0);
    let events = events_until(&mut w, 10_000);
    // 24 + 6 + 4 bytes at 4 us after the preamble.
    assert_eq!(events, [(192, RECEIVING), (192 + 34 * 4, RECEIVED)]);
}

#[test]
fn given_a_frame_in_the_air_when_its_acknowledgement_goes_out_then_w_rf_status_follows() {
    let mut w = listening();
    w.receive(frame(DATA, STATION, NETWORK, 6), true, false, 0);
    let mut step = || {
        w.receive_step();
        read(&mut w, W_RF_STATUS)
    };
    assert_eq!([step(), step(), step()], [6, 8, 1]);
}

#[test]
fn given_a_data_frame_when_it_is_in_the_ring_then_its_header_and_bytes_are_as_the_note_says() {
    let mut w = listening();
    let acknowledged = hear(&mut w, frame(DATA, STATION, NETWORK, 6));
    let start = ring_start(&w, 22);
    // 12 bytes of header and 30 of frame, padded to 44.
    let cursor = read(&mut w, W_RXBUF_WRCSR) - RING;
    assert_eq!((acknowledged, cursor), (true, 22));
    assert_eq!(start[..6], [0x8018, 0x0040, 0, 20, 30, 0xAEB2]);
    assert_eq!(start[6], DATA);
    assert_eq!(start[18..], [0x0201, 0x0403, 0x0605, 0]);
}

/// Whether a frame with this control field, first address, network and body reaches the ring with
/// W_RXFILTER `filter`, and whether it is acknowledged.
fn passes(filter: u16, control: u16, to: [u8; 6], network: [u8; 6], body: u8) -> (bool, bool) {
    let mut w = listening();
    write(&mut w, W_RXFILTER, filter);
    let acknowledged = hear(&mut w, frame(control, to, network, body));
    (read(&mut w, W_RXBUF_WRCSR) != RING, acknowledged)
}

#[test]
fn given_each_kind_of_address_when_a_frame_comes_in_then_the_filter_is_the_notes() {
    let seen = [
        passes(0x400, DATA, STATION, OTHER, 6),
        passes(0x400, DATA, OTHER, NETWORK, 6),
        passes(0x400, BEACON, EVERYBODY, NETWORK, 6),
        passes(0x400, BEACON, EVERYBODY, OTHER, 6),
        passes(0x401, BEACON, EVERYBODY, OTHER, 6),
        passes(0x400, DATA, STATION, NETWORK, 0),
        passes(0x500, DATA, STATION, NETWORK, 0),
    ];
    assert_eq!(
        seen,
        [
            (true, true),
            (false, false),
            (true, false),
            (false, false),
            (true, false),
            (false, true),
            (true, true)
        ]
    );
}

/// The first halfword of the ring header of a frame with `control` and a body of `body` bytes.
fn ring_flags(control: u16, network: [u8; 6], body: u8) -> u16 {
    let mut w = listening();
    write(&mut w, W_RXFILTER, 0x501);
    hear(&mut w, frame(control, EVERYBODY, network, body));
    ring_start(&w, 1)[0]
}

#[test]
fn given_each_kind_of_frame_when_it_is_in_the_ring_then_its_header_names_it() {
    let seen = [
        ring_flags(BEACON, NETWORK, 4),
        ring_flags(AUTHENTICATION, OTHER, 4),
        ring_flags(DATA, NETWORK, 4),
        ring_flags(DATA, NETWORK, 0),
        ring_flags(0x00A4, NETWORK, 4),
        // To the DS: the first address names the network, and everybody is no network.
        ring_flags(0x0108, NETWORK, 4),
    ];
    assert_eq!(seen, [0x8011, 0x0010, 0x8018, 0x801F, 0x8015, 0x0018]);
}

#[test]
fn given_w_rx_len_crop_when_it_is_0_then_the_check_sequence_counts_in_the_length() {
    let mut w = listening();
    write(&mut w, W_RX_LEN_CROP, 0);
    hear(&mut w, frame(DATA, STATION, NETWORK, 6));
    assert_eq!(ring_start(&w, 5)[4], 34);
}

#[test]
fn given_the_write_cursor_near_the_end_when_a_frame_comes_in_then_it_goes_on_at_the_beginning() {
    let mut w = listening();
    write(&mut w, W_RXBUF_WR_ADDR, 0x06F8);
    write(&mut w, W_RXBUF_READCSR, 0x06F8);
    write(&mut w, W_RXCNT, 0x8001);
    hear(&mut w, frame(DATA, STATION, NETWORK, 6));
    let tail = [w.ram_half(0x0DF0), w.ram_half(0x0DFC)];
    // 22 halfwords from 06F8h: 8 to the end, and 14 from the beginning.
    assert_eq!(
        (tail, ring_start(&w, 1), read(&mut w, W_RXBUF_WRCSR)),
        ([0x8018, DATA], vec![0x1102], RING + 14)
    );
}

#[test]
fn given_a_ring_with_too_little_room_when_a_frame_comes_in_then_it_is_lost_and_counted() {
    let room_for = |halves: u16| {
        let mut w = listening();
        // The program has read up to `halves` halfwords past the write cursor.
        write(&mut w, W_RXBUF_READCSR, RING + halves);
        let acknowledged = hear(&mut w, frame(DATA, STATION, NETWORK, 6));
        let cursor = read(&mut w, W_RXBUF_WRCSR) - RING;
        (
            acknowledged,
            cursor,
            read(&mut w, 0x1B4),
            read(&mut w, 0x1B6) >> 8,
        )
    };
    assert_eq!(
        [room_for(22), room_for(23)],
        [(false, 0, 1, 0), (true, 22, 0, 1)]
    );
}

#[test]
fn given_a_ring_that_ends_before_it_begins_when_a_frame_comes_in_then_it_is_lost() {
    let mut w = listening();
    write(&mut w, W_RXBUF_END, 0x4B00);
    let acknowledged = hear(&mut w, frame(DATA, STATION, NETWORK, 6));
    assert_eq!((acknowledged, read(&mut w, 0x1B4)), (false, 1));
}

#[test]
fn given_the_radio_when_it_cannot_hear_then_each_reason_is_enough() {
    let hears_after = |register: u16, value: u16| {
        let mut w = listening();
        write(&mut w, register, value);
        w.can_hear()
    };
    let mut sending = listening();
    write(&mut sending, W_TXBUF_LOC1, 0x8000);
    write(&mut sending, W_TXREQ_SET, 1);
    let mut receiving = listening();
    receiving.receive(frame(DATA, STATION, NETWORK, 6), true, false, 0);
    let seen = [
        hears_after(W_IE, 0),
        hears_after(W_RXCNT, 0),
        hears_after(W_RXFILTER, 0),
        hears_after(W_POWERFORCE, 0x8001),
        sending.can_hear(),
        receiving.can_hear(),
    ];
    assert_eq!(seen, [true, false, false, false, false, false]);
}

#[test]
fn given_a_frame_coming_in_when_a_slot_is_asked_for_then_it_is_sent_after_the_frame() {
    let mut w = listening();
    w.receive(frame(DATA, OTHER, NETWORK, 6), true, false, 0);
    write(&mut w, W_TXBUF_LOC1, 0x8000);
    write(&mut w, W_TXREQ_SET, 1);
    let waits = w.transmitter.due();
    hear_out(&mut w);
    assert_eq!(
        (waits, w.transmitter.due()),
        (None, Some(192 + 34 * 4 + 192))
    );
}

/// Runs the frame that comes in to its end.
fn hear_out(w: &mut Wireless) {
    while w.receiver.is_busy() {
        w.receive_step();
    }
}

#[test]
fn given_a_frame_coming_in_when_the_radio_is_turned_off_then_it_never_arrives() {
    let mut w = listening();
    w.receive(frame(DATA, STATION, NETWORK, 6), true, false, 0);
    write(&mut w, W_POWERFORCE, 0x8001);
    assert_eq!(
        (events_until(&mut w, 5000), w.receiver.due()),
        (vec![], None)
    );
}

#[test]
fn given_statistics_with_interrupts_when_one_reaches_80h_then_both_come_and_the_flag_is_held() {
    let mut w = listening();
    write(&mut w, W_RXSTAT_INC_IE, 1 << 6);
    write(&mut w, W_RXSTAT_OVF_IE, 1 << 6);
    write(&mut w, 0x1B6, 0x7F00);
    hear(&mut w, frame(DATA, OTHER, NETWORK, 6));
    let raised = read(&mut w, W_IF);
    let flags = [W_RXSTAT_INC_IF, W_RXSTAT_OVF_IF].map(|at| read(&mut w, at));
    write(&mut w, W_IF, 0xFFFF);
    let held = read(&mut w, W_IF);
    let count = [0x1B6, 0x1B6, W_RX_COUNT, W_RX_COUNT].map(|at| read(&mut w, at));
    write(&mut w, W_IF, 0xFFFF);
    assert_eq!((raised, flags), (0x0054, [1 << 6, 1 << 6]));
    assert_eq!(
        (held, count, read(&mut w, W_IF)),
        (0x0010, [0x8000, 0, 1, 0], 0)
    );
}

#[test]
fn given_an_incoming_frame_that_cannot_be_when_the_state_is_checked_then_it_is_refused() {
    let accepted = |bytes: usize, now: u64| {
        let mut w = listening();
        w.receive(vec![0; bytes], true, false, 0);
        Checked::well_formed(&w, StateTimes::at(now))
    };
    let seen = [
        accepted(24, 0),
        accepted(2346, 0),
        accepted(23, 0),
        accepted(2347, 0),
        accepted(24, 1 << 30),
    ];
    assert_eq!(seen, [true, true, false, false, false]);
}
