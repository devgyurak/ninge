// SPDX-License-Identifier: Apache-2.0
//! Sending frames (`docs/hw/wireless.md`, "Transmit"): the four slots, one frame on the air at a time,
//! the acknowledgement a frame to one station needs and the tries when none comes.

use super::Wireless;
use super::clock::near;
use super::frame::{
    ACK_BYTES, ACK_GAP, CHECK_BYTES, LONG_PREAMBLE, RETRY, SHORT_PREAMBLE, byte_time,
};
use super::power::MODE_ON;
use super::receive::STATISTIC_RECEIVED;
use super::registers::{
    W_MODE_RST, W_RF_PINS, W_RF_STATUS, W_TX_ERR_COUNT, W_TX_HDR_CNT, W_TX_RETRYLIMIT, W_TX_SEQNO,
    W_TXBUF_BEACON, W_TXBUF_LOC1, W_TXBUF_LOC2, W_TXBUF_LOC3, W_TXREQ_READ, W_TXSTAT, W_TXSTATCNT,
};
use serde::{Deserialize, Serialize};

/// W_IF bits 1, 3, 5 and 7: a try ended, the error count went up, it reached 80h, a frame's data
/// started.
const IRQ_SENT: u16 = 1 << 1;
const IRQ_ERROR: u16 = 1 << 3;
pub(super) const IRQ_ERRORS_HALF: u16 = 1 << 5;
const IRQ_SENDING: u16 = 1 << 7;
/// The value of an 8-bit counter that raises its "half" interrupt.
pub(super) const HALF: u16 = 0x80;

/// The hardware header in front of a frame, and its fields.
const HEADER_BYTES: u16 = 12;
const HEADER_SEQUENCE: u16 = 0x04;
const HEADER_RATE: u16 = 0x08;
const HEADER_LENGTH: u16 = 0x0A;
const LENGTH_MASK: u16 = 0x3FFF;
/// The rate byte of 2 Mbit/s; any other is 1 Mbit/s.
const RATE_2M: u8 = 0x14;
/// The largest value of the header's sequence byte that is not an error.
const HEADER_SEQUENCE_LAST: u8 = 2;
/// What the hardware leaves in the header's status.
const STATUS_SENT: u16 = 1;
const STATUS_FAILED: u16 = 3;

/// Offsets in the 802.11 header: the first address and the sequence control.
const ADDRESS_1: u16 = 4;
const SEQUENCE_CONTROL: u16 = 22;

/// A slot register: where the frame is in halfwords, its sequence number is the program's, W_TXSTAT
/// marks it, it holds a frame.
const SLOT_ADDRESS: u16 = 0x0FFF;
const SLOT_MARK: u16 = 1 << 12;
const SLOT_OWN_SEQUENCE: u16 = 1 << 13;
pub(super) const SLOT_ENABLE: u16 = 1 << 15;
/// W_TX_HDR_CNT bit 2: the sequence number is the program's.
const KEEP_SEQUENCE: u16 = 1 << 2;
/// W_TXSTATCNT bit 15: a beacon that was sent reports it.
const REPORT_BEACONS: u16 = 1 << 15;
/// W_TXSTAT: a frame is done, it failed, a marked slot's code, a beacon's code.
const STAT_DONE: u16 = 1 << 0;
const STAT_FAILED: u16 = 1 << 1;
const STAT_MARKED: u16 = 0x0700;
const STAT_BEACON: u16 = 0x0301;

/// Longer than any phase of a transmission: the data of the longest frame at 1 Mbit/s.
const LONGEST_PHASE: u64 = 8 * (LENGTH_MASK as u64 + 1);

/// Where a beacon's timestamp is: at the start of its body, behind the 802.11 header.
const TIMESTAMP: usize = 24;

/// W_RF_STATUS and W_RF_PINS while a frame goes out.
const RF_SENDING: u16 = 3;
const PINS_SENDING: u16 = 0x0046;

/// Where a frame to send comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Source {
    Beacon,
    Loc1,
    Loc2,
    Loc3,
}

