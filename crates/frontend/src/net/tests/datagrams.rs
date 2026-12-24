// SPDX-License-Identifier: Apache-2.0
//! UDP between the console and the addresses it can reach.

use super::*;

const OTHER: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 1), 9);

/// A router whose console wrote `ping` from port 4000 to [`FAR`].
fn pinged() -> (Nat<Shared<World>>, Shared<World>) {
    let (mut nat, world) = router(None);
    assert_eq!(
        nat.exchange(&[sent(console(4000), FAR, b"ping")]),
        Vec::<Vec<u8>>::new()
    );
    (nat, world)
}

fn arrive(world: &Shared<World>, data: &[u8], from: SocketAddrV4) {
    world.get().arriving.push_back((data.to_vec(), from));
}

#[test]
fn given_a_public_address_when_a_datagram_is_sent_then_the_host_sends_it_on() {
    let (nat, world) = pinged();
    assert_eq!(world.get().sent, [(b"ping".to_vec(), FAR)]);
    assert_eq!(nat.open(), (0, 1));
}

#[test]
fn given_a_peer_when_it_answers_then_the_console_gets_it_at_its_port() {
    let (mut nat, world) = pinged();
    arrive(&world, b"pong", FAR);
    let answers = arrived(&nat.exchange(&[]));
    assert_eq!(answers, [(FAR, console(4000), b"pong".to_vec())]);
}

#[test]
fn given_a_stranger_when_it_writes_to_the_port_then_nothing_arrives() {
    let (mut nat, world) = pinged();
    arrive(&world, b"hello", OTHER);
    arrive(&world, b"hello", SocketAddrV4::new(*FAR.ip(), 8));
    assert_eq!(nat.exchange(&[]), Vec::<Vec<u8>>::new());
}

#[test]
fn given_one_port_when_it_writes_to_two_peers_then_both_see_the_same_socket() {
    let (mut nat, world) = pinged();
    nat.exchange(&[sent(console(4000), OTHER, b"ping")]);
    assert_eq!(world.get().sockets, 1);
    nat.exchange(&[sent(console(4001), OTHER, b"ping")]);
    assert_eq!(world.get().sockets, 2);
}

#[test]
fn given_addresses_that_are_not_let_out_when_datagrams_are_sent_then_nothing_leaves() {
    let (mut nat, world) = router(None);
    let to = |octets: [u8; 4], port| {
        let to = SocketAddrV4::new(Ipv4Addr::from(octets), port);
        sent(console(4000), to, b"ping")
    };
    nat.exchange(&[
        to([127, 0, 0, 1], 53),
        to([169, 254, 0, 1], 53),
        to([10, 0, 0, 1], 7),
        to([10, 0, 0, 255], 7),
        to([255, 255, 255, 255], 7),
    ]);
    assert_eq!(world.get().sockets, 0);
}

#[test]
fn given_another_source_address_when_a_datagram_is_sent_then_nothing_leaves() {
    let (mut nat, world) = router(None);
    let from = SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, 3), 4000);
    nat.exchange(&[sent(from, FAR, b"ping")]);
    assert_eq!(world.get().sockets, 0);
}

#[test]
fn given_a_datagram_longer_than_a_frame_when_it_arrives_then_it_is_dropped_whole() {
    let (mut nat, world) = pinged();
    arrive(&world, &[7; 1473], FAR);
    arrive(&world, &[8; 1472], FAR);
    let answers = arrived(&nat.exchange(&[]));
    assert_eq!(answers, [(FAR, console(4000), vec![8; 1472])]);
}

#[test]
fn given_a_flood_when_it_arrives_then_each_video_frame_takes_a_part_of_it() {
    let (mut nat, world) = pinged();
    flood(&world, 20);
    assert_eq!(nat.exchange(&[]).len(), 16);
    assert_eq!(nat.exchange(&[]).len(), 4);
}

/// `count` datagrams from [`FAR`].
fn flood(world: &Shared<World>, count: u8) {
    (0..count).for_each(|number| arrive(world, &[number], FAR));
}

/// Lets `frames` video frames pass.
fn wait(nat: &mut Nat<Shared<World>>, frames: u32) {
    (0..frames).for_each(|_| drop(nat.exchange(&[])));
}

#[test]
fn given_a_port_when_it_is_quiet_for_two_minutes_then_it_closes() {
    let (mut nat, _) = pinged();
    // 120 s are 7179.1 frames of 16.715 ms.
    wait(&mut nat, 7178);
    assert_eq!(nat.open(), (0, 1));
    wait(&mut nat, 3);
    assert_eq!(nat.open(), (0, 0));
}

#[test]
fn given_every_port_in_use_when_one_more_opens_then_the_quietest_closes() {
    let (mut nat, world) = router(None);
    nat.exchange(&[sent(console(5000), FAR, b"first")]);
    nat.exchange(&[]);
    let frames: Vec<_> = (0..32)
        .map(|port| sent(console(4000 + port), FAR, b"ping"))
        .collect();
    nat.exchange(&frames);
    assert_eq!(nat.open(), (0, 32));
    assert_eq!(world.get().sockets, 33);
    // The first port was the quietest: writing from it again needs a new socket.
    nat.exchange(&[sent(console(5000), FAR, b"again")]);
    assert_eq!(world.get().sockets, 34);
}

#[test]
fn given_a_host_without_sockets_when_a_datagram_is_sent_then_it_is_lost() {
    let (mut nat, world) = router(None);
    world.get().no_sockets = true;
    nat.exchange(&[sent(console(4000), FAR, b"ping")]);
    assert_eq!(nat.open(), (0, 0));
}

#[test]
fn given_a_busy_port_when_another_has_an_answer_too_then_the_next_turn_is_its() {
    let (mut nat, world) = pinged();
    nat.exchange(&[sent(console(5000), FAR, b"ping")]);
    flood(&world, 40);
    let ports = |nat: &mut Nat<Shared<World>>| {
        let mut ports: Vec<_> = arrived(&nat.exchange(&[]))
            .iter()
            .map(|(_, to, _)| to.port())
            .collect();
        ports.dedup();
        ports
    };
    let turns = [ports(&mut nat), ports(&mut nat), ports(&mut nat)];
    assert_eq!(turns, [[4000], [5000], [4000]]);
}

#[test]
fn given_the_hosts_own_address_when_the_console_writes_to_it_then_nothing_leaves() {
    let (mut nat, world) = router(None);
    world.get().own = Some(*HOME.ip());
    nat.exchange(&[sent(console(4000), HOME, b"ping")]);
    assert_eq!(world.get().sockets, 0);
}

#[test]
fn given_a_server_at_home_when_the_console_writes_to_it_then_a_socket_opens_for_it() {
    let (mut nat, world) = router(None);
    nat.exchange(&[sent(console(4000), HOME, b"ping")]);
    assert_eq!(world.get().sockets, 1);
}
