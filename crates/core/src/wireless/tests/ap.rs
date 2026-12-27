// SPDX-License-Identifier: Apache-2.0
//! The virtual access point (`docs/hw/access-point.md`). Times are in microseconds.

use super::clock::events_until;
use super::receive::{STATION, listening, write_address};
use super::*;
use crate::wireless::ap::{BSSID, Station};
use crate::wireless::clock::master_time;

const EVERYBODY: [u8; 6] = [0xFF; 6];
const OTHER: [u8; 6] = [0x02, 0, 0, 0, 0, 9];
/// Frame control of the station's frames.
const ASSOCIATE: u16 = 0x0000;
const REASSOCIATE: u16 = 0x0020;
const PROBE: u16 = 0x0040;
const DISASSOCIATE: u16 = 0x00A0;
const AUTHENTICATE: u16 = 0x00B0;
const DEAUTHENTICATE: u16 = 0x00C0;
const DATA: u16 = 0x0108;
const RETRY: u16 = 0x0800;
/// The body of an open system authentication's first step, and of an association request.
const OPEN: &[u8] = &[0, 0, 1, 0, 0, 0];
const JOIN: &[u8] = b"\x01\x00\x0A\x00\x00\x05ninge\x01\x02\x82\x84";
/// What data starts with, and an Ethernet type with a payload of 3 bytes.
const SNAP: &[u8] = &[0xAA, 0xAA, 3, 0, 0, 0];
const PAYLOAD: &[u8] = &[0x08, 0x00, 1, 2, 3];
/// From one beacon to the next.
const BEACON: u64 = 102_400;

/// A station that listens with a large ring, and the access point on the air since time 0.
fn on_air() -> Wireless {
    let mut w = listening();
    write_address(&mut w, W_BSSID, BSSID);
    write(&mut w, W_RXBUF_END, 0x5F00);
    w.set_access_point(true, 0);
    w
}

fn from_station(control: u16, sequence: u16, body: &[u8]) -> Vec<u8> {
    let mut frame = control.to_le_bytes().to_vec();
    frame.extend([0, 0]);
    frame.extend(BSSID);
    frame.extend(STATION);
    frame.extend(BSSID);
    frame.extend((sequence << 4).to_le_bytes());
    frame.extend(body);
    frame
}

/// The access point hears a frame of the station at time 0; whether it acknowledges it.
fn say(w: &mut Wireless, control: u16, body: &[u8]) -> bool {
    w.air_hears(&from_station(control, 0, body), 0)
}

/// Runs the block up to `until` and takes what came into the ring.
fn hear_until(w: &mut Wireless, until: u64) -> Vec<Vec<u8>> {
    events_until(w, until);
    let end = w.get(W_RXBUF_WRCSR) << 1;
    let mut at = w.get(W_RXBUF_READCSR) << 1;
    let mut frames = Vec::new();
    while at != end {
        let mut next = || {
            let half = w.ram_half(at);
            at = w.wrapped(at + 2);
            half
        };
        let header: Vec<u16> = (0..6).map(|_| next()).collect();
        let length = usize::from(header[4]);
        let halves = length.next_multiple_of(4) / 2;
        let mut frame: Vec<u8> = (0..halves).flat_map(|_| next().to_le_bytes()).collect();
        frame.truncate(length);
        frames.push(frame);
    }
    w.set(W_RXBUF_READCSR, end >> 1);
    frames
}

/// A station in the network, that has heard every answer.
fn joined() -> Wireless {
    let mut w = on_air();
    say(&mut w, AUTHENTICATE, OPEN);
    say(&mut w, ASSOCIATE, JOIN);
    hear_until(&mut w, 10_000);
    w
}

/// The first byte of the frame control and the body of each frame.
fn bodies(frames: &[Vec<u8>]) -> Vec<(u8, Vec<u8>)> {
    frames
        .iter()
        .map(|frame| (frame[0], frame[24..].to_vec()))
        .collect()
}

/// What the station hears after it says `control` with `body` to a new access point.
fn answers(control: u16, body: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut w = on_air();
    say(&mut w, control, body);
    bodies(&hear_until(&mut w, 10_000))
}

#[test]
fn given_no_access_point_when_a_frame_is_sent_then_nobody_acknowledges_or_answers_it() {
    let mut w = on_air();
    w.set_access_point(false, 0);
    let acknowledged = say(&mut w, AUTHENTICATE, OPEN);
    w.deliver(&[0xFF; 60], 0);
    w.clear_for_host();
    w.air_step();
    w.air_sent(true, true, 0);
    let heard = hear_until(&mut w, 2 * BEACON);
    assert_eq!((acknowledged, w.station(), heard), (false, None, vec![]));
    assert_eq!(w.for_host(), Vec::<Vec<u8>>::new());
}