impl Source {
    /// The program's slots, in the order they are sent.
    const LOCATIONS: [Self; 3] = [Self::Loc3, Self::Loc2, Self::Loc1];

    const fn register(self) -> u16 {
        match self {
            Self::Beacon => W_TXBUF_BEACON,
            Self::Loc1 => W_TXBUF_LOC1,
            Self::Loc2 => W_TXBUF_LOC2,
            Self::Loc3 => W_TXBUF_LOC3,
        }
    }

    /// Its bit in W_TXREQ_READ and W_TXBUSY.
    const fn bit(self) -> u16 {
        match self {
            Self::Loc1 => 1 << 0,
            Self::Loc2 => 1 << 2,
            Self::Loc3 => 1 << 3,
            Self::Beacon => 1 << 4,
        }
    }

    /// W_TXSTAT bits 12-13: which slot reported.
    const fn stat(self) -> u16 {
        match self {
            Self::Beacon | Self::Loc1 => 0,
            Self::Loc2 => 1 << 12,
            Self::Loc3 => 2 << 12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Preamble,
    Data,
    /// The data is over and the acknowledgement's time runs; whether one comes.
    Acknowledgement(bool),
}

/// The frame on the air.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Sending {
    source: Source,
    phase: Phase,
    /// The microsecond the phase ends.
    until: u64,
    /// This is not the first try.
    again: bool,
}

/// The transmitter's state besides its registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Transmitter {
    sending: Option<Sending>,
    /// A beacon time came and the beacon slot's frame has not gone out yet.
    beacon_waits: bool,
    /// W_PREAMBLE bit 2, which cannot be read.
    short_preamble: bool,
}

impl Transmitter {
    /// The microsecond the phase in progress ends.
    pub(super) fn due(&self) -> Option<u64> {
        self.sending.map(|sending| sending.until)
    }

    pub(super) fn is_busy(&self) -> bool {
        self.sending.is_some()
    }

    pub(super) fn well_formed(&self, now: u64) -> bool {
        self.due()
            .is_none_or(|until| near(until, now, LONGEST_PHASE))
    }

    /// Nothing is on the air any more: the radio lost its power.
    pub(super) fn stop(&mut self) {
        self.sending = None;
        self.beacon_waits = false;
    }

    pub(super) fn set_short_preamble(&mut self, short: bool) {
        self.short_preamble = short;
    }
}

impl Wireless {
    /// The byte at `offset` of the RAM, which wraps at its end.
    fn ram_byte(&self, offset: u16) -> u8 {
        self.ram_half(offset).to_le_bytes()[usize::from(offset & 1)]
    }

    fn set_ram_byte(&mut self, offset: u16, value: u8) {
        let mut half = self.ram_half(offset).to_le_bytes();
        half[usize::from(offset & 1)] = value;
        self.set_ram_half(offset, u16::from_le_bytes(half));
    }

    /// Where the hardware header of `source`'s frame is in the RAM.
    fn header_of(&self, source: Source) -> u16 {
        (self.get(source.register()) & SLOT_ADDRESS) << 1
    }

    /// Whether a program asked for `source`'s frame to be sent and it has not been.
    fn waits(&self, source: Source) -> bool {
        self.get(W_TXREQ_READ) & source.bit() != 0 && self.get(source.register()) & SLOT_ENABLE != 0
    }

    /// W_TXBUSY: the slots waiting or on the air.
    pub(super) fn busy_slots(&self) -> u16 {
        let sending = self.transmitter.sending.map_or(0, |s| s.source.bit());
        let beacon = u16::from(self.transmitter.beacon_waits) * Source::Beacon.bit();
        Source::LOCATIONS
            .into_iter()
            .filter(|&source| self.waits(source))
            .fold(sending | beacon, |busy, source| busy | source.bit())
    }

    /// A beacon time came: the beacon slot's frame is due if it holds one.
    pub(super) fn beacon_due(&mut self, time: u64) {
        if self.get(W_TXBUF_BEACON) & SLOT_ENABLE != 0 {
            self.transmitter.beacon_waits = true;
            self.send_next(time);
        }
    }

