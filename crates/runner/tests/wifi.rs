// SPDX-License-Identifier: Apache-2.0
//! The wireless ROM (`testroms/wifi/`): a DSWiFi program that joins the virtual access point with
//! the firmware's settings, gets an address by DHCP, looks up a name, and exchanges `ping` over
//! UDP and TCP (`docs/hw/wireless.md`, `docs/hw/access-point.md`).
//!
//! No test touches a real network. The other side is [`Network`], a script that answers from the
//! frame it is given: a DHCP server, ARP, a name server that knows `echo.test`, and an echo service on
//! UDP port 7. It refuses every TCP connection; TCP to the end is the frontend's to test, where the
//! real other side lives. The layouts are those of RFC 791, 768, 793, 826, 2131 and 1035.

use ninge_core::{Input, Machine, Station};
use ninge_runner::log::InputLog;
use ninge_runner::{load_rom_file, testrom_path};
use std::collections::BTreeMap;

/// Screen block 31 of engine A's BG window, and the cells in a map row.
const MAP: u32 = 0x0600_F800;
const ROW_CELLS: u32 = 32;
/// Enough for every step: the ROM is done after about half of it.
const FRAMES: u32 = 60;

/// The network's own machine, and the console's address.
const SERVER_MAC: [u8; 6] = [0x02, 0, 0, 0, 0, 0xFF];
const SERVER: [u8; 4] = [10, 0, 0, 1];
const CONSOLE: [u8; 4] = [10, 0, 0, 2];

/// Ethernet types, IP protocols and UDP ports.
const IPV4: [u8; 2] = [0x08, 0x00];
const ARP: [u8; 2] = [0x08, 0x06];
const TCP: u8 = 6;
const UDP: u8 = 17;
const ECHO: u16 = 7;
const DNS: u16 = 53;
const DHCP: u16 = 67;

fn be16(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// The Internet checksum of `parts` one after another, each of an even length but the last.
fn checksum(parts: &[&[u8]]) -> [u8; 2] {
    let sum: u32 = parts
        .iter()
        .flat_map(|part| part.chunks(2))
        .map(|pair| u32::from(u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)])))
        .sum();
    let folded = (sum & 0xFFFF) + (sum >> 16);
    (!((folded & 0xFFFF) + (folded >> 16)) as u16).to_be_bytes()
}

/// An IPv4 packet from the server to `to`, in an Ethernet frame for the console with address `mac`.
fn packet(mac: &[u8], to: [u8; 4], protocol: u8, payload: &[u8]) -> Vec<u8> {
    let length = (20 + payload.len() as u16).to_be_bytes();
    let mut header = vec![
        0x45, 0, length[0], length[1], 0, 0, 0, 0, 64, protocol, 0, 0,
    ];
    header.extend(SERVER);
    header.extend(to);
    let sum = checksum(&[&header]);
    header[10..12].copy_from_slice(&sum);
    [mac, &SERVER_MAC, &IPV4, &header, payload].concat()
}

/// A UDP datagram without a checksum, which 0 says.
fn datagram(from: u16, to: u16, data: &[u8]) -> Vec<u8> {
    let length = 8 + data.len() as u16;
    [from, to, length, 0]
        .iter()
        .flat_map(|field| field.to_be_bytes())
        .chain(data.iter().copied())
        .collect()
}

/// The DHCP answer to `request`: an offer to a discover, an acknowledgement to a request.
fn dhcp(request: &[u8]) -> Vec<u8> {
    let kind = request[240..]
        .windows(3)
        .find(|option| option[..2] == [53, 1])
        .map_or(0, |option| option[2]);
    let mut answer = request[..240].to_vec();
    answer[0] = 2;
    answer[16..20].copy_from_slice(&CONSOLE);
    answer.extend([53, 1, if kind == 1 { 2 } else { 5 }]);
    answer.extend([54, 4].into_iter().chain(SERVER));
    answer.extend([51, 4, 0, 1, 0, 0]);
    answer.extend([1, 4, 255, 255, 255, 0]);
    answer.extend([3, 4].into_iter().chain(SERVER));
    answer.extend([6, 4].into_iter().chain(SERVER));
    answer.push(255);
    answer
}

/// The answer to a name query: the server's address for `echo.test`, else that there is no such name.
fn dns(query: &[u8]) -> Vec<u8> {
    let known = query[12..].starts_with(b"\x04echo\x04test\0\0\x01");
    let mut answer = query.to_vec();
    answer[2..4].copy_from_slice(if known { &[0x81, 0x80] } else { &[0x81, 0x83] });
    let record = [0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4];
    answer[7] = u8::from(known);
    answer.extend(record.into_iter().chain(SERVER).filter(|_| known));
    answer
}

