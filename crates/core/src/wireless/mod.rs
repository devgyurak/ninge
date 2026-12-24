// SPDX-License-Identifier: Apache-2.0
//! The ARM7's 802.11 hardware (`docs/hw/wireless.md`): its registers, its 8 KiB of RAM and the two
//! chips behind its serial ports.
//!
//! A plain device for one CPU (`AGENTS.md` §4, "Per-CPU devices"). Everything on its bus is a
//! halfword, so an access is split into halfwords here and the modules below handle one register at a
//! time: `registers` is the table of which exist, `buffers` the windows into the RAM, `power`
//! the radio's power, `chips` the baseband and RF chips and `random` the random number.

mod buffers;
mod chips;
mod power;
mod random;
mod registers;
#[cfg(test)]
mod tests;

use crate::io::device::{Checked, Cx, Device, Effect, StateTimes, Width};
use crate::io::irq::{Requests, WIFI_IRQ};
use chips::Chips;
use registers::{
    W_BB_CNT, W_BB_WRITE, W_IE, W_IF, W_IF_SET, W_MODE_RST, W_POWER_US, W_POWERFORCE, W_POWERSTATE,
    W_RAM_DISABLE, W_RANDOM, W_RF_DATA2, W_RXBUF_RD_DATA, W_RXBUF_WR_ADDR, W_RXBUF_WRCSR, W_RXCNT,
    W_TXBUF_CMD, W_TXBUF_LOC1, W_TXBUF_LOC2, W_TXBUF_LOC3, W_TXBUF_REPLY1, W_TXBUF_REPLY2,
    W_TXBUF_RESET, W_TXBUF_WR_DATA, W_TXREQ_READ, W_TXREQ_RESET, W_TXREQ_SET, read_from, register,
};
use serde::{Deserialize, Serialize};

/// Where the block is on the ARM7's bus.
pub(crate) const WIRELESS_ADDR: u32 = 0x0480_0000;
/// Bytes of its two windows, which differ in their wait states.
pub(crate) const WIRELESS_BYTES: u32 = 2 * WINDOW_BYTES;
const WINDOW_BYTES: u32 = 0x8000;
/// Bytes of the register block, which repeats inside a window.
const REGISTER_BLOCK: u16 = 0x1000;
/// Where the RAM starts in a window.
const RAM_START: u16 = 0x4000;
/// Halfwords of RAM.
const RAM_HALFWORDS: usize = 0x1000;
/// What an address nothing uses reads.
const NOTHING: u16 = 0xFFFF;
/// W_RAM_DISABLE bits 0-1: the RAM does not answer the CPU.
const RAM_LOCKED: u16 = 0b11;
/// W_RXCNT bit 0: put the receive write cursor at W_RXBUF_WR_ADDR.
const RXCNT_SET_CURSOR: u16 = 1 << 0;
/// W_IF_SET cannot set bit 10, which no cause has.
const IF_SETTABLE: u16 = !(1 << 10);
/// W_TXREQ_RESET and W_TXREQ_SET reach these bits of W_TXREQ_READ.
const REQUESTS: u16 = 0x000F;
/// Bit 15 of a transmit slot: it holds a frame.
const SLOT_ENABLE: u16 = 1 << 15;
/// The slots W_TXBUF_RESET takes the frame from, by bit (`wireless.md`, "Registers").
const RESET_SLOTS: [(u16, u16); 6] = [
    (0, W_TXBUF_LOC1),
    (1, W_TXBUF_CMD),
    (2, W_TXBUF_LOC2),
    (3, W_TXBUF_LOC3),
    (6, W_TXBUF_REPLY2),
    (7, W_TXBUF_REPLY1),
];

/// What a halfword of a window is.
#[derive(Clone, Copy, Debug)]
enum Place {
    Register(u16),
    Ram(u16),
    Nothing,
}

/// What is at `offset` from the first window, its lowest bit ignored.
const fn place(offset: u32) -> Place {
    let at = (offset % WINDOW_BYTES) as u16 & !1;
    match at {
        0x0000..=0x1FFF | 0x6000..=0x7FFF => Place::Register(at % REGISTER_BLOCK),
        RAM_START..=0x5FFF => Place::Ram(at - RAM_START),
        _ => Place::Nothing,
    }
}

/// The wireless block. Plain data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wireless {
    /// The registers, by halfword (`registers`).
    registers: Vec<u16>,
    ram: Vec<u16>,
    chips: Chips,
}

impl Default for Wireless {
    fn default() -> Self {
        Self::new()
    }
}

impl Wireless {
    /// The block at power-on.
    // TODO(hw-unverified): the RAM starts at zero; on hardware it holds anything (`wireless.md`,
    // "Address map").
    pub fn new() -> Self {
        Self {
            registers: registers::power_on(),
            ram: vec![0; RAM_HALFWORDS],
            chips: Chips::new(),
        }
    }

    /// The register at `offset`, a constant of [`registers`].
    fn get(&self, offset: u16) -> u16 {
        self.registers[usize::from(offset / 2)]
    }

    fn set(&mut self, offset: u16, value: u16) {
        self.registers[usize::from(offset / 2)] = value;
    }

    /// Sets flags of W_IF.
    fn raise(&mut self, flags: u16) {
        self.set(W_IF, self.get(W_IF) | flags);
    }

    /// Whether an enabled flag is set: the line whose rise is the ARM7's interrupt.
    fn irq_line(&self) -> bool {
        self.get(W_IF) & self.get(W_IE) != 0
    }

