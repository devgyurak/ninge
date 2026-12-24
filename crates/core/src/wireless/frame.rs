// SPDX-License-Identifier: Apache-2.0
//! An 802.11 frame as bytes (`docs/hw/access-point.md`, "Frames"), and how long one takes on the air
//! (`docs/hw/wireless.md`, "Transmit"). No frame here holds its check sequence.

/// Bytes of the 802.11 header.
pub(super) const HEADER_LEN: usize = 24;
/// Bytes of the check sequence, which counts in a frame's length on the air.
pub(super) const CHECK_BYTES: u16 = 4;

/// Microseconds of the two preambles, and between a frame and its acknowledgement.
pub(super) const LONG_PREAMBLE: u64 = 192;
pub(super) const SHORT_PREAMBLE: u64 = 96;
pub(super) const ACK_GAP: u64 = 10;
/// Bytes of an acknowledgement, its check sequence included.
pub(super) const ACK_BYTES: u64 = 14;

/// Microseconds a byte takes on the air, at 2 Mbit/s when `fast`, else at 1 Mbit/s.
pub(super) const fn byte_time(fast: bool) -> u64 {
    if fast { 4 } else { 8 }
}

/// Byte 1 of the frame control: to and from the network behind an access point.
const TO_DS: u8 = 1 << 0;
const FROM_DS: u8 = 1 << 1;
/// Byte 1: this is another try of the same frame.
pub(super) const RETRY: u8 = 1 << 3;

/// What the receiver tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Management,
    Beacon,
    Control,
    Data,
    /// A frame of any type with no body.
    Empty,
}

/// A frame of at least [`HEADER_LEN`] bytes, read by field. A byte past its end reads 0.
#[derive(Clone, Copy, Debug)]
pub(super) struct View<'a>(pub(super) &'a [u8]);

impl<'a> View<'a> {
    fn byte(&self, at: usize) -> u8 {
        self.0.get(at).copied().unwrap_or(0)
    }

    /// The halfword at `at`, its low byte first.
    pub(super) fn half(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.byte(at), self.byte(at + 1)])
    }

    fn address(&self, at: usize) -> [u8; 6] {
        std::array::from_fn(|i| self.byte(at + i))
    }

    pub(super) fn address_1(&self) -> [u8; 6] {
        self.address(4)
    }

    pub(super) fn address_2(&self) -> [u8; 6] {
        self.address(10)
    }

    pub(super) fn address_3(&self) -> [u8; 6] {
        self.address(16)
    }

    /// The sequence number, and the fragment number in bits 0-3.
    pub(super) fn sequence(&self) -> u16 {
        self.half(HEADER_LEN - 2)
    }

    pub(super) fn is_another_try(&self) -> bool {
        self.byte(1) & RETRY != 0
    }

    /// Whether it is for everybody in a group, so nobody acknowledges it.
    pub(super) fn is_to_a_group(&self) -> bool {
        self.byte(4) & 1 != 0
    }

    /// The address that names the network: which of the three it is depends on the direction.
    pub(super) fn bssid(&self) -> [u8; 6] {
        match self.byte(1) & (TO_DS | FROM_DS) {
            TO_DS => self.address(4),
            FROM_DS => self.address(10),
            _ => self.address(16),
        }
    }

    pub(super) fn body(&self) -> &'a [u8] {
        self.0.get(HEADER_LEN..).unwrap_or(&[])
    }

    pub(super) fn kind(&self) -> Kind {
        // Bits 2-3 are the type and bits 4-7 the subtype.
        match self.byte(0) >> 2 & 0b11 {
            _ if self.body().is_empty() => Kind::Empty,
            0 if self.byte(0) >> 4 == 8 => Kind::Beacon,
            0 => Kind::Management,
            2 => Kind::Data,
            _ => Kind::Control,
        }
    }
}
