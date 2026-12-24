// SPDX-License-Identifier: Apache-2.0
//! Receiving frames (`docs/hw/wireless.md`, "Receive"): which frame the radio hears, the ring in the
//! RAM it goes to, the acknowledgement the hardware answers with and the statistics.

use super::Wireless;
use super::clock::near;
use super::frame::{
    ACK_BYTES, ACK_GAP, CHECK_BYTES, HEADER_LEN, Kind, LONG_PREAMBLE, View, byte_time,
};
use super::registers::{
    W_BSSID, W_MACADDR, W_RF_PINS, W_RF_STATUS, W_RX_COUNT, W_RX_LEN_CROP, W_RXBUF_READCSR,
    W_RXBUF_WRCSR, W_RXCNT, W_RXFILTER, W_RXSTAT_INC_IE, W_RXSTAT_INC_IF, W_RXSTAT_OVF_IE,
};
use super::transmit::HALF;
use serde::{Deserialize, Serialize};

/// W_IF bits 0, 2, 4 and 6: a frame is in the ring, a statistic went up, one reached 80h, a frame's
/// data started.
const IRQ_RECEIVED: u16 = 1 << 0;
const IRQ_STATISTIC: u16 = 1 << 2;
pub(super) const IRQ_STATISTICS_HALF: u16 = 1 << 4;
const IRQ_RECEIVING: u16 = 1 << 6;

/// W_RXCNT bit 15: received frames go to the ring.
const RECEIVE_ON: u16 = 1 << 15;
/// W_RXFILTER bits 0 and 8: group frames of any network, and frames with no body.
const ANY_NETWORK: u16 = 1 << 0;
const EMPTY_FRAMES: u16 = 1 << 8;

/// Bytes of the header the hardware writes before a frame.
const RING_HEADER: u16 = 12;
/// Its first halfword: bit 4 is always set, bit 15 when the frame is of W_BSSID's network.
const FLAG_ALWAYS: u16 = 1 << 4;
const FLAG_NETWORK: u16 = 1 << 15;
/// Its second halfword of a frame that is not encrypted.
const RING_PLAIN: u16 = 0x0040;
/// Its last halfword, the highest and lowest signal strength.
// TODO(hw-unverified): constants of ours (`wireless.md`, "Unverified").
const SIGNAL: u16 = 0xAEB2;
/// Rates as the header gives them, in 100 kbit/s.
const RATE_1M: u16 = 10;
const RATE_2M: u16 = 20;

/// The statistics the model counts: no room in the ring, and received.
const STATISTIC_RING_FULL: usize = 3;
pub(super) const STATISTIC_RECEIVED: usize = 6;
/// Where the thirteen statistics are: the register and the bit its 8-bit counter starts at.
const STATISTICS: [(u16, u16); 13] = [
    (0x1B0, 0),
    (0x1B2, 0),
    (0x1B2, 8),
    (0x1B4, 0),
    (0x1B4, 8),
    (0x1B6, 0),
    (0x1B6, 8),
    (0x1B8, 0),
    (0x1BA, 0),
    (0x1BC, 0),
    (0x1BC, 8),
    (0x1BE, 0),
    (0x1BE, 8),
];

/// W_RF_STATUS and W_RF_PINS while a frame comes in, and while its acknowledgement goes out.
const RF_RECEIVING: u16 = 6;
const PINS_RECEIVING: u16 = 0x0087;
const RF_ACKNOWLEDGING: u16 = 8;
const PINS_ACKNOWLEDGING: u16 = 0x0046;

/// The longest frame another sender may put on the air: 802.11's limit without encryption.
pub(super) const LONGEST_FRAME: usize = 2346;
/// Longer than any phase of a reception.
pub(super) const LONGEST_PHASE: u64 = 8 * (LONGEST_FRAME as u64 + 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Preamble,
    Data,
    /// The frame is in the ring and its acknowledgement goes out.
    Acknowledgement,
}

/// A frame that comes in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Incoming {
    /// The frame, without its check sequence.
    frame: Vec<u8>,
    fast: bool,
    /// It waited in the access point's queue, so whether it arrives matters there.
    queued: bool,
    phase: Phase,
    /// The microsecond the phase ends.
    until: u64,
}

