// SPDX-License-Identifier: Apache-2.0
//! The ARM7's 802.11 hardware (`docs/hw/wireless.md`): its registers, its 8 KiB of RAM and the two
//! chips behind its serial ports.
//!
//! A plain device for one CPU (`AGENTS.md` §4, "Per-CPU devices"). Everything on its bus is a
//! halfword, so an access is split into halfwords here and the modules below handle one register at a
//! time: `registers` is the table of which exist, `buffers` the windows into the RAM, `power`
//! the radio's power, `transmit` and `receive` the frames (`frame`), `ap` the access point they go to and come from, `clock` the microsecond counter and the beacon timers, `chips` the baseband and RF chips and `random` the random number.

mod ap;
mod buffers;
mod chips;
mod clock;
mod frame;
mod power;
mod random;
mod receive;
mod registers;
#[cfg(test)]
mod tests;
mod transmit;

use crate::io::device::{Checked, Cx, Device, Effect, Fired, SlotMask, StateTimes, Width};
use crate::io::irq::{Requests, WIFI_IRQ};
use ap::AccessPoint;
pub(crate) use ap::SSID;
pub use ap::Station;
use chips::Chips;
use clock::{Clock, master_time, microseconds_at};
use receive::{IRQ_STATISTICS_HALF, Receiver};
use registers::{
    W_BB_CNT, W_BB_WRITE, W_CMD_STAT, W_CMD_STAT_LAST, W_IE, W_IF, W_IF_SET, W_MODE_RST,
    W_POWER_US, W_POWERFORCE, W_POWERSTATE, W_PREAMBLE, W_RAM_DISABLE, W_RANDOM, W_RF_DATA2,
    W_RX_COUNT, W_RXBUF_RD_DATA, W_RXBUF_WR_ADDR, W_RXBUF_WRCSR, W_RXCNT, W_RXSTAT, W_RXSTAT_LAST,
    W_RXSTAT_OVF_IF, W_TX_ERR_COUNT, W_TXBUF_CMD, W_TXBUF_LOC1, W_TXBUF_LOC2, W_TXBUF_LOC3,
    W_TXBUF_REPLY1, W_TXBUF_REPLY2, W_TXBUF_RESET, W_TXBUF_WR_DATA, W_TXBUSY, W_TXREQ_READ,
    W_TXREQ_RESET, W_TXREQ_SET, W_US_COUNTCNT, read_from, register,
};
use serde::{Deserialize, Serialize};
use transmit::{HALF, IRQ_ERRORS_HALF, SLOT_ENABLE, Transmitter};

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
/// W_PREAMBLE bit 2: short preambles at 2 Mbit/s.
const SHORT_PREAMBLE: u16 = 1 << 2;
/// The registers whose write can be what a waiting frame waited for.
const MAY_SEND: [u16; 8] = [
    W_MODE_RST,
    W_POWER_US,
    W_POWERSTATE,
    W_POWERFORCE,
    W_TXREQ_SET,
    W_TXBUF_LOC1,
    W_TXBUF_LOC2,
    W_TXBUF_LOC3,
];
/// The slots W_TXBUF_RESET takes the frame from, by bit (`wireless.md`, "Registers").
const RESET_SLOTS: [(u16, u16); 6] = [
    (0, W_TXBUF_LOC1),
    (1, W_TXBUF_CMD),
    (2, W_TXBUF_LOC2),
    (3, W_TXBUF_LOC3),
    (6, W_TXBUF_REPLY2),
    (7, W_TXBUF_REPLY1),
];

