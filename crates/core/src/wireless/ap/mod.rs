// SPDX-License-Identifier: Apache-2.0
//! The virtual access point (`docs/hw/access-point.md`): the one other sender on the air. It answers
//! the station's frames, hands its data to the host as Ethernet frames and sends the host's.
//!
//! Allocation: a frame is a `Vec`. One is made when a frame is sent, a few hundred times a second at
//! the radio's rate, never by a CPU's step or a memory access.

mod frames;

use super::Wireless;
use super::clock::{microseconds_at, near};
use super::frame::{HEADER_LEN, LONG_PREAMBLE, RETRY, View};
use super::receive::{LONGEST_FRAME, LONGEST_PHASE};
use frames::{Address, Code, Request};
use serde::{Deserialize, Serialize};

/// The network's name, the access point's address and the channel its frames name.
pub(crate) const SSID: &[u8] = b"ninge";
pub(crate) const BSSID: Address = [0x02, 0, 0, 0, 0, 0xFE];
// TODO(hw-unverified): whether a program insists on another channel, or needs more of the TIM and
// PS-Poll than this (`access-point.md`, "Unverified").
const CHANNEL: u8 = 1;
/// From one beacon to the next, in units of 1024 microseconds.
const BEACON_UNITS: u16 = 100;
const BEACON_INTERVAL: u64 = BEACON_UNITS as u64 * 1024;

/// The most frames that wait for the station, and for the host in one video frame.
const QUEUE_FRAMES: usize = 64;
const HOST_FRAMES: usize = 256;
/// Microseconds until a frame nobody acknowledged is sent again, and until the radio of a station
/// that does not listen is tried again.
const TRY_AGAIN: u64 = 1024;
/// How often it is sent again.
const TRIES_AGAIN: u8 = 7;
/// Microseconds the access point waits after another frame before it sends (`access-point.md`, "What
/// waits for the station").
const GAP: u64 = 50;
/// The sequence number is 12 bits.
const SEQUENCE_MASK: u16 = 0x0FFF;

/// How far the station has joined the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Station {
    /// No station is known.
    Unknown,
    /// A station has authenticated and is not in the network.
    Authenticated,
    /// A station is in the network, and data goes through.
    Associated,
}

/// The access point. Plain data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AccessPoint {
    station: Station,
    address: Address,
    /// Frames for the station, the next one first.
    queue: Vec<Vec<u8>>,
    /// How often the first of them went out in vain.
    tries: u8,
    /// The microsecond the first of them is sent; `None` when none waits, or while one is on the air.
    send_at: Option<u64>,
    beacon_at: u64,
    sequence: u16,
    /// The sequence control of the last frame the station sent here.
    heard: Option<u16>,
    /// Ethernet frames of the station for the host, from the video frame being run. Output, not
    /// state, so not saved (`access-point.md`, "Savestate").
    #[serde(skip)]
    for_host: Vec<Vec<u8>>,
}

impl AccessPoint {
    fn new(time: u64) -> Self {
        Self {
            station: Station::Unknown,
            address: [0; 6],
            queue: Vec::new(),
            tries: 0,
            send_at: None,
            beacon_at: time + BEACON_INTERVAL,
            sequence: 0,
            heard: None,
            for_host: Vec::new(),
        }
    }

    /// The microsecond of its next event.
    pub(super) fn due(&self) -> u64 {
        self.send_at
            .map_or(self.beacon_at, |at| at.min(self.beacon_at))
    }

    pub(super) fn well_formed(&self, now: u64) -> bool {
        near(self.beacon_at, now, BEACON_INTERVAL)
            && self
                .send_at
                .is_none_or(|at| near(at, now, LONGEST_PHASE + TRY_AGAIN))
            && self.tries <= TRIES_AGAIN
            && self.sequence & !SEQUENCE_MASK == 0
            && self.queue.len() <= QUEUE_FRAMES
            && self
                .queue
                .iter()
                .all(|frame| (HEADER_LEN..=LONGEST_FRAME).contains(&frame.len()))
    }

    /// Queues `frame` for the station; one that finds no room is lost.
    fn send(&mut self, mut frame: Vec<u8>, time: u64) {
        if self.queue.len() < QUEUE_FRAMES {
            self.number(&mut frame);
            self.queue.push(frame);
            self.send_at.get_or_insert(time + GAP);
        }
    }

    /// Puts the next sequence number in `frame`, above the four bits of the fragment number.
    fn number(&mut self, frame: &mut [u8]) {
        frame[HEADER_LEN - 2..HEADER_LEN].copy_from_slice(&(self.sequence << 4).to_le_bytes());
        self.sequence = (self.sequence + 1) & SEQUENCE_MASK;
    }

    /// The first waiting frame as it goes out: a later try says so.
    fn first(&self) -> Option<Vec<u8>> {
        let mut frame = self.queue.first()?.clone();
        if self.tries > 0 {
            frame[1] |= RETRY;
        }
        Some(frame)
    }

    /// The first waiting frame is done, sent or given up.
    fn done(&mut self) {
        if !self.queue.is_empty() {
            self.queue.remove(0);
        }
        self.tries = 0;
    }

    /// The station changes, and what waited for the one before does not matter any more.
    fn meet(&mut self, station: Station, address: Address) {
        self.station = station;
        self.address = address;
        self.queue.clear();
        self.tries = 0;
        self.send_at = None;
    }