#[test]
fn given_an_access_point_when_it_is_turned_on_again_then_it_stays_as_it_is() {
    let mut w = joined();
    w.set_access_point(true, master_time(10_000));
    assert_eq!(w.station(), Some(Station::Associated));
}

#[test]
fn given_an_open_authentication_when_it_is_heard_then_the_answer_is_the_whole_frame_of_the_note() {
    let mut w = on_air();
    let acknowledged = say(&mut w, AUTHENTICATE, OPEN);
    let heard = hear_until(&mut w, 10_000);
    let mut answer = vec![0xB0, 0x00];
    // 10 + 192 + 14 bytes at 4 us.
    answer.extend(258_u16.to_le_bytes());
    answer.extend(STATION);
    answer.extend(BSSID);
    answer.extend(BSSID);
    answer.extend([0, 0]);
    answer.extend([0, 0, 2, 0, 0, 0]);
    assert_eq!((acknowledged, heard), (true, vec![answer]));
    assert_eq!(w.station(), Some(Station::Authenticated));
}

#[test]
fn given_other_authentications_when_they_are_heard_then_only_a_first_step_is_answered() {
    let seen = [
        answers(AUTHENTICATE, &[1, 0, 1, 0, 0, 0]),
        answers(AUTHENTICATE, &[0, 0, 3, 0, 0, 0]),
        answers(AUTHENTICATE, &[0, 0]),
        answers(AUTHENTICATE | 0x4000, OPEN),
    ];
    let refused = vec![(0xB0, vec![1, 0, 2, 0, 0x0D, 0])];
    assert_eq!(seen, [refused, vec![], vec![], vec![]]);
}

#[test]
fn given_probe_requests_when_they_name_us_or_nobody_then_the_answer_describes_the_network() {
    let mut description = 0_u64.to_le_bytes().to_vec();
    description.extend([100, 0, 1, 0]);
    description.extend(b"\x00\x05ninge\x01\x02\x82\x84\x03\x01\x01");
    let answer = vec![(0x50, description)];
    let seen = [
        answers(PROBE, b"\x00\x00"),
        answers(PROBE, b"\x01\x02\x82\x84\x00\x05ninge"),
        answers(PROBE, b""),
        answers(PROBE, b"\x00\x05other"),
        // An element longer than the frame: no name can be read.
        answers(PROBE, b"\x00\x09ninge"),
    ];
    assert_eq!(
        seen,
        [
            answer.clone(),
            answer.clone(),
            answer.clone(),
            vec![],
            answer
        ]
    );
}

#[test]
fn given_an_authenticated_station_when_it_asks_to_join_then_the_name_decides() {
    let after = |control: u16, body: &[u8]| {
        let mut w = on_air();
        say(&mut w, AUTHENTICATE, OPEN);
        say(&mut w, control, body);
        let heard = bodies(&hear_until(&mut w, 10_000));
        (heard[1..].to_vec(), w.station())
    };
    let answer = |control: u8, status: u8, id: [u8; 2]| {
        let body = vec![1, 0, status, 0, id[0], id[1], 1, 2, 0x82, 0x84];
        vec![(control, body)]
    };
    let again = [&JOIN[..4], &BSSID, &JOIN[4..]].concat();
    let seen = [
        after(ASSOCIATE, JOIN),
        after(REASSOCIATE, &again),
        after(ASSOCIATE, b"\x01\x00\x0A\x00\x00\x05other"),
        after(ASSOCIATE, b"\x01\x00"),
    ];
    assert_eq!(
        seen,
        [
            (answer(0x10, 0, [1, 0xC0]), Some(Station::Associated)),
            (answer(0x30, 0, [1, 0xC0]), Some(Station::Associated)),
            (answer(0x10, 1, [0, 0]), Some(Station::Authenticated)),
            (vec![], Some(Station::Authenticated)),
        ]
    );
}

#[test]
fn given_a_station_that_skipped_a_step_when_it_goes_on_then_it_is_sent_back() {
    let data = [SNAP, PAYLOAD].concat();
    let mut authenticated = on_air();
    say(&mut authenticated, AUTHENTICATE, OPEN);
    say(&mut authenticated, DATA, &data);
    let seen = [
        answers(ASSOCIATE, JOIN),
        answers(DATA, &data),
        bodies(&hear_until(&mut authenticated, 10_000))[1..].to_vec(),
    ];
    let [no_authentication, no_association] = [9, 7].map(|reason| vec![(0xC0, vec![reason, 0])]);
    assert_eq!(
        seen,
        [no_authentication, no_association.clone(), no_association]
    );
}

