// SPDX-License-Identifier: Apache-2.0
//! The name server (RFC 1035) on the host's own resolver, which knows addresses only: a query for
//! an IPv4 address is looked up, and one for any other record is answered with "no such record".

use super::{Host, wire};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::mpsc::{Receiver, TryRecvError};

/// The most lookups at once; a program asks again for one that was dropped.
const MAX_LOOKUPS: usize = 16;
/// The most addresses in an answer, so it always fits into the 512 bytes of a datagram.
const MAX_ADDRESSES: usize = 8;
/// How long a program may keep an answer, in seconds. The host's resolver does not say.
const TTL: u32 = 60;

const HEADER: usize = 12;
/// Record types and the Internet class.
const TYPE_A: u16 = 1;
const TYPE_ANY: u16 = 255;
const CLASS_IN: u16 = 1;
/// The longest name in text form.
const MAX_NAME: usize = 253;

/// The outcome of a query, as the header's response code.
#[derive(Clone, Copy)]
enum Code {
    Ok = 0,
    BadQuery = 1,
    Failed = 2,
    NotSupported = 4,
}

/// A query with one question.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Query {
    /// The header's identifier and flags.
    id: [u8; 2],
    flags: u8,
    /// The question as it was asked: the answer repeats it.
    question: Vec<u8>,
    name: String,
    kind: u16,
    class: u16,
}

impl Query {
    /// Reads a query. `None` for one that is not a single plain question.
    fn read(data: &[u8]) -> Option<Self> {
        let header = data.get(..HEADER)?;
        let (mut at, mut name) = (HEADER, String::new());
        // One question, and the name as labels of a length and its characters, up to an empty one.
        // A length over 63 is a pointer, which a first name has nothing to point to with.
        if header[4..6] != [0, 1] {
            return None;
        }
        loop {
            let length = usize::from(*data.get(at)?);
            let label = data.get(at + 1..at + 1 + length)?;
            at += 1 + length;
            if length == 0 {
                break;
            }
            // A dot or a control character inside a label would become another name in text.
            let plain = label.iter().all(|c| c.is_ascii_graphic() && *c != b'.');
            if length > 63 || !plain {
                return None;
            }
            if !name.is_empty() {
                name.push('.');
            }
            name.extend(label.iter().copied().map(char::from));
        }
        let end = data.get(at..at + 4)?;
        (name.len() <= MAX_NAME).then(|| Self {
            id: [header[0], header[1]],
            flags: header[2],
            question: data[HEADER..at + 4].to_vec(),
            name,
            kind: u16::from_be_bytes([end[0], end[1]]),
            class: u16::from_be_bytes([end[2], end[3]]),
        })
    }

    /// Whether the resolver can answer it.
    fn asks_for_address(&self) -> bool {
        self.class == CLASS_IN && matches!(self.kind, TYPE_A | TYPE_ANY) && !self.name.is_empty()
    }

    /// The answer with `code` and `addresses`.
    fn answer(&self, code: Code, addresses: &[Ipv4Addr]) -> Vec<u8> {
        let shown = &addresses[..addresses.len().min(MAX_ADDRESSES)];
        let mut answer = head(self.id, self.flags, code, 1, shown.len() as u8);
        answer.extend(&self.question);
        for address in shown {
            // The name is a pointer to the question's.
            answer.extend([0xC0, HEADER as u8]);
            answer.extend(TYPE_A.to_be_bytes());
            answer.extend(CLASS_IN.to_be_bytes());
            answer.extend(TTL.to_be_bytes());
            answer.extend([0, 4]);
            answer.extend(address.octets());
        }
        answer
    }
}

/// An answer's header: the query's operation and "recursion desired" are repeated, and recursion is
/// available.
fn head(id: [u8; 2], flags: u8, code: Code, questions: u8, answers: u8) -> Vec<u8> {
    let response = 0x80 | (flags & 0x79);
    let rest = [
        response,
        0x80 | code as u8,
        0,
        questions,
        0,
        answers,
        0,
        0,
        0,
        0,
    ];
    [&id[..], &rest].concat()
}

/// A query whose lookup has not come back yet.
struct Lookup {
    mac: [u8; 6],
    from: SocketAddrV4,
    query: Query,
    result: Receiver<io::Result<Vec<Ipv4Addr>>>,
}

/// The lookups on their way.
#[derive(Default)]
pub struct Lookups(Vec<Lookup>);

impl Lookups {
    /// Takes the query `data` from the console: begins a lookup, or returns the frame that answers
    /// it when there is nothing to look up.
    pub fn ask<H: Host>(
        &mut self,
        host: &mut H,
        mac: [u8; 6],
        from: SocketAddrV4,
        data: &[u8],
    ) -> Option<Vec<u8>> {
        // Not a query at all: an answer, or too short to have an identifier.
        if data.len() < HEADER || data[2] & 0x80 != 0 {
            return None;
        }
        let refused = |code| head([data[0], data[1]], data[2], code, 0, 0);
        if data[2] & 0x78 != 0 {
            return reply(mac, from, &refused(Code::NotSupported));
        }
        let Some(query) = Query::read(data) else {
            return reply(mac, from, &refused(Code::BadQuery));
        };
        if !query.asks_for_address() {
            return reply(mac, from, &query.answer(Code::Ok, &[]));
        }
        // A program that hears nothing asks again; the first lookup is still on its way.
        let asked = |lookup: &Lookup| lookup.from == from && lookup.query == query;
        if self.0.len() < MAX_LOOKUPS && !self.0.iter().any(asked) {
            let result = host.look_up(&query.name);
            self.0.push(Lookup {
                mac,
                from,
                query,
                result,
            });
        }
        None
    }

    /// Adds the answers of the lookups that came back to `arriving`.
    pub fn poll(&mut self, arriving: &mut Vec<Vec<u8>>) {
        self.0.retain(|lookup| {
            let answer = match lookup.result.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(Ok(addresses)) => lookup.query.answer(Code::Ok, &addresses),
                // The resolver does not say whether the name is unknown or could not be asked for.
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    lookup.query.answer(Code::Failed, &[])
                }
            };
            arriving.extend(reply(lookup.mac, lookup.from, &answer));
            false
        });
    }
}

fn reply(mac: [u8; 6], to: SocketAddrV4, answer: &[u8]) -> Option<Vec<u8>> {
    let server = SocketAddrV4::new(super::ROUTER, super::DNS_PORT);
    wire::datagram(mac, server, to, answer)
}