/// The receiver's state besides its registers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Receiver {
    incoming: Option<Incoming>,
}

impl Receiver {
    /// The microsecond the phase in progress ends.
    pub(super) fn due(&self) -> Option<u64> {
        self.incoming.as_ref().map(|incoming| incoming.until)
    }

    pub(super) fn is_busy(&self) -> bool {
        self.incoming.is_some()
    }

    /// The radio lost its power: what was coming in is lost.
    pub(super) fn stop(&mut self) {
        self.incoming = None;
    }

    pub(super) fn well_formed(&self, now: u64) -> bool {
        self.incoming.as_ref().is_none_or(|incoming| {
            (HEADER_LEN..=LONGEST_FRAME).contains(&incoming.frame.len())
                && near(incoming.until, now, LONGEST_PHASE)
        })
    }
}

impl Wireless {
    /// Whether the radio would hear a frame that starts now.
    pub(super) fn can_hear(&self) -> bool {
        self.radio_on()
            && self.get(W_RXCNT) & RECEIVE_ON != 0
            && self.get(W_RXFILTER) != 0
            && !self.transmitter.is_busy()
            && !self.receiver.is_busy()
    }

    /// The access point starts to send `frame` at microsecond `time`, and the radio hears it
    /// ([`Wireless::can_hear`]). It is from the queue when `queued`.
    pub(super) fn receive(&mut self, frame: Vec<u8>, fast: bool, queued: bool, time: u64) {
        debug_assert!(self.can_hear(), "the sender asks first");
        self.receiver.incoming = Some(Incoming {
            frame,
            fast,
            queued,
            phase: Phase::Preamble,
            until: time + LONG_PREAMBLE,
        });
    }

    /// The phase in progress is over.
    pub(super) fn receive_step(&mut self) {
        let Some(mut incoming) = self.receiver.incoming.take() else {
            return;
        };
        let byte = byte_time(incoming.fast);
        let (phase, length) = match incoming.phase {
            Phase::Preamble => {
                self.raise(IRQ_RECEIVING);
                self.set(W_RF_STATUS, RF_RECEIVING);
                self.set(W_RF_PINS, PINS_RECEIVING);
                let bytes = incoming.frame.len() as u64 + u64::from(CHECK_BYTES);
                (Phase::Data, bytes * byte)
            }
            // TODO(hw-unverified): the frame is written here, at its end, and W_RXTX_ADDR does not
            // follow it (`wireless.md`, "Unverified").
            Phase::Data if self.keep(&incoming.frame, incoming.fast) => {
                self.set(W_RF_STATUS, RF_ACKNOWLEDGING);
                self.set(W_RF_PINS, PINS_ACKNOWLEDGING);
                let length = ACK_GAP + LONG_PREAMBLE + ACK_BYTES * byte;
                (Phase::Acknowledgement, length)
            }
            done => {
                // A frame to a group needs no acknowledgement.
                let received =
                    done == Phase::Acknowledgement || View(&incoming.frame).is_to_a_group();
                self.listen();
                self.send_next(incoming.until);
                self.air_sent(incoming.queued, received, incoming.until);
                return;
            }
        };
        incoming.phase = phase;
        incoming.until += length;
        self.receiver.incoming = Some(incoming);
    }

    /// The three registers from `first` as an address of a frame.
    pub(super) fn address(&self, first: u16) -> [u8; 6] {
        let [a, b, c] = [0, 2, 4].map(|half| self.get(first + half).to_le_bytes());
        [a[0], a[1], b[0], b[1], c[0], c[1]]
    }