#[test]
fn given_a_station_in_the_network_when_it_leaves_then_it_is_as_far_as_the_note_says() {
    let after = |control: u16| {
        let mut w = joined();
        say(&mut w, control, &[3, 0]);
        w.station()
    };
    assert_eq!(
        [after(DISASSOCIATE), after(DEAUTHENTICATE)],
        [Some(Station::Authenticated), Some(Station::Unknown)]
    );
}

#[test]
fn given_a_data_frame_of_the_station_when_it_is_heard_then_the_host_gets_an_ethernet_frame() {
    let mut w = joined();
    let mut frame = from_station(DATA, 7, &[SNAP, PAYLOAD].concat());
    frame[16..22].copy_from_slice(&OTHER);
    let acknowledged = w.air_hears(&frame, 0);
    let ethernet = [&OTHER[..], &STATION, PAYLOAD].concat();
    assert_eq!((acknowledged, w.for_host()), (true, &[ethernet][..]));
    w.clear_for_host();
    assert_eq!(w.for_host(), Vec::<Vec<u8>>::new());
}

/// Whether data with this frame control and body is acknowledged, and how many frames the host gets.
fn data_of(control: u16, body: &[u8]) -> (bool, usize) {
    let mut w = joined();
    (say(&mut w, control, body), w.for_host().len())
}

#[test]
fn given_data_that_is_no_ethernet_frame_when_it_is_heard_then_it_is_acknowledged_and_dropped() {
    let largest = [SNAP, &[0; 1502]].concat();
    let seen = [
        data_of(DATA, &largest),
        data_of(DATA, &[SNAP, &[0; 1503]].concat()),
        data_of(DATA, &[SNAP, &[8]].concat()),
        data_of(DATA, &[0; 40]),
        data_of(DATA, &[]),
        // Not to the network behind the access point, and a frame without data.
        data_of(0x0008, &largest),
        data_of(0x0148, &largest),
    ];
    let dropped = (true, 0);
    assert_eq!(
        seen,
        [
            (true, 1),
            dropped,
            dropped,
            dropped,
            dropped,
            dropped,
            dropped
        ]
    );
}

#[test]
fn given_a_station_that_sends_a_lot_when_the_host_does_not_take_it_then_256_frames_are_kept() {
    let mut w = joined();
    let body = [SNAP, PAYLOAD].concat();
    let acknowledged = (0..300).filter(|_| say(&mut w, DATA, &body)).count();
    assert_eq!((acknowledged, w.for_host().len()), (300, 256));
}

#[test]
fn given_another_try_of_a_frame_when_it_was_heard_then_it_is_acknowledged_and_not_acted_on() {
    let mut w = joined();
    let body = [SNAP, PAYLOAD].concat();
    let mut hears = |control: u16, sequence: u16| {
        let acknowledged = w.air_hears(&from_station(control, sequence, &body), 0);
        (acknowledged, w.for_host().len())
    };
    let seen = [
        hears(DATA, 5),
        hears(DATA | RETRY, 5),
        hears(DATA | RETRY, 6),
    ];
    assert_eq!(seen, [(true, 1), (true, 1), (true, 2)]);
}

#[test]
fn given_a_frame_for_somebody_else_when_it_is_heard_then_the_access_point_leaves_it() {
    let hears = |to: [u8; 6]| {
        let mut w = on_air();
        let mut frame = from_station(PROBE, 0, &[]);
        frame[4..10].copy_from_slice(&to);
        let acknowledged = w.air_hears(&frame, 0);
        (acknowledged, hear_until(&mut w, 10_000).len())
    };
    // A probe to everybody is answered, and nobody acknowledges it.
    assert_eq!([hears(OTHER), hears(EVERYBODY)], [(false, 0), (false, 1)]);
}

#[test]
fn given_every_length_of_a_frame_when_it_is_heard_then_nothing_shorter_than_its_type_is_acted_on() {
    let whole = from_station(ASSOCIATE, 0, JOIN);
    let joins = |length: usize| {
        let mut w = on_air();
        say(&mut w, AUTHENTICATE, OPEN);
        w.air_hears(&whole[..length], 0);
        w.station() == Some(Station::Associated)
    };
    let shortest = (0..=whole.len()).find(|&length| joins(length));
    // The header, the two fields and the name.
    assert_eq!(shortest, Some(24 + 4 + 7));
}