/// The refusal of the TCP segment `segment` from the console.
fn refusal(segment: &[u8]) -> Vec<u8> {
    let next = u32::from_be_bytes([segment[4], segment[5], segment[6], segment[7]]).wrapping_add(1);
    let mut answer = [&segment[2..4], &segment[..2], &[0; 4]].concat();
    answer.extend(next.to_be_bytes());
    // Five words of header, RST and ACK.
    answer.extend([0x50, 0x14, 0, 0, 0, 0, 0, 0]);
    let pseudo = [&SERVER[..], &CONSOLE, &[0, TCP, 0, 20]].concat();
    let sum = checksum(&[&pseudo, &answer]);
    answer[16..18].copy_from_slice(&sum);
    answer
}

/// What the network answers to an IPv4 packet for it.
fn ipv4(mac: &[u8], ip: &[u8]) -> Option<Vec<u8>> {
    let payload = &ip[20..usize::from(be16(ip, 2))];
    let (from, to) = (be16(payload, 0), be16(payload, 2));
    let udp =
        |to_address, data: Vec<u8>| Some(packet(mac, to_address, UDP, &datagram(to, from, &data)));
    match (ip[9], to) {
        (UDP, DHCP) => udp([255; 4], dhcp(&payload[8..])),
        (UDP, DNS) => udp(CONSOLE, dns(&payload[8..])),
        (UDP, ECHO) => udp(CONSOLE, payload[8..].to_vec()),
        (TCP, _) => Some(packet(mac, CONSOLE, TCP, &refusal(payload))),
        _ => None,
    }
}

/// What the network answers to an Ethernet frame of the console, if anything.
fn answer(frame: &[u8]) -> Option<Vec<u8>> {
    let mac = &frame[6..12];
    let body = &frame[14..];
    match [frame[12], frame[13]] {
        IPV4 => ipv4(mac, body),
        // A request for the server's address.
        ARP if body[7] == 1 && body[24..28] == SERVER => {
            let mut arp = [mac, &SERVER_MAC, &ARP, &body[..7], &[2]].concat();
            arp.extend(SERVER_MAC);
            arp.extend(SERVER);
            arp.extend(&body[8..18]);
            Some(arp)
        }
        _ => None,
    }
}

/// What a run gave: the machine at its end and every frame the network sent, by the video frame
/// it arrived before.
struct Run {
    machine: Machine,
    arrivals: BTreeMap<u32, Vec<Vec<u8>>>,
}

fn booted(access_point: bool) -> Machine {
    let rom = load_rom_file(&testrom_path("wifi")).expect("wifi ROM is built");
    let mut machine = Machine::new();
    machine.load_rom(rom).expect("wifi ROM has a valid header");
    machine.set_access_point(access_point);
    machine
}

/// Runs the ROM with the network behind the access point. What it answers arrives a frame later.
fn run() -> Run {
    let mut machine = booted(true);
    let mut arrivals = BTreeMap::new();
    for number in 1..=FRAMES {
        let answers: Vec<_> = machine
            .network_frames()
            .iter()
            .filter_map(|frame| answer(frame))
            .collect();
        answers
            .iter()
            .for_each(|frame| machine.receive_network_frame(frame));
        if !answers.is_empty() {
            arrivals.insert(number, answers);
        }
        machine.run_frame(Input::new());
    }
    Run { machine, arrivals }
}

/// Runs the ROM on `log`, with the access point on or off.
fn replay(log: &InputLog, access_point: bool) -> Machine {
    let mut machine = booted(access_point);
    (0..FRAMES).for_each(|_| log.run_frame(&mut machine));
    machine
}

/// The first `count` rows of the console as text.
fn rows(machine: &Machine, count: u32) -> Vec<String> {
    let cell = |row: u32, column: u32| {
        let at = MAP + (row * ROW_CELLS + column) * 2;
        let entry = machine.inspect().arm9_peek16(at);
        char::from_u32(u32::from(entry & 0x3FF) + 32).unwrap_or('?')
    };
    (0..count)
        .map(|row| (0..ROW_CELLS).map(|column| cell(row, column)).collect())
        .map(|text: String| text.trim_end().to_string())
        .collect()
}

#[test]
fn given_a_network_when_the_wifi_rom_runs_then_each_step_prints_what_the_network_answered() {
    let machine = run().machine;
    assert_eq!(machine.station(), Some(Station::Associated));
    assert_eq!(
        rows(&machine, 8),
        [
            "init: ok",
            "join: ok",
            "address: 10.0.0.2",
            "name: 10.0.0.1",
            "udp: ping",
            "tcp: refused",
            "done",
            ""
        ]
    );
}

#[test]
fn given_the_frames_of_a_run_when_they_are_replayed_from_a_log_then_the_state_is_the_same() {
    let Run { machine, arrivals } = run();
    let replayed = replay(&InputLog::default().with_arrivals(arrivals), true);
    assert!(machine.save_state() == replayed.save_state());
}

#[test]
fn given_no_access_point_when_the_wifi_rom_runs_then_it_starts_and_finds_nothing() {
    let machine = replay(&InputLog::default(), false);
    let joined = rows(&machine, 2)[1] == "join: ok";
    assert_eq!(
        (rows(&machine, 1), joined),
        (vec!["init: ok".into()], false)
    );
    assert_eq!(machine.network_frames(), Vec::<Vec<u8>>::new());
}