    /// A whole frame came in: it goes to the ring if the filter lets it. Whether it must be
    /// acknowledged: it was for this station, and it is in the ring.
    // TODO(hw-unverified): the filter's other bits, and that a frame which found the ring full is
    // not acknowledged (`wireless.md`, "Unverified").
    fn keep(&mut self, bytes: &[u8], fast: bool) -> bool {
        let frame = View(bytes);
        let filter = self.get(W_RXFILTER);
        let on = self.get(W_RXCNT) & RECEIVE_ON != 0 && filter != 0;
        let ours = frame.address_1() == self.address(W_MACADDR);
        let network = frame.bssid() == self.address(W_BSSID);
        let wanted = ours || frame.is_to_a_group() && (network || filter & ANY_NETWORK != 0);
        let body = !frame.body().is_empty() || filter & EMPTY_FRAMES != 0;
        let fits = !(on && wanted && body) || self.put_in_ring(&frame, fast, network);
        self.count_statistic(if fits {
            STATISTIC_RECEIVED
        } else {
            STATISTIC_RING_FULL
        });
        on && ours && fits
    }

    /// Writes a frame behind its header at the ring's write cursor, or nothing if the program has not
    /// made room for it.
    fn put_in_ring(&mut self, frame: &View<'_>, fast: bool, network: bool) -> bool {
        let crop = 2 * (self.get(W_RX_LEN_CROP) & 0xFF);
        let length = (frame.0.len() as u16 + CHECK_BYTES).saturating_sub(crop);
        let halves = (RING_HEADER + length).next_multiple_of(4) / 2;
        let (begin, end) = self.ring();
        let size = i32::from(end / 2) - i32::from(begin / 2);
        let write = self.get(W_RXBUF_WRCSR);
        let used = i32::from(write) - i32::from(self.get(W_RXBUF_READCSR));
        if size <= 0 || used.rem_euclid(size) + i32::from(halves) >= size {
            return false;
        }
        let flags = frame.kind().ring_code() | FLAG_ALWAYS | if network { FLAG_NETWORK } else { 0 };
        let header = [
            Some(flags),
            Some(RING_PLAIN),
            None,
            Some(if fast { RATE_2M } else { RATE_1M }),
            Some(length),
            Some(SIGNAL),
        ];
        let body = (0..length / 2 + length % 2).map(|i| Some(frame.half(usize::from(i) * 2)));
        let mut at = write << 1;
        for half in header.into_iter().chain(body) {
            if let Some(half) = half {
                self.set_ram_half(at, half);
            }
            at = self.wrapped(at.wrapping_add(2));
        }
        // The cursor goes on to the next multiple of four bytes.
        if !length.div_ceil(2).is_multiple_of(2) {
            at = self.wrapped(at.wrapping_add(2));
        }
        self.set(W_RXBUF_WRCSR, at >> 1);
        self.raise(IRQ_RECEIVED);
        true
    }

    /// Takes a statistic up, and W_RX_COUNT's low byte with it.
    pub(super) fn count_statistic(&mut self, statistic: usize) {
        let (register, shift) = STATISTICS[statistic];
        let bit = 1 << statistic;
        let value = self.get(register);
        let count = ((value >> shift) + 1) & 0xFF;
        self.set(register, value & !(0xFF << shift) | count << shift);
        self.set(W_RXSTAT_INC_IF, self.get(W_RXSTAT_INC_IF) | bit);
        if self.get(W_RXSTAT_INC_IE) & bit != 0 {
            self.raise(IRQ_STATISTIC);
        }
        if count == HALF && self.get(W_RXSTAT_OVF_IE) & bit != 0 {
            self.raise(IRQ_STATISTICS_HALF);
        }
        let received = self.get(W_RX_COUNT);
        self.set(W_RX_COUNT, received & 0xFF00 | (received + 1) & 0xFF);
    }

    /// W_RXSTAT_OVF_IF: which statistics are at 80h or more.
    pub(super) fn statistics_at_half(&self) -> u16 {
        let at_half = |&(_, &(register, shift)): &(usize, &(u16, u16))| {
            self.get(register) >> shift & HALF != 0
        };
        let bits = STATISTICS.iter().enumerate().filter(at_half);
        bits.fold(0, |flags, (statistic, _)| flags | 1 << statistic)
    }
}

impl Kind {
    /// Bits 0-3 of the ring header's first halfword.
    const fn ring_code(self) -> u16 {
        match self {
            Self::Management => 0,
            Self::Beacon => 1,
            Self::Control => 5,
            Self::Data => 8,
            Self::Empty => 0xF,
        }
    }
}