fn ethernet(to: [u8; 6], payload: usize) -> Vec<u8> {
    let mut frame = [&to[..], &OTHER, &[0x08, 0x06]].concat();
    frame.resize(14 + payload, 0x5A);
    frame
}

#[test]
fn given_an_ethernet_frame_for_the_station_when_it_arrives_then_the_station_hears_a_data_frame() {
    let mut w = joined();
    w.deliver(&ethernet(STATION, 3), master_time(10_000));
    let heard = hear_until(&mut w, 20_000);
    let mut frame = vec![0x08, 0x02, 2, 1];
    frame.extend(STATION);
    frame.extend(BSSID);
    frame.extend(OTHER);
    // The third frame of the access point.
    frame.extend([0x20, 0]);
    frame.extend([0xAA, 0xAA, 3, 0, 0, 0, 0x08, 0x06, 0x5A, 0x5A, 0x5A]);
    assert_eq!(heard, [frame]);
}

#[test]
fn given_frames_of_the_host_when_they_arrive_then_only_the_ones_for_the_station_go_out() {
    let reach = |w: &mut Wireless, frame: &[u8]| {
        w.deliver(frame, 0);
        hear_until(w, 50_000).len()
    };
    let to_joined = |frame: &[u8]| reach(&mut joined(), frame);
    let seen = [
        to_joined(&ethernet(STATION, 1500)),
        to_joined(&ethernet(EVERYBODY, 0)),
        to_joined(&ethernet(OTHER, 40)),
        to_joined(&ethernet(STATION, 1501)),
        to_joined(&ethernet(STATION, 40)[..13]),
        to_joined(&[]),
        reach(&mut on_air(), &ethernet(STATION, 40)),
    ];
    assert_eq!(seen, [1, 1, 0, 0, 0, 0, 0]);
}

/// The host has a frame for the station with a payload of each length, at microsecond `time`.
fn deliver_lengths(w: &mut Wireless, lengths: std::ops::Range<usize>, time: u64) {
    for length in lengths {
        w.deliver(&ethernet(STATION, length), master_time(time));
    }
}

#[test]
fn given_a_radio_that_is_off_when_70_frames_arrive_then_64_wait_and_go_out_in_order() {
    let mut w = joined();
    write(&mut w, W_POWERFORCE, 0x8001);
    deliver_lengths(&mut w, 0..70, 10_000);
    let off = hear_until(&mut w, 50_000).len();
    write(&mut w, W_POWERFORCE, 0x8000);
    // In parts, since the ring does not hold them all.
    let lengths: Vec<usize> = (51..=101)
        .flat_map(|ms| hear_until(&mut w, ms * 1000))
        .map(|frame| frame.len() - 32)
        .collect();
    assert_eq!((off, lengths), (0, (0..64).collect()));
}

#[test]
fn given_a_station_whose_ring_is_full_when_a_frame_waits_then_it_is_sent_8_times_and_dropped() {
    let mut w = joined();
    let write_cursor = w.get(W_RXBUF_WRCSR);
    write(&mut w, W_RXBUF_READCSR, write_cursor + 2);
    w.deliver(&ethernet(STATION, 40), 0);
    events_until(&mut w, 60_000);
    let lost = read(&mut w, 0x1B4);
    write(&mut w, W_RXBUF_READCSR, write_cursor);
    let later = hear_until(&mut w, 90_000).len();
    assert_eq!((lost, later), (8, 0));
}

#[test]
fn given_a_frame_that_was_not_acknowledged_when_it_goes_out_again_then_it_says_so() {
    let mut w = joined();
    let write_cursor = w.get(W_RXBUF_WRCSR);
    write(&mut w, W_RXBUF_READCSR, write_cursor + 2);
    w.deliver(&ethernet(STATION, 40), master_time(10_000));
    events_until(&mut w, 11_000);
    write(&mut w, W_RXBUF_READCSR, write_cursor);
    let heard = hear_until(&mut w, 90_000);
    // Retry and "from DS", and the sequence number of the first try.
    let seen: Vec<_> = heard.iter().map(|f| (f[1], f[22])).collect();
    assert_eq!(seen, [(0x0A, 0x20)]);
}

#[test]
fn given_a_frame_on_the_air_when_the_radio_goes_off_and_on_then_the_frame_comes_again() {
    let mut w = joined();
    w.deliver(&ethernet(STATION, 40), master_time(10_000));
    // The frame begins 50 us later, and its data 192 us after that.
    events_until(&mut w, 10_250);
    let coming = w.receiver.is_busy();
    write(&mut w, W_POWERFORCE, 0x8001);
    write(&mut w, W_POWERFORCE, 0x8000);
    let heard = hear_until(&mut w, 15_000).len();
    assert_eq!((coming, heard), (true, 1));
}

