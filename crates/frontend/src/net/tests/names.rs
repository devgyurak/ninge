// SPDX-License-Identifier: Apache-2.0
//! Name queries: the host's resolver, and a name server given instead.

use super::*;

const SERVER: SocketAddrV4 = SocketAddrV4::new(ROUTER, 53);
/// The question `echo.test`, without its type and class.
const NAME: &[u8] = b"\x04echo\x04test\0";

/// A query with the identifier 0102h and "recursion desired".
fn query(question: &[u8], kind: u16) -> Vec<u8> {
    let header = [1, 2, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    [&header[..], question, &kind.to_be_bytes(), &[0, 1]].concat()
}

/// The data of the one answer to `data`, `None` without one.
fn answer(nat: &mut Nat<Shared<World>>, data: &[u8]) -> Option<Vec<u8>> {
    let mut answers = arrived(&nat.exchange(&[sent(console(4000), SERVER, data)]));
    assert!(answers.len() <= 1);
    let (from, to, data) = answers.pop()?;
    assert_eq!((from, to), (SERVER, console(4000)));
    Some(data)
}

/// The answer to `echo.test` once the host's lookup gave `result`.
fn looked_up(result: io::Result<Vec<Ipv4Addr>>) -> Vec<u8> {
    let (mut nat, world) = router(None);
    assert_eq!(answer(&mut nat, &query(NAME, 1)), None);
    let (name, sender) = world.get().names.remove(0);
    assert_eq!(name, "echo.test");
    sender.send(result).expect("the router waits");
    arrived(&nat.exchange(&[])).remove(0).2
}

#[test]
fn given_a_known_name_when_its_address_is_asked_for_then_the_answer_has_it() {
    let mut expected = query(NAME, 1);
    // A response with recursion available, and one answer.
    expected[2..8].copy_from_slice(&[0x81, 0x80, 0, 1, 0, 1]);
    expected.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, 7]);
    assert_eq!(looked_up(Ok(vec![*FAR.ip()])), expected);
}

#[test]
fn given_more_addresses_than_fit_when_a_name_is_looked_up_then_the_answer_has_eight() {
    let answer = looked_up(Ok(vec![*FAR.ip(); 20]));
    assert_eq!(answer[7], 8);
    assert_eq!(answer.len(), query(NAME, 1).len() + 8 * 16);
}

#[test]
fn given_a_lookup_that_fails_when_it_comes_back_then_the_answer_says_so() {
    let mut expected = query(NAME, 1);
    expected[2..4].copy_from_slice(&[0x81, 0x82]);
    assert_eq!(
        looked_up(Err(io::ErrorKind::NotFound.into())),
        expected.as_slice()
    );
}

#[test]
fn given_a_lookup_that_is_lost_when_the_router_looks_then_the_answer_says_it_failed() {
    let (mut nat, world) = router(None);
    answer(&mut nat, &query(NAME, 1));
    world.get().names.clear();
    let answers = arrived(&nat.exchange(&[]));
    assert_eq!(answers[0].2[3], 0x82);
}

#[test]
fn given_a_query_on_its_way_when_it_is_repeated_then_the_host_is_asked_once() {
    let (mut nat, world) = router(None);
    answer(&mut nat, &query(NAME, 1));
    answer(&mut nat, &query(NAME, 1));
    assert_eq!(world.get().names.len(), 1);
}

#[test]
fn given_many_queries_when_none_has_come_back_then_only_so_many_are_on_their_way() {
    let (mut nat, world) = router(None);
    let frames: Vec<_> = (0..20)
        .map(|port| sent(console(4000 + port), SERVER, &query(NAME, 1)))
        .collect();
    nat.exchange(&frames);
    assert_eq!(world.get().names.len(), 16);
}

#[test]
fn given_another_kind_of_record_when_it_is_asked_for_then_there_is_none_and_no_lookup() {
    let (mut nat, world) = router(None);
    // An IPv6 address.
    let asked = query(NAME, 28);
    let mut expected = asked.clone();
    expected[2..4].copy_from_slice(&[0x81, 0x80]);
    assert_eq!(answer(&mut nat, &asked), Some(expected));
    assert_eq!(world.get().names.len(), 0);
}

/// The response code to each query that is not one plain question; 255 for no answer.
fn codes(queries: &[Vec<u8>]) -> Vec<u8> {
    let (mut nat, world) = router(None);
    let codes = queries
        .iter()
        .map(|data| answer(&mut nat, data).map_or(255, |answer| answer[3] & 0xF))
        .collect();
    assert_eq!(world.get().names.len(), 0);
    codes
}

#[test]
fn given_queries_that_are_no_plain_question_when_they_are_sent_then_they_are_refused() {
    let with = |at: usize, value: u8| {
        let mut data = query(NAME, 1);
        data[at] = value;
        data
    };
    let long = [&[63u8][..], &[b'a'; 63]].concat().repeat(4);
    let refused = codes(&[
        // Two questions, a dot in a label, a pointer, a name too long, a question cut short.
        with(5, 2),
        with(14, b'.'),
        with(12, 0xC0),
        query(&[&long[..], &[0]].concat(), 1),
        query(NAME, 1)[..20].to_vec(),
        // Another operation.
        with(2, 0x11),
        // An answer, and less than a header.
        with(2, 0x81),
        vec![0; 11],
    ]);
    assert_eq!(refused, [1, 1, 1, 1, 1, 4, 255, 255]);
}

#[test]
fn given_a_name_server_when_a_query_is_sent_then_it_goes_there_and_the_router_answers() {
    let server = Ipv4Addr::new(192, 0, 2, 53);
    let (mut nat, world) = router(Some(server));
    assert_eq!(answer(&mut nat, b"any query"), None);
    let there = SocketAddrV4::new(server, 53);
    assert_eq!(world.get().sent, [(b"any query".to_vec(), there)]);
    world
        .get()
        .arriving
        .push_back((b"its answer".to_vec(), there));
    let answers = arrived(&nat.exchange(&[]));
    assert_eq!(answers, [(SERVER, console(4000), b"its answer".to_vec())]);
}
