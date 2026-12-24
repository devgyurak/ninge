// SPDX-License-Identifier: Apache-2.0
//! The local network: ARP, DHCP, which addresses are let out, and broken frames.

use super::super::is_public;
use super::*;
use proptest::prelude::*;
use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr, EthernetAddress};

/// A DHCP message of the console.
fn message(message_type: DhcpMessageType) -> DhcpRepr<'static> {
    DhcpRepr {
        message_type,
        transaction_id: 0x1234_5678,
        secs: 0,
        client_hardware_address: EthernetAddress(MAC),
        client_ip: Ipv4Addr::UNSPECIFIED,
        your_ip: Ipv4Addr::UNSPECIFIED,
        server_ip: Ipv4Addr::UNSPECIFIED,
        router: None,
        subnet_mask: None,
        relay_agent_ip: Ipv4Addr::UNSPECIFIED,
        broadcast: false,
        requested_ip: None,
        client_identifier: None,
        server_identifier: None,
        parameter_request_list: None,
        dns_servers: None,
        max_size: None,
        lease_duration: None,
        renew_duration: None,
        rebind_duration: None,
        additional_options: &[],
    }
}

/// The type of the answer to `asked`, the address it gives, and its router, mask and name server.
type Granted = (DhcpMessageType, Ipv4Addr, [Option<Ipv4Addr>; 3]);

fn ask(asked: &DhcpRepr<'_>) -> Option<Granted> {
    let mut bytes = vec![0; asked.buffer_len()];
    asked
        .emit(&mut DhcpPacket::new_unchecked(&mut bytes))
        .expect("the buffer has the message's length");
    let from = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 68);
    let to = SocketAddrV4::new(Ipv4Addr::BROADCAST, 67);
    let answers = arrived(&router(None).0.exchange(&[sent(from, to, &bytes)]));
    let (from, to, data) = answers.first()?;
    assert_eq!(*from, SocketAddrV4::new(ROUTER, 67));
    assert_eq!(*to, SocketAddrV4::new(Ipv4Addr::BROADCAST, 68));
    let packet = DhcpPacket::new_checked(data.as_slice()).expect("a DHCP message");
    let answer = DhcpRepr::parse(&packet).expect("a valid DHCP message");
    assert_eq!(answer.transaction_id, asked.transaction_id);
    assert_eq!(answer.client_hardware_address, EthernetAddress(MAC));
    assert_eq!(answer.server_identifier, Some(ROUTER));
    let name_server = answer.dns_servers.and_then(|list| list.first().copied());
    Some((
        answer.message_type,
        answer.your_ip,
        [answer.router, answer.subnet_mask, name_server],
    ))
}

const NETWORK: [Option<Ipv4Addr>; 3] = [
    Some(ROUTER),
    Some(Ipv4Addr::new(255, 255, 255, 0)),
    Some(ROUTER),
];

#[test]
fn given_a_console_without_an_address_when_it_discovers_then_it_is_offered_its_address() {
    let answer = ask(&message(DhcpMessageType::Discover));
    assert_eq!(answer, Some((DhcpMessageType::Offer, CONSOLE, NETWORK)));
}

#[test]
fn given_an_offer_when_the_console_requests_it_then_it_is_acknowledged() {
    let answer = ask(&DhcpRepr {
        requested_ip: Some(CONSOLE),
        server_identifier: Some(ROUTER),
        ..message(DhcpMessageType::Request)
    });
    assert_eq!(answer, Some((DhcpMessageType::Ack, CONSOLE, NETWORK)));
}

#[test]
fn given_an_address_in_use_when_the_console_renews_it_then_it_is_acknowledged() {
    let answer = ask(&DhcpRepr {
        client_ip: CONSOLE,
        ..message(DhcpMessageType::Request)
    });
    assert_eq!(answer, Some((DhcpMessageType::Ack, CONSOLE, NETWORK)));
}

#[test]
fn given_an_address_of_another_network_when_it_is_requested_then_it_is_refused() {
    let answer = ask(&DhcpRepr {
        requested_ip: Some(Ipv4Addr::new(192, 168, 0, 20)),
        ..message(DhcpMessageType::Request)
    });
    let refused = (DhcpMessageType::Nak, Ipv4Addr::UNSPECIFIED, [None; 3]);
    assert_eq!(answer, Some(refused));
}

#[test]
fn given_another_servers_offer_when_it_is_requested_then_this_one_says_nothing() {
    let answer = ask(&DhcpRepr {
        requested_ip: Some(CONSOLE),
        server_identifier: Some(Ipv4Addr::new(10, 0, 0, 9)),
        ..message(DhcpMessageType::Request)
    });
    assert_eq!(answer, None);
}

#[test]
fn given_an_address_when_it_is_released_then_nothing_is_answered() {
    assert_eq!(ask(&message(DhcpMessageType::Release)), None);
}