#[test]
fn given_two_frames_when_the_first_is_on_the_air_then_the_second_follows_it() {
    let mut w = joined();
    w.deliver(&ethernet(STATION, 1), master_time(10_000));
    events_until(&mut w, 10_250);
    w.deliver(&ethernet(STATION, 2), master_time(10_250));
    let lengths: Vec<usize> = hear_until(&mut w, 13_000).iter().map(Vec::len).collect();
    assert_eq!(lengths, [33, 34]);
}

#[test]
fn given_a_beacon_time_when_the_radio_listens_then_the_beacon_says_whether_frames_wait() {
    let mut w = joined();
    let quiet = hear_until(&mut w, BEACON + 5000);
    // The frame waits because the radio is off until shortly before the next beacon.
    write(&mut w, W_POWERFORCE, 0x8001);
    w.deliver(&ethernet(STATION, 40), master_time(2 * BEACON - 500));
    events_until(&mut w, 2 * BEACON - 400);
    write(&mut w, W_POWERFORCE, 0x8000);
    let waiting = hear_until(&mut w, 2 * BEACON + 10_000);
    let tim = |frame: &[u8]| frame[frame.len() - 6..].to_vec();
    assert_eq!((quiet.len(), quiet[0][0], waiting.len()), (1, 0x80, 2));
    assert_eq!(quiet[0][24..32], (BEACON + 192).to_le_bytes());
    assert_eq!(
        [tim(&quiet[0]), tim(&waiting[0])],
        [vec![5, 4, 0, 1, 0, 0], vec![5, 4, 0, 1, 0, 2]]
    );
    assert_eq!(waiting[1][0], 0x08);
}

#[test]
fn given_a_radio_that_is_off_when_a_beacon_is_due_then_it_is_lost_and_the_next_comes_in_time() {
    let mut w = on_air();
    write(&mut w, W_POWERFORCE, 0x8001);
    let off = hear_until(&mut w, BEACON + 5000).len();
    write(&mut w, W_POWERFORCE, 0x8000);
    let on = hear_until(&mut w, 2 * BEACON + 5000);
    assert_eq!((off, on.len()), (0, 1));
    assert_eq!(on[0][24..32], (2 * BEACON + 192).to_le_bytes());
}

/// Puts `frame` into the RAM behind a hardware header and sends it from the first slot at 2 Mbit/s.
fn send_from_ram(w: &mut Wireless, frame: &[u8]) {
    w.set_ram_half(8, 0x14);
    w.set_ram_half(10, frame.len() as u16 + 4);
    for (pair, at) in frame.chunks(2).zip((12..).step_by(2)) {
        w.set_ram_half(
            at,
            u16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]),
        );
    }
    write(w, W_TXBUF_LOC1, 0x8000);
    write(w, W_TXREQ_SET, 1);
}

#[test]
fn given_a_request_in_the_ram_when_the_station_sends_it_then_it_is_acknowledged_and_answered() {
    let mut w = on_air();
    send_from_ram(&mut w, &from_station(AUTHENTICATE, 0, OPEN));
    let events = events_until(&mut w, 10_000);
    let flags: Vec<u16> = events.iter().map(|&(_, flags)| flags).collect();
    // Sending, sent, receiving, received.
    assert_eq!(flags, [1 << 7, 1 << 1, 1 << 6, 1 << 0]);
    assert_eq!((w.ram_half(0), read(&mut w, W_TX_ERR_COUNT)), (1, 0));
    // The acknowledgement counts as a frame received, beside the answer.
    assert_eq!(read(&mut w, 0x1B6), 0x0200);
    assert_eq!(w.station(), Some(Station::Authenticated));
}

/// Whether a state with the access point changed by `change` is accepted at time 0.
fn accepted(change: impl Fn(&mut Wireless)) -> bool {
    let mut w = joined();
    change(&mut w);
    Checked::well_formed(&w, StateTimes::at(master_time(10_000)))
}

#[test]
fn given_an_access_point_that_cannot_be_when_the_state_is_checked_then_it_is_refused() {
    let seen = [
        accepted(|_| {}),
        accepted(|w| w.deliver(&ethernet(STATION, 4), master_time(10_000))),
        accepted(|w| w.deliver(&ethernet(STATION, 4), master_time(1 << 20))),
        accepted(|w| w.set_access_point(false, 0)),
        accepted(|w| {
            w.set_access_point(false, 0);
            w.set_access_point(true, master_time(1 << 20));
        }),
    ];
    assert_eq!(seen, [true, true, false, true, false]);
}