/// The device's events, in the order those of one time fire.
const SLOT_PRE_BEACON: u8 = 0;
const SLOT_TICK: u8 = 1;
const SLOT_TRANSMIT: u8 = 2;
const SLOT_RECEIVE: u8 = 3;
const SLOT_AIR: u8 = 4;
const SLOTS: u8 = 5;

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
    clock: Clock,
    transmitter: Transmitter,
    receiver: Receiver,
    /// The one other sender on the air, when the host has turned it on.
    access_point: Option<AccessPoint>,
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
            clock: Clock::default(),
            transmitter: Transmitter::default(),
            receiver: Receiver::default(),
            access_point: None,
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

    /// When each event slot is next due.
    fn dues(&self) -> [Option<u64>; SLOTS as usize] {
        [
            self.clock.pre_beacon_due(),
            self.clock.tick_due(),
            self.transmitter.due().map(master_time),
            self.receiver.due().map(master_time),
            self.access_point.as_ref().map(|ap| master_time(ap.due())),
        ]
    }

    /// Runs `change` and returns its result with what it asks for: the events it moved, and the
    /// interrupt, which is only the rise of the line (`wireless.md`, "Interrupts").
    pub(crate) fn watch<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> (T, Effect) {
        let (line, dues) = (self.irq_line(), self.dues());
        let result = change(self);
        let moved = dues.iter().zip(self.dues()).enumerate();
        let reschedule = moved.fold(0, |mask, (slot, (before, after))| {
            mask | SlotMask::from(*before != after) << slot
        });
        let rose = !line && self.irq_line();
        let requests = if rose {
            Requests::for_cpu::<false>(WIFI_IRQ)
        } else {
            Requests::default()
        };
        let effect = Effect {
            reschedule,
            ..Effect::raising(requests)
        };
        (result, effect)
    }

    /// The halfword at `offset` at master time `now`, with no side effect.
    fn peek_half(&self, offset: u32, now: u64) -> u16 {
        match place(offset) {
            Place::Register(at) => match read_from(at) {
                Some(at) if register(at).is_some() => {
                    self.derived_register(at, now).unwrap_or(self.get(at))
                }
                Some(_) => NOTHING,
                None => 0,
            },
            // TODO(hw-unverified): what the locked RAM reads (`wireless.md`, "Unverified").
            Place::Ram(_) if self.get(W_RAM_DISABLE) & RAM_LOCKED != 0 => NOTHING,
            Place::Ram(at) => self.ram_half(at),
            Place::Nothing => NOTHING,
        }
    }

    /// The halfword of a register that is worked out when it is read, or `None` for any other.
    fn derived_register(&self, at: u16, now: u64) -> Option<u16> {
        match at {
            W_TXBUSY => Some(self.busy_slots()),
            W_RXSTAT_OVF_IF => Some(self.statistics_at_half()),
            _ => self.timed_register(at, now),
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
            Place::Register(
                at @ (W_TX_ERR_COUNT
                | W_RX_COUNT
                | W_RXSTAT..=W_RXSTAT_LAST
                | W_CMD_STAT..=W_CMD_STAT_LAST),
            ) => {
                let count = self.get(at);
                self.set(at, 0);
                count
            }
            _ => self.peek_half(offset, now),
        }
    }

    /// A CPU's write of the halfword at `offset` at master time `now`.
    fn write_half(&mut self, offset: u32, value: u16, now: u64) {
        match place(offset) {
            Place::Register(at) => self.write_register(at, value, now),
            Place::Ram(_) if self.get(W_RAM_DISABLE) & RAM_LOCKED != 0 => {}
            Place::Ram(at) => self.set_ram_half(at, value),
            Place::Nothing => {}
        }
    }

    fn write_register(&mut self, at: u16, value: u16, now: u64) {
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
            W_IF => self.set(W_IF, before & (!value | self.held_flags())),
            W_IF_SET => self.raise(value & IF_SETTABLE),
            W_MODE_RST => self.mode_written(before, value),
            W_POWER_US => {
                self.clock_switched(now);
                self.update_power();
            }
            W_US_COUNTCNT => self.clock_switched(now),
            W_POWERSTATE => self.update_power(),
            W_POWERFORCE => self.force_written(),
            W_RXCNT if value & RXCNT_SET_CURSOR != 0 => {
                self.set(W_RXBUF_WRCSR, self.get(W_RXBUF_WR_ADDR));
            }
            W_TXBUF_WR_DATA => self.write_window(value),
            W_TXREQ_RESET => self.set(W_TXREQ_READ, self.get(W_TXREQ_READ) & !(value & REQUESTS)),
            W_TXREQ_SET => self.set(W_TXREQ_READ, self.get(W_TXREQ_READ) | value & REQUESTS),
            W_TXBUF_RESET => self.reset_slots(value),
            W_PREAMBLE => self
                .transmitter
                .set_short_preamble(value & SHORT_PREAMBLE != 0),
            W_BB_CNT | W_BB_WRITE | W_RF_DATA2 => self.write_chip_port(at, value),
            _ if clock::is_clock_register(at) => self.clock_written(at, value, now),
            _ => {}
        }
        if MAY_SEND.contains(&at) {
            self.send_next(microseconds_at(now));
        }
    }

    /// The flags an acknowledge cannot clear: a counter that is at 80h or more holds its own up.
    fn held_flags(&self) -> u16 {
        let errors = self.get(W_TX_ERR_COUNT) >= HALF;
        let statistics = self.statistics_at_half() != 0;
        (u16::from(errors) * IRQ_ERRORS_HALF) | (u16::from(statistics) * IRQ_STATISTICS_HALF)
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
    /// Every register holds only bits that exist, the RAM and the chips are whole, and the clock's
    /// events are where its counters put them.
    fn well_formed(&self, times: StateTimes) -> bool {
        registers::well_formed(&self.registers)
            && self.ram.len() == RAM_HALFWORDS
            && self.chips.well_formed()
            && self.clock.well_formed(times.now)
            && self.transmitter.well_formed(times.now)
            && self.receiver.well_formed(times.now)
            && self
                .access_point
                .as_ref()
                .is_none_or(|ap| ap.well_formed(times.now))
    }
}