    /// Starts the next frame if one waits and the radio is free, at microsecond `time`.
    // TODO(hw-unverified): at once; the hardware waits for a quiet channel and a random time
    // (`wireless.md`, "Unverified").
    pub(super) fn send_next(&mut self, time: u64) {
        let free = !self.transmitter.is_busy()
            && !self.receiver.is_busy()
            && self.radio_on()
            && self.get(W_MODE_RST) & MODE_ON != 0;
        if !free {
            return;
        }
        let next = if self.transmitter.beacon_waits {
            Some(Source::Beacon)
        } else {
            Source::LOCATIONS
                .into_iter()
                .find(|&source| self.waits(source))
        };
        if let Some(source) = next {
            self.transmitter.beacon_waits = false;
            self.start_try(source, time, false);
        }
    }

    fn start_try(&mut self, source: Source, time: u64, again: bool) {
        self.set(W_RF_STATUS, RF_SENDING);
        self.set(W_RF_PINS, PINS_SENDING);
        self.transmitter.sending = Some(Sending {
            source,
            phase: Phase::Preamble,
            until: time + self.preamble(self.is_fast(source)),
            again,
        });
    }

    fn is_fast(&self, source: Source) -> bool {
        self.ram_byte(self.header_of(source) + HEADER_RATE) == RATE_2M
    }

    fn preamble(&self, fast: bool) -> u64 {
        if fast && self.transmitter.short_preamble {
            SHORT_PREAMBLE
        } else {
            LONG_PREAMBLE
        }
    }

    /// The phase in progress is over.
    pub(super) fn transmit_step(&mut self) {
        let Some(sending) = self.transmitter.sending else {
            return;
        };
        let source = sending.source;
        let next = match sending.phase {
            Phase::Preamble => {
                self.raise(IRQ_SENDING);
                if !sending.again {
                    self.number_frame(source);
                }
                let length = self.ram_half(self.header_of(source) + HEADER_LENGTH) & LENGTH_MASK;
                let data = u64::from(length) * byte_time(self.is_fast(source));
                Some((Phase::Data, data))
            }
            Phase::Data => {
                let frame = self.frame_on_the_air(sending);
                let acknowledged = self.air_hears(&frame, sending.until);
                if self.is_to_a_group(source) {
                    self.sent(sending, true);
                    None
                } else {
                    let fast = self.is_fast(source);
                    let ack = ACK_GAP + self.preamble(fast) + ACK_BYTES * byte_time(fast);
                    Some((Phase::Acknowledgement(acknowledged), ack))
                }
            }
            Phase::Acknowledgement(came) => {
                if came {
                    // The acknowledgement is a frame received too, though it never reaches the ring.
                    self.count_statistic(STATISTIC_RECEIVED);
                }
                self.sent(sending, came);
                None
            }
        };
        if let Some((phase, length)) = next {
            self.transmitter.sending = Some(Sending {
                phase,
                until: sending.until + length,
                ..sending
            });
        }
    }

    /// The frame on the air, for a test.
    #[cfg(test)]
    pub(super) fn sent_for_test(&self) -> Option<Vec<u8>> {
        let sending = self.transmitter.sending?;
        Some(self.frame_on_the_air(sending))
    }

    /// The frame as others hear it, without its check sequence. The RAM keeps the program's bytes: that it
    /// is another try, and a beacon's timestamp, are only in what goes out.
    fn frame_on_the_air(&self, sending: Sending) -> Vec<u8> {
        let header = self.header_of(sending.source);
        let length = self.ram_half(header + HEADER_LENGTH) & LENGTH_MASK;
        let bytes = length.saturating_sub(CHECK_BYTES);
        let mut frame: Vec<u8> = (0..bytes)
            .map(|i| self.ram_byte(header.wrapping_add(HEADER_BYTES + i)))
            .collect();
        if sending.again
            && let Some(flags) = frame.get_mut(1)
        {
            *flags |= RETRY;
        }
        if sending.source == Source::Beacon
            && let Some(timestamp) = frame.get_mut(TIMESTAMP..TIMESTAMP + 8)
        {
            // TODO(hw-unverified): which moment's count it is (`wireless.md`, "Unverified").
            let left = u64::from(length) - TIMESTAMP as u64;
            // The program can write over the length while the frame is out, so `left` can be more than
            // all the time there was.
            let time = sending
                .until
                .saturating_sub(left * byte_time(self.is_fast(sending.source)));
            timestamp.copy_from_slice(&self.count_at(time).to_le_bytes());
        }
        frame
    }

