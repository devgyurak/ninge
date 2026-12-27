// SPDX-License-Identifier: Apache-2.0
//! The frames the access point sends, and what it reads in the station's
//! (`docs/hw/access-point.md`, "Frames" and "Data").

use super::{BEACON_UNITS, BSSID, CHANNEL, SSID};
use crate::wireless::frame::{ACK_BYTES, ACK_GAP, HEADER_LEN, LONG_PREAMBLE, View, byte_time};

/// An address of a station or a network.
pub(super) type Address = [u8; 6];
const EVERYBODY: Address = [0xFF; 6];

/// Frame control's first byte: the type in bits 2-3, the subtype in bits 4-7.
const ASSOCIATION_REQUEST: u8 = 0x00;
const ASSOCIATION_RESPONSE: u8 = 0x10;
const REASSOCIATION_REQUEST: u8 = 0x20;
const REASSOCIATION_RESPONSE: u8 = 0x30;
const PROBE_REQUEST: u8 = 0x40;
const PROBE_RESPONSE: u8 = 0x50;
const BEACON: u8 = 0x80;
const DISASSOCIATION: u8 = 0xA0;
const AUTHENTICATION: u8 = 0xB0;
const DEAUTHENTICATION: u8 = 0xC0;
const DATA: u8 = 0x08;
/// A data frame's type and the subtype bit of one without data.
const TYPE_AND_NO_DATA: u8 = 0b0100_1100;
/// Frame control's second byte: to the network behind the access point, from it, encrypted.
const TO_DS: u8 = 1 << 0;
const FROM_DS: u8 = 1 << 1;
const ENCRYPTED: u8 = 1 << 6;

/// The capability field: an access point's network.
const CAPABILITY: u16 = 1 << 0;
/// The elements of a management frame's body.
const ELEMENT_NAME: u8 = 0;
const ELEMENT_RATES: u8 = 1;
const ELEMENT_CHANNEL: u8 = 3;
const ELEMENT_TIM: u8 = 5;
/// 1 and 2 Mbit/s in units of 500 kbit/s; bit 7 marks a rate every station must know.
const RATES: [u8; 2] = [0x82, 0x84];
/// The only station's id, and the two bits a frame has set above it.
const ASSOCIATION_ID: u16 = 0xC001;

/// What a data frame's body starts with, before the Ethernet type (RFC 1042).
const SNAP: [u8; 6] = [0xAA, 0xAA, 0x03, 0, 0, 0];
/// An Ethernet header: two addresses and the type.
const ETHERNET_HEADER: usize = 14;
/// The largest payload of an Ethernet frame.
const ETHERNET_PAYLOAD: usize = 1500;

/// A status or reason code of 802.11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub(super) enum Code {
    Success = 0,
    Refused = 1,
    /// A station that is not associated sent data.
    NotAssociated = 7,
    /// A station that is not authenticated asked to be associated.
    NotAuthenticated = 9,
    UnknownAlgorithm = 13,
}

/// What a frame of the station asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Request {
    /// Who is there? With our name or none.
    Probe,
    Authenticate {
        open: bool,
    },
    Associate {
        again: bool,
        ours: bool,
    },
    Disassociate,
    Deauthenticate,
    /// An Ethernet frame for the network behind the access point.
    Data(Vec<u8>),
    /// Data that is no Ethernet frame.
    Unreadable,
}

/// What `frame` asks the access point for, if anything.
pub(super) fn request(frame: &View<'_>) -> Option<Request> {
    let [control, flags, ..] = *frame.0 else {
        return None;
    };
    if flags & ENCRYPTED != 0 {
        return None;
    }
    let body = frame.body();
    match control {
        PROBE_REQUEST => {
            let name = element(body, ELEMENT_NAME).unwrap_or(&[]);
            (name.is_empty() || name == SSID).then_some(Request::Probe)
        }
        AUTHENTICATION => match *body {
            // The algorithm, 0 for the open system, and the step, of which a station sends 1.
            [low, high, 1, 0, ..] => Some(Request::Authenticate {
                open: [low, high] == [0, 0],
            }),
            _ => None,
        },
        // The capability field and the listen interval come first, and in the second kind the address of
        // the access point the station leaves.
        ASSOCIATION_REQUEST => associate(body.get(4..)?, false),
        REASSOCIATION_REQUEST => associate(body.get(10..)?, true),
        DISASSOCIATION => Some(Request::Disassociate),
        DEAUTHENTICATION => Some(Request::Deauthenticate),
        _ if control & TYPE_AND_NO_DATA == DATA && flags & (TO_DS | FROM_DS) == TO_DS => {
            Some(ethernet_from(frame).map_or(Request::Unreadable, Request::Data))
        }
        _ => None,
    }
}