    /// Answers `frame` of the station, whose end is at microsecond `time`.
    fn answer(&mut self, frame: &View<'_>, time: u64) {
        let from = frame.address_2();
        let known = self.station != Station::Unknown && from == self.address;
        let joined = known && self.station == Station::Associated;
        match frames::request(frame) {
            Some(Request::Probe) => self.send(frames::probe_response(from, time), time),
            Some(Request::Authenticate { open }) => {
                let status = if open {
                    self.meet(Station::Authenticated, from);
                    Code::Success
                } else {
                    Code::UnknownAlgorithm
                };
                self.send(frames::authentication(from, open, status), time);
            }
            Some(Request::Associate { .. }) if !known => {
                self.send(frames::deauthentication(from, Code::NotAuthenticated), time);
            }
            Some(Request::Associate { again, ours }) => {
                let status = if ours {
                    self.station = Station::Associated;
                    Code::Success
                } else {
                    Code::Refused
                };
                self.send(frames::association_response(from, again, status), time);
            }
            Some(Request::Disassociate) if known => self.meet(Station::Authenticated, from),
            Some(Request::Deauthenticate) if known => self.meet(Station::Unknown, from),
            Some(Request::Data(_) | Request::Unreadable) if !joined => {
                self.send(frames::deauthentication(from, Code::NotAssociated), time);
            }
            Some(Request::Data(ethernet)) if self.for_host.len() < HOST_FRAMES => {
                self.for_host.push(ethernet);
            }
            _ => {}
        }
    }
}

impl Wireless {
    /// Puts the access point on the air at master time `now`, or takes it off. One that is on
    /// already stays as it is.
    pub(crate) fn set_access_point(&mut self, on: bool, now: u64) {
        if on != self.access_point.is_some() {
            self.access_point = on.then(|| AccessPoint::new(microseconds_at(now)));
        }
    }

    /// How far the station has joined the access point's network, or `None` when it is off.
    pub fn station(&self) -> Option<Station> {
        self.access_point.as_ref().map(|ap| ap.station)
    }

    /// An Ethernet frame of the host arrives at master time `now`. It goes to the station if that
    /// is in the network and the frame is for it.
    pub(crate) fn deliver(&mut self, ethernet: &[u8], now: u64) {
        if let Some(ap) = &mut self.access_point
            && ap.station == Station::Associated
            && let Some(frame) = frames::data(ethernet, ap.address)
        {
            ap.send(frame, microseconds_at(now));
        }
    }

    /// The Ethernet frames the station sent in the video frame that ran last.
    pub(crate) fn for_host(&self) -> &[Vec<u8>] {
        self.access_point.as_ref().map_or(&[], |ap| &ap.for_host)
    }

    pub(crate) fn clear_for_host(&mut self) {
        if let Some(ap) = &mut self.access_point {
            ap.for_host.clear();
        }
    }

    /// The access point hears `bytes`, a frame of the station whose end is at microsecond `time`.
    /// Whether it acknowledges it.
    pub(super) fn air_hears(&mut self, bytes: &[u8], time: u64) -> bool {
        let Some(ap) = &mut self.access_point else {
            return false;
        };
        let frame = View(bytes);
        let ours = frame.address_1() == BSSID;
        // Another try of a frame that arrived: the station missed the acknowledgement.
        let known = ours && frame.is_another_try() && ap.heard == Some(frame.sequence());
        if ours {
            ap.heard = Some(frame.sequence());
        }
        if !known && (ours || frame.is_to_a_group()) {
            ap.answer(&frame, time);
        }
        ours
    }

    /// The air is free at microsecond `time`: what waits for the station goes out soon.
    pub(super) fn air_free(&mut self, time: u64) {
        if let Some(ap) = &mut self.access_point
            && !ap.queue.is_empty()
        {
            let soon = time + GAP;
            ap.send_at = Some(ap.send_at.map_or(soon, |at| at.min(soon)));
        }
    }

    /// A frame of the access point is over at microsecond `time`. One of the queue that went
    /// out in vain is sent again a little later, a few times.
    pub(super) fn air_sent(&mut self, queued: bool, received: bool, time: u64) {
        let Some(ap) = &mut self.access_point else {
            return;
        };
        if queued && (received || ap.tries == TRIES_AGAIN) {
            ap.done();
        } else if queued {
            ap.tries += 1;
            ap.send_at = Some(time + TRY_AGAIN);
            return;
        }
        self.air_free(time);
    }

    /// The access point's event: a beacon, or the first waiting frame.
    pub(super) fn air_step(&mut self) {
        let hears = self.can_hear();
        let Some(ap) = &mut self.access_point else {
            return;
        };
        let time = ap.due();
        let beacon = ap.beacon_at == time;
        let frame = if beacon {
            ap.beacon_at += BEACON_INTERVAL;
            let mut frame = frames::beacon(time + LONG_PREAMBLE, !ap.queue.is_empty());
            ap.number(&mut frame);
            Some(frame)
        } else {
            ap.send_at = None;
            ap.first()
        };
        match frame {
            // What was about to go out waits until this frame is over.
            Some(frame) if hears => {
                ap.send_at = None;
                self.receive(frame, !beacon, !beacon, time);
            }
            // The station's radio is off or busy. A beacon is lost, and a frame waits.
            _ if !ap.queue.is_empty() => {
                ap.send_at.get_or_insert(time + TRY_AGAIN);
            }
            _ => {}
        }
    }
}