    /// Whether the frame's first address is a group's, which nobody acknowledges.
    fn is_to_a_group(&self, source: Source) -> bool {
        self.ram_byte(self.header_of(source) + HEADER_BYTES + ADDRESS_1) & 1 != 0
    }

    /// Puts the hardware's sequence number in the frame unless the program keeps its own.
    fn number_frame(&mut self, source: Source) {
        let header = self.header_of(source);
        let keeps_its_own = source != Source::Beacon
            && (self.get(source.register()) & SLOT_OWN_SEQUENCE != 0
                || self.ram_byte(header + HEADER_SEQUENCE) != 0
                || self.get(W_TX_HDR_CNT) & KEEP_SEQUENCE != 0);
        if !keeps_its_own {
            let number = self.get(W_TX_SEQNO);
            let at = header + HEADER_BYTES + SEQUENCE_CONTROL;
            self.set_ram_half(at, self.ram_half(at) & 0xF | number << 4);
            self.set(W_TX_SEQNO, (number + 1) & 0x0FFF);
        }
    }

    /// A try is over, and `received` tells whether it arrived. The frame goes out again, or it is
    /// done and the next one may start.
    fn sent(&mut self, sending: Sending, received: bool) {
        let Sending { source, until, .. } = sending;
        self.transmitter.sending = None;
        self.listen();
        if source != Source::Beacon {
            // TODO(hw-unverified): after the acknowledgement, not before (`wireless.md`,
            // "Unverified").
            self.raise(IRQ_SENT);
        }
        if !received && self.try_again(source) {
            self.start_try(source, until, true);
            return;
        }
        self.report(source, received);
        self.send_next(until);
        self.air_free(until);
    }

    /// Writes the result of a frame that is done where the program looks for it.
    fn report(&mut self, source: Source, received: bool) {
        let header = self.header_of(source);
        self.set_ram_half(header, if received { STATUS_SENT } else { STATUS_FAILED });
        self.set_ram_byte(header + HEADER_SEQUENCE + 1, 0);
        if source == Source::Beacon {
            if self.get(W_TXSTATCNT) & REPORT_BEACONS != 0 {
                self.set(W_TXSTAT, STAT_BEACON);
                self.raise(IRQ_SENT);
            }
            return;
        }
        let slot = self.get(source.register());
        let marked = if slot & SLOT_MARK != 0 {
            STAT_MARKED
        } else {
            0
        };
        // TODO(hw-unverified): a frame with a header byte above 2 goes out all the same
        // (`wireless.md`, "Unverified").
        let bad_header = self.ram_byte(header + HEADER_SEQUENCE) > HEADER_SEQUENCE_LAST;
        let failed = if received && !bad_header {
            0
        } else {
            STAT_FAILED
        };
        self.set(W_TXSTAT, STAT_DONE | failed | marked | source.stat());
        self.set(source.register(), slot & !SLOT_ENABLE);
    }

    /// Counts a try nobody acknowledged; whether the frame has another. A beacon slot's frame, which
    /// is meant for a group, has no limit and does not raise the error interrupt.
    fn try_again(&mut self, source: Source) -> bool {
        let count = (self.get(W_TX_ERR_COUNT) + 1) & 0xFF;
        self.set(W_TX_ERR_COUNT, count);
        if count >= HALF {
            self.raise(IRQ_ERRORS_HALF);
        }
        if source == Source::Beacon {
            return true;
        }
        self.raise(IRQ_ERROR);
        let limit = self.get(W_TX_RETRYLIMIT);
        let left = limit & 0xFF != 0;
        self.set(W_TX_RETRYLIMIT, limit - u16::from(left));
        left
    }
}