fn associate(elements: &[u8], again: bool) -> Option<Request> {
    let ours = element(elements, ELEMENT_NAME)? == SSID;
    Some(Request::Associate { again, ours })
}

/// The value of the first element `id` in `elements`: each is an id, a length and that many bytes.
fn element(mut elements: &[u8], id: u8) -> Option<&[u8]> {
    while let [found, length, rest @ ..] = elements {
        let (value, after) = rest.split_at_checked(usize::from(*length))?;
        if *found == id {
            return Some(value);
        }
        elements = after;
    }
    None
}

/// The Ethernet frame in a data frame of the station.
fn ethernet_from(frame: &View<'_>) -> Option<Vec<u8>> {
    let payload = frame.body().strip_prefix(&SNAP)?;
    if !(2..=2 + ETHERNET_PAYLOAD).contains(&payload.len()) {
        return None;
    }
    let mut ethernet = Vec::with_capacity(ETHERNET_HEADER + payload.len());
    ethernet.extend(frame.address_3());
    ethernet.extend(frame.address_2());
    ethernet.extend(payload);
    Some(ethernet)
}

/// The data frame that carries an Ethernet frame to `station`, or `None` if it is not for it or is
/// no Ethernet frame.
pub(super) fn data(ethernet: &[u8], station: Address) -> Option<Vec<u8>> {
    let (to, rest) = ethernet.split_first_chunk::<6>()?;
    let (from, rest) = rest.split_first_chunk::<6>()?;
    let ours = *to == station || to[0] & 1 != 0;
    let sized = (2..=2 + ETHERNET_PAYLOAD).contains(&rest.len());
    if !ours || !sized {
        return None;
    }
    let mut frame = header(DATA, FROM_DS, *to, *from);
    frame.extend(SNAP);
    frame.extend(rest);
    Some(frame)
}

/// The 24-byte header of a frame of the access point. The sequence number is put in when it is sent.
fn header(control: u8, flags: u8, to: Address, address_3: Address) -> Vec<u8> {
    // How long the medium stays taken after the frame: until its acknowledgement is over.
    let duration = if to[0] & 1 != 0 {
        0
    } else {
        (ACK_GAP + LONG_PREAMBLE + ACK_BYTES * byte_time(true)) as u16
    };
    let mut frame = Vec::with_capacity(HEADER_LEN);
    frame.extend([control, flags]);
    frame.extend(duration.to_le_bytes());
    frame.extend(to);
    frame.extend(BSSID);
    frame.extend(address_3);
    frame.extend([0, 0]);
    frame
}

fn management(control: u8, to: Address, fields: &[u16]) -> Vec<u8> {
    let mut frame = header(control, 0, to, BSSID);
    for field in fields {
        frame.extend(field.to_le_bytes());
    }
    frame
}

fn push_element(frame: &mut Vec<u8>, id: u8, value: &[u8]) {
    frame.extend([id, value.len() as u8]);
    frame.extend(value);
}

/// What a beacon and a probe response both say, at the access point's time `time`.
fn description(control: u8, to: Address, time: u64) -> Vec<u8> {
    let mut frame = management(control, to, &[]);
    frame.extend(time.to_le_bytes());
    frame.extend(BEACON_UNITS.to_le_bytes());
    frame.extend(CAPABILITY.to_le_bytes());
    push_element(&mut frame, ELEMENT_NAME, SSID);
    push_element(&mut frame, ELEMENT_RATES, &RATES);
    push_element(&mut frame, ELEMENT_CHANNEL, &[CHANNEL]);
    frame
}

/// A beacon; `waiting` when frames wait for the station.
pub(super) fn beacon(time: u64, waiting: bool) -> Vec<u8> {
    let mut frame = description(BEACON, EVERYBODY, time);
    // This beacon ends a period of one, no group frames wait, and bit 1 is station 1's.
    push_element(&mut frame, ELEMENT_TIM, &[0, 1, 0, u8::from(waiting) << 1]);
    frame
}

pub(super) fn probe_response(to: Address, time: u64) -> Vec<u8> {
    description(PROBE_RESPONSE, to, time)
}

pub(super) fn authentication(to: Address, open: bool, status: Code) -> Vec<u8> {
    management(AUTHENTICATION, to, &[u16::from(!open), 2, status as u16])
}

pub(super) fn association_response(to: Address, again: bool, status: Code) -> Vec<u8> {
    let control = if again {
        REASSOCIATION_RESPONSE
    } else {
        ASSOCIATION_RESPONSE
    };
    let id = if status == Code::Success {
        ASSOCIATION_ID
    } else {
        0
    };
    let mut frame = management(control, to, &[CAPABILITY, status as u16, id]);
    push_element(&mut frame, ELEMENT_RATES, &RATES);
    frame
}

pub(super) fn deauthentication(to: Address, reason: Code) -> Vec<u8> {
    management(DEAUTHENTICATION, to, &[reason as u16])
}