/// What the router answers to ARP for `target`.
fn who_has(target: Ipv4Addr) -> Vec<Vec<u8>> {
    let mut frame = [&[0xFF; 6][..], &MAC, &[8, 6, 0, 1, 8, 0, 6, 4, 0, 1], &MAC].concat();
    frame.extend(CONSOLE.octets());
    frame.extend([0; 6]);
    frame.extend(target.octets());
    router(None).0.exchange(&[frame])
}

#[test]
fn given_the_routers_address_when_it_is_asked_for_then_the_router_answers() {
    let mut expected = [&MAC[..], &ROUTER_MAC, &[8, 6, 0, 1, 8, 0, 6, 4, 0, 2]].concat();
    expected.extend(ROUTER_MAC);
    expected.extend(ROUTER.octets());
    expected.extend(MAC);
    expected.extend(CONSOLE.octets());
    assert_eq!(who_has(ROUTER), [expected]);
}

#[test]
fn given_the_consoles_own_address_when_it_checks_that_it_is_free_then_nobody_answers() {
    assert_eq!(who_has(CONSOLE), Vec::<Vec<u8>>::new());
    assert_eq!(who_has(Ipv4Addr::new(10, 0, 0, 9)), Vec::<Vec<u8>>::new());
}

/// The addresses of `list` that are public.
fn public(list: &[[u8; 4]]) -> Vec<[u8; 4]> {
    let is = |octets: &[u8; 4]| is_public(Ipv4Addr::from(*octets));
    list.iter().copied().filter(is).collect()
}

#[test]
fn given_addresses_of_the_host_and_its_network_when_they_are_judged_then_none_is_public() {
    let judged = public(&[
        [0, 0, 0, 0],
        [0, 1, 2, 3],
        [10, 0, 0, 1],
        [100, 64, 0, 1],
        [100, 127, 255, 255],
        [127, 0, 0, 1],
        [169, 254, 1, 1],
        [172, 16, 0, 1],
        [172, 31, 255, 255],
        [192, 168, 0, 1],
        [224, 0, 0, 1],
        [240, 0, 0, 1],
        [255, 255, 255, 255],
    ]);
    assert_eq!(judged, Vec::<[u8; 4]>::new());
}

#[test]
fn given_addresses_next_to_those_when_they_are_judged_then_all_are_public() {
    let list = [
        [1, 0, 0, 1],
        [11, 0, 0, 1],
        [100, 63, 0, 1],
        [100, 128, 0, 1],
        [172, 15, 0, 1],
        [172, 32, 0, 1],
        [192, 167, 0, 1],
        [223, 255, 255, 255],
    ];
    assert_eq!(public(&list), list);
}

/// The lengths at which a datagram cut short still opened a port.
fn cut_datagrams() -> Vec<usize> {
    let frame = sent(console(4000), FAR, b"ping");
    let opened = |length: &usize| {
        let mut nat = router(None).0;
        nat.exchange(&[frame[..*length].to_vec()]);
        nat.open() != (0, 0)
    };
    (0..frame.len()).filter(opened).collect()
}

#[test]
fn given_a_datagram_cut_short_when_it_is_sent_then_no_port_opens() {
    assert_eq!(cut_datagrams(), Vec::<usize>::new());
}

/// Whether a datagram opens a port after `change`, which also gets its header summed anew.
fn opens_after(change: impl Fn(&mut [u8])) -> bool {
    let mut frame = sent(console(4000), FAR, b"ping");
    change(&mut frame);
    let (mut nat, _) = router(None);
    nat.exchange(&[frame]);
    nat.open().1 == 1
}

#[test]
fn given_a_damaged_or_fragmented_datagram_when_it_is_sent_then_no_port_opens() {
    // The time to live without its checksum, the data, "more fragments" (and the header's
    // checksum lower by as much), and an unknown Ethernet type.
    assert!(!opens_after(|frame| frame[22] ^= 1));
    assert!(!opens_after(|frame| frame[45] ^= 1));
    assert!(!opens_after(|frame| {
        frame[20] = 0x60;
        frame[24] = frame[24].wrapping_sub(0x20);
    }));
    assert!(!opens_after(|frame| frame[13] = 0xDD));
    assert!(opens_after(|_| {}));
}

proptest! {
    #[test]
    fn given_any_bytes_when_they_are_sent_then_nothing_opens(
        body in prop::collection::vec(any::<u8>(), 0..200),
        kind in prop::sample::select(vec![[8u8, 0], [8, 6], [0x86, 0xDD]]),
    ) {
        let frame = [&ROUTER_MAC[..], &MAC, &kind, &body].concat();
        let (mut nat, _) = router(None);
        nat.exchange(&[body, frame]);
        prop_assert_eq!(nat.open(), (0, 0));
    }

    #[test]
    fn given_any_query_or_lease_bytes_when_they_are_sent_then_at_most_one_answer_comes(
        body in prop::collection::vec(any::<u8>(), 0..300),
        port in prop::sample::select(vec![53u16, 67]),
    ) {
        let (mut nat, _) = router(None);
        let answers = nat.exchange(&[sent(console(4000), SocketAddrV4::new(ROUTER, port), &body)]);
        prop_assert!(answers.len() <= 1);
    }
}