    /// Runs `change` and returns its result with the interrupt it asks for: only the rise of the
    /// line is one (`wireless.md`, "Interrupts").
    fn watch<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> (T, Effect) {
        let before = self.irq_line();
        let result = change(self);
        let rose = !before && self.irq_line();
        let requests = if rose {
            Requests::for_cpu::<false>(WIFI_IRQ)
        } else {
            Requests::default()
        };
        (result, Effect::raising(requests))
    }

    /// The halfword at `offset`, with no side effect.
    fn peek_half(&self, offset: u32) -> u16 {
        match place(offset) {
            Place::Register(at) => match read_from(at) {
                Some(at) if register(at).is_some() => self.get(at),
                Some(_) => NOTHING,
                None => 0,
            },
            // TODO(hw-unverified): what the locked RAM reads (`wireless.md`, "Unverified").
            Place::Ram(_) if self.get(W_RAM_DISABLE) & RAM_LOCKED != 0 => NOTHING,
            Place::Ram(at) => self.ram_half(at),
            Place::Nothing => NOTHING,
        }
    }

    /// A CPU's read of the halfword at `offset` at master time `now`.
    fn read_half(&mut self, offset: u32, now: u64) -> u16 {
        match place(offset) {
            // Only the port itself reads on; its mirrors show the last halfword.
            Place::Register(W_RXBUF_RD_DATA)
                if offset % WINDOW_BYTES < u32::from(REGISTER_BLOCK) =>
            {
                self.read_window()
            }
            Place::Register(W_RANDOM) => {
                let latched = self.get(W_RANDOM);
                self.set(W_RANDOM, random::random_at(now));
                latched
            }
            _ => self.peek_half(offset),
        }
    }

    /// A CPU's write of the halfword at `offset`.
    fn write_half(&mut self, offset: u32, value: u16) {
        match place(offset) {
            Place::Register(at) => self.write_register(at, value),
            Place::Ram(_) if self.get(W_RAM_DISABLE) & RAM_LOCKED != 0 => {}
            Place::Ram(at) => self.set_ram_half(at, value),
            Place::Nothing => {}
        }
    }

    fn write_register(&mut self, at: u16, value: u16) {
        let before = match register(at) {
            Some(register) => {
                let before = self.get(at);
                let kept = before & !register.writable;
                self.set(at, kept | value & register.writable);
                before
            }
            None => 0,
        };
        match at {
            W_IF => self.set(W_IF, before & !value),
            W_IF_SET => self.raise(value & IF_SETTABLE),
            W_MODE_RST => self.mode_written(before, value),
            W_POWER_US | W_POWERSTATE => self.update_power(),
            W_POWERFORCE => self.force_written(),
            W_RXCNT if value & RXCNT_SET_CURSOR != 0 => {
                self.set(W_RXBUF_WRCSR, self.get(W_RXBUF_WR_ADDR));
            }
            W_TXBUF_WR_DATA => self.write_window(value),
            W_TXREQ_RESET => self.set(W_TXREQ_READ, self.get(W_TXREQ_READ) & !(value & REQUESTS)),
            W_TXREQ_SET => self.set(W_TXREQ_READ, self.get(W_TXREQ_READ) | value & REQUESTS),
            W_TXBUF_RESET => self.reset_slots(value),
            W_BB_CNT | W_BB_WRITE | W_RF_DATA2 => self.write_chip_port(at, value),
            _ => {}
        }
    }

    /// Takes the frame from each slot W_TXBUF_RESET names.
    fn reset_slots(&mut self, named: u16) {
        for (bit, slot) in RESET_SLOTS {
            if named & (1 << bit) != 0 {
                self.set(slot, self.get(slot) & !SLOT_ENABLE);
            }
        }
    }
}

impl Checked for Wireless {
    /// Every register holds only bits that exist, and the RAM and the chips are whole.
    fn well_formed(&self, _times: StateTimes) -> bool {
        registers::well_formed(&self.registers)
            && self.ram.len() == RAM_HALFWORDS
            && self.chips.well_formed()
    }
}

/// The block does not answer while POWCNT2 bit 1 is 0.
// TODO(hw-unverified): reads 0, drops writes and keeps its state (`wireless.md`, "Unverified").
impl Device<false> for Wireless {
    fn peek(&self, offset: u32, width: Width, cx: Cx<'_>) -> u32 {
        if !cx.lines.wireless_powered {
            return 0;
        }
        let half = u32::from(self.peek_half(offset));
        match width {
            Width::Byte => (half >> (8 * (offset & 1))) & 0xFF,
            Width::Half => half,
            Width::Word => half | u32::from(self.peek_half(offset + 2)) << 16,
        }
    }

    fn read(&mut self, offset: u32, width: Width, cx: Cx<'_>) -> (u32, Effect) {
        if !cx.lines.wireless_powered {
            return (0, Effect::default());
        }
        let (half, effect) = self.watch(|w| u32::from(w.read_half(offset, cx.now)));
        match width {
            Width::Byte => ((half >> (8 * (offset & 1))) & 0xFF, effect),
            Width::Half => (half, effect),
            Width::Word => {
                let (high, last) = self.watch(|w| u32::from(w.read_half(offset + 2, cx.now)));
                (half | high << 16, effect.merge(last))
            }
        }
    }

    /// A byte write is ignored; a word is two halfwords, the lower address first.
    fn write(&mut self, offset: u32, width: Width, value: u32, cx: Cx<'_>) -> Effect {
        if !cx.lines.wireless_powered || width == Width::Byte {
            return Effect::default();
        }
        let ((), effect) = self.watch(|w| w.write_half(offset, value as u16));
        if width == Width::Half {
            return effect;
        }
        let ((), last) = self.watch(|w| w.write_half(offset + 2, (value >> 16) as u16));
        effect.merge(last)
    }
}