/// The block does not answer while POWCNT2 bit 1 is 0.
// TODO(hw-unverified): reads 0, drops writes and keeps its state (`wireless.md`, "Unverified").
impl Device<false> for Wireless {
    fn peek(&self, offset: u32, width: Width, cx: Cx<'_>) -> u32 {
        if !cx.lines.wireless_powered {
            return 0;
        }
        let half = u32::from(self.peek_half(offset, cx.now));
        match width {
            Width::Byte => (half >> (8 * (offset & 1))) & 0xFF,
            Width::Half => half,
            Width::Word => half | u32::from(self.peek_half(offset + 2, cx.now)) << 16,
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
        let ((), effect) = self.watch(|w| w.write_half(offset, value as u16, cx.now));
        if width == Width::Half {
            return effect;
        }
        let ((), last) = self.watch(|w| w.write_half(offset + 2, (value >> 16) as u16, cx.now));
        effect.merge(last)
    }

    const SLOTS: u8 = SLOTS;

    fn slot_due(&self, slot: u8) -> Option<u64> {
        self.dues().get(usize::from(slot)).copied().flatten()
    }

    /// An event of the block. Its own slot is always replaced: its next time may be the one it had.
    // TODO(hw-unverified): the block goes on while POWCNT2 keeps it from answering (`wireless.md`,
    // "Unverified").
    fn slot_fire(&mut self, slot: u8, _now: u64) -> Fired {
        let ((), mut effect) = self.watch(|w| match slot {
            SLOT_PRE_BEACON => w.pre_beacon(),
            SLOT_TICK => w.tick(),
            SLOT_TRANSMIT => w.transmit_step(),
            SLOT_RECEIVE => w.receive_step(),
            SLOT_AIR => w.air_step(),
            _ => {}
        });
        effect.reschedule |= 1 << slot;
        Fired {
            effect,
            transfer: None,
        }
    }
}
