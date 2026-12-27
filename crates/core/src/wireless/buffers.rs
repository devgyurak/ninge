// SPDX-License-Identifier: Apache-2.0
//! The register windows into the wireless RAM: W_RXBUF_RD_DATA and W_TXBUF_WR_DATA
//! (`docs/hw/wireless.md`, "Transmit" and "Receive").

use super::registers::{
    W_RXBUF_BEGIN, W_RXBUF_COUNT, W_RXBUF_END, W_RXBUF_GAP, W_RXBUF_GAPDISP, W_RXBUF_RD_ADDR,
    W_RXBUF_RD_DATA, W_TXBUF_COUNT, W_TXBUF_GAP, W_TXBUF_GAPDISP, W_TXBUF_WR_ADDR,
};
use super::{RAM_HALFWORDS, Wireless};

/// The bits of a byte offset into the RAM that count: a halfword of its 8 KiB.
const OFFSET_MASK: u16 = 0x1FFE;
/// W_IF bits 8 and 9: a window's counter reached 0.
const IRQ_WRITE_COUNT: u16 = 1 << 8;
const IRQ_READ_COUNT: u16 = 1 << 9;

impl Wireless {
    /// The halfword at the byte offset `offset` of the RAM, which wraps at its end.
    pub(super) fn ram_half(&self, offset: u16) -> u16 {
        self.ram[usize::from(offset / 2) % RAM_HALFWORDS]
    }

    pub(super) fn set_ram_half(&mut self, offset: u16, value: u16) {
        self.ram[usize::from(offset / 2) % RAM_HALFWORDS] = value;
    }

    /// The first byte offset past the receive ring, and its first one.
    pub(super) fn ring(&self) -> (u16, u16) {
        (
            self.get(W_RXBUF_BEGIN) & OFFSET_MASK,
            self.get(W_RXBUF_END) & OFFSET_MASK,
        )
    }

    /// `offset`, or the ring's beginning when it is the ring's end.
    pub(super) fn wrapped(&self, offset: u16) -> u16 {
        let (begin, end) = self.ring();
        let offset = offset & OFFSET_MASK;
        if offset == end { begin } else { offset }
    }

    /// A read of W_RXBUF_RD_DATA: the halfword at the read address, which goes on.
    pub(super) fn read_window(&mut self) -> u16 {
        let at = self.get(W_RXBUF_RD_ADDR);
        let value = self.ram_half(at);
        let mut next = self.wrapped(at.wrapping_add(2));
        if next == self.get(W_RXBUF_GAP) {
            // The gap can run past the end of the ring, and goes on from its beginning.
            let (begin, end) = self.ring();
            let past = next.wrapping_add(self.get(W_RXBUF_GAPDISP) << 1);
            next = if next < end && past >= end {
                begin.wrapping_add(past - end) & OFFSET_MASK
            } else {
                past & OFFSET_MASK
            };
        }
        self.set(W_RXBUF_RD_ADDR, next);
        self.set(W_RXBUF_RD_DATA, value);
        self.count_down(W_RXBUF_COUNT, IRQ_READ_COUNT);
        value
    }

    /// A write of W_TXBUF_WR_DATA: a halfword at the write address, which goes on.
    pub(super) fn write_window(&mut self, value: u16) {
        let at = self.get(W_TXBUF_WR_ADDR);
        self.set_ram_half(at, value);
        let mut next = at.wrapping_add(2) & OFFSET_MASK;
        if next == self.get(W_TXBUF_GAP) {
            next = next.wrapping_add(self.get(W_TXBUF_GAPDISP) << 1) & OFFSET_MASK;
        }
        self.set(W_TXBUF_WR_ADDR, next);
        self.count_down(W_TXBUF_COUNT, IRQ_WRITE_COUNT);
    }

    /// Takes one off a window's counter, which raises `irq` when it gets to 0 and stays there.
    fn count_down(&mut self, counter: u16, irq: u16) {
        let left = self.get(counter);
        self.set(counter, left.saturating_sub(1));
        if left == 1 {
            self.raise(irq);
        }
    }
}
