// SPDX-License-Identifier: Apache-2.0
//! The two CPUs' bus views: `Memory` for RAM, `Io` for the registers and the scheduler, borrowed
//! together for one step (`docs/hw/arm9-memory-map.md`, `docs/hw/wramcnt.md`). The ARM9 view adds
//! the TCM configuration copied from CP15 before the step.

use super::Memory;
use super::access::{Arm7Timing, Arm9Timing, CODE, CacheMap, PAGE_BITS, READ, WRITE, is_wireless};
use crate::cpu::{Bus, Cp15, Tcm};
use crate::io::device::{Width, Written};
use crate::io::map::{Owner, decode};
use crate::io::{At, Io};
use crate::scheduler::Scheduler;

/// Both TCM regions as CP15 resolves them (`docs/hw/cp15.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcmConfig {
    /// Instruction TCM.
    pub(crate) itcm: Tcm,
    /// Data TCM.
    pub(crate) dtcm: Tcm,
}

impl TcmConfig {
    /// No TCM at all: what the ARM7 has.
    pub(crate) const NONE: Self = Self {
        itcm: Tcm {
            base: 0,
            size: 0,
            enabled: false,
            load_mode: false,
        },
        dtcm: Tcm {
            base: 0,
            size: 0,
            enabled: false,
            load_mode: false,
        },
    };

    /// Copies both regions from CP15. A CP15 write therefore takes effect from the next step.
    pub(crate) fn from_cp15(cp15: &Cp15) -> Self {
        Self {
            itcm: cp15.itcm(),
            dtcm: cp15.dtcm(),
        }
    }
}

/// What CPU `ARM9` reads at `addr` without side effects: the peek the debugger and the runner
/// use. Memory answers first; what it does not hold is read from the register devices at master
/// time `now`, and IPCFIFORECV shows its next word without taking it. Nothing here needs the
/// scheduler.
pub(crate) fn peek<const ARM9: bool, const N: usize>(
    memory: &Memory,
    io: &Io,
    tcm: &TcmConfig,
    rom: &[u8],
    now: u64,
    addr: u32,
) -> [u8; N] {
    let addr = addr & !(N as u32 - 1);
    memory
        .load::<ARM9, N>(tcm, addr)
        .unwrap_or_else(|| read_registers::<ARM9, N>(memory, io, rom, now, addr))
}

/// What CPU `ARM9` finds at `addr` when it fetches an instruction, without side effects: the
/// disassembler's read. It differs from [`peek`] where the data and the instruction side differ,
/// the DTCM (an instruction fetch does not see it) and a load-mode ITCM.
pub(crate) fn peek_fetch<const ARM9: bool, const N: usize>(
    memory: &Memory,
    io: &Io,
    tcm: &TcmConfig,
    rom: &[u8],
    now: u64,
    addr: u32,
) -> [u8; N] {
    let addr = addr & !(N as u32 - 1);
    memory
        .fetch::<ARM9, N>(tcm, addr)
        .unwrap_or_else(|| read_registers::<ARM9, N>(memory, io, rom, now, addr))
}

/// The `N` bytes of a register access, as the one value a device takes.
fn pack<const N: usize>(bytes: [u8; N]) -> u32 {
    bytes
        .iter()
        .enumerate()
        .fold(0, |value, (i, &byte)| value | u32::from(byte) << (8 * i))
}

/// A device's answer as the `N` bytes the CPU reads.
fn unpack<const N: usize>(value: u32) -> [u8; N] {
    std::array::from_fn(|i| value.wrapping_shr(8 * i as u32) as u8)
}

/// What `owner` answers for a read of `width`, with no side effect: `Memory` for the
/// memory-control block, a device for any other register, 0 where nothing holds the address.
/// The one place an [`Owner`] is routed for a read; a data read that has a side effect
/// ([`Access::read_registers`]) handles its devices itself and sends the rest here.
// TODO(phase3): the I/O registers of the other blocks arrive with their issues.
fn peek_owner<const ARM9: bool>(
    memory: &Memory,
    io: &Io,
    rom: &[u8],
    now: u64,
    owner: Option<Owner>,
    width: Width,
) -> u32 {
    match owner {
        Some(Owner::Memory(offset)) => memory.read_control::<ARM9>(offset, width),
        Some(Owner::Io(port, offset)) => io.peek::<ARM9>(port, offset, width, now, rom),
        None => 0,
    }
}

/// The register devices' answer for a read of `N` bytes at `addr`, with no side effect: the
/// address is decoded once and one owner answers.
fn read_registers<const ARM9: bool, const N: usize>(
    memory: &Memory,
    io: &Io,
    rom: &[u8],
    now: u64,
    addr: u32,
) -> [u8; N] {
    let owner = decode::<ARM9>(addr);
    unpack(peek_owner::<ARM9>(
        memory,
        io,
        rom,
        now,
        owner,
        Width::of::<N>(),
    ))
}

/// One CPU's access to the bus for a step: the logic both views share, generic over which CPU.
struct Access<'a, const ARM9: bool> {
    memory: &'a mut Memory,
    io: &'a mut Io,
    scheduler: &'a mut Scheduler,
    rom: &'a [u8],
    tcm: TcmConfig,
    now: u64,
    floor: u64,
}

impl<'a, const ARM9: bool> Access<'a, ARM9> {
    fn fetch<const N: usize>(&mut self, addr: u32) -> [u8; N] {
        let addr = addr & !(N as u32 - 1);
        self.memory
            .fetch::<ARM9, N>(&self.tcm, addr)
            .unwrap_or_else(|| {
                read_registers::<ARM9, N>(self.memory, self.io, self.rom, self.now, addr)
            })
    }

    /// A data read as the CPU does it: a read of IPCFIFORECV takes a word out of the FIFO and can
    /// set the error flag. [`peek`] is the read without that.
    fn read<const N: usize>(&mut self, addr: u32) -> [u8; N] {
        let addr = addr & !(N as u32 - 1);
        self.memory
            .load::<ARM9, N>(&self.tcm, addr)
            .unwrap_or_else(|| self.read_registers(addr))
    }

    /// A data write. It returns the master cycles the access held its CPU, which only a write to a
    /// full geometry FIFO does (`geometry-engine.md`, "The FIFO IRQ, the DMA start and the stall"),
    /// and whether it asked the CPU to halt.
    fn write<const N: usize>(&mut self, addr: u32, bytes: [u8; N]) -> Written {
        let addr = addr & !(N as u32 - 1);
        if self.memory.store::<ARM9, N>(&self.tcm, addr, bytes) {
            Written::default()
        } else {
            self.write_registers(addr, bytes)
        }
    }

    /// The slow path for a read: the address is decoded once and one device answers. An address
    /// no device holds reads 0.
    fn read_registers<const N: usize>(&mut self, addr: u32) -> [u8; N] {
        let width = Width::of::<N>();
        unpack(match decode::<ARM9>(addr) {
            Some(Owner::Io(port, offset)) => {
                let at = self.at();
                self.io
                    .read::<ARM9>(self.scheduler, at, port, offset, width)
            }
            owner => peek_owner::<ARM9>(self.memory, self.io, self.rom, self.now, owner, width),
        })
    }

    /// The slow path for a write: the address is decoded once and one device takes the access
    /// (or `Memory`, for the memory-control block); an unmapped address ignores the write.
    // TODO(hw-unverified): a byte on no register is dropped (`arm9-memory-map.md`, "Unverified").
    fn write_registers<const N: usize>(&mut self, addr: u32, bytes: [u8; N]) -> Written {
        let width = Width::of::<N>();
        let value = pack(bytes);
        match decode::<ARM9>(addr) {
            Some(Owner::Memory(offset)) => {
                self.memory.write_control::<ARM9>(offset, width, value);
                Written::default()
            }
            Some(Owner::Io(port, offset)) => {
                let at = self.at();
                self.io
                    .write::<ARM9>(self.scheduler, at, port, offset, width, value)
            }
            None => Written::default(),
        }
    }

    /// The time of this access, and the earliest an event it schedules may fire. An overflow
    /// event never lies before the end of the instruction that scheduled it. The caller hands
    /// that time in as `floor`, because a step's cost is known only once it ends: on the ARM9 it
    /// is one instruction cost past the clock; the ARM7's step leaves the master clock where it
    /// is (`timers.md`, "Model"). A DMA unit's write is not an instruction: `Machine::run_dma` passes the
    /// clock itself (`dma.md`, "Model").
    // TODO(hw-unverified): an ARM7 event is floored at the master clock, which the ARM9 has
    // already carried to the round's stop (`scheduler.md`, "Unverified").
    fn at(&self) -> At<'a> {
        At {
            now: self.now,
            floor: self.floor,
            rom: self.rom,
        }
    }
}

/// The ARM9's bus: a short-lived view over `Memory`, `Io` and the scheduler, with the TCM
/// configuration copied from CP15. It is not state, so it may hold borrows (AGENTS.md §2 rule 5
/// covers state only).
///
/// One view may serve a whole batch of instructions (`begin_step`, `follow_cp15`): it is the step
/// context of the run loop, by design, so the loop pays for the borrows and the TCM decode once.
/// A separate context struct next to the view would add a borrow and a second thing to keep in
/// sync with it.
///
/// `now` is the ARM9's clock in master cycles, as of the access: a timer register reads the
/// counter as of it (`docs/hw/timers.md`, "Model"). The view starts at the master clock, with
/// `floor` at `now`; [`Arm9View::begin_step`] is the only way to change either.
pub struct Arm9View<'a> {
    memory: &'a mut Memory,
    io: &'a mut Io,
    scheduler: &'a mut Scheduler,
    rom: &'a [u8],
    tcm: TcmConfig,
    now: u64,
    floor: u64,
    /// Master cycles the step's writes have held the ARM9 so far ([`Arm9View::take_stall`]).
    stalled: u64,
    /// The master time the ARM9 is held until (a write to a full geometry FIFO, a DMA burst into
    /// it, a DMA that has the bus): the run loop skips to it, or to the next event, without running
    /// instructions
    /// (`geometry-engine.md`, "The FIFO IRQ, the DMA start and the stall").
    hold_until: u64,
    /// What the caches and the write buffer serve; nothing until [`Arm9View::follow_cp15`].
    cache: CacheMap,
    /// What the accesses of the instruction in progress have cost.
    timing: Arm9Timing,
    /// The number of the last page an opcode came from without the bus, or [`NO_PAGE`]: code stays
    /// in one page for long, so most fetches ask nothing else.
    free_code_page: u32,
    /// The number of the last page of data looked up outside the TCMs, or [`NO_PAGE`], and what of it
    /// is served without the bus.
    data_page: (u32, u8),
    /// The master time until which a DMA of the ARM9's has the bus (`dma.md`, "The CPU during a
    /// transfer"); at or before `now` the bus is free.
    bus_taken_until: u64,
    /// The step asked for the bus while a DMA had it. Every access from then on does nothing: the caller
    /// undoes the step and runs it when the bus is free.
    refused: bool,
}

/// No page has this number.
const NO_PAGE: u32 = u32::MAX;

impl<'a> Arm9View<'a> {
    /// Builds the view at the master clock, which is the ARM9's. `floor` is `now` too: the
    /// earliest an event may fire is the clock itself, which is what a DMA unit's write needs (a
    /// unit is not an instruction, so an event it queues waits for the next round and fires at
    /// `now`; `dma.md`, "Model"). An instruction raises the floor to its end through
    /// [`Arm9View::begin_step`].
    pub(crate) fn new(
        memory: &'a mut Memory,
        io: &'a mut Io,
        scheduler: &'a mut Scheduler,
        rom: &'a [u8],
        tcm: TcmConfig,
    ) -> Self {
        let now = scheduler.now();
        Self {
            memory,
            io,
            scheduler,
            rom,
            tcm,
            now,
            floor: now,
            stalled: 0,
            hold_until: 0,
            cache: CacheMap::NONE,
            timing: Arm9Timing::default(),
            free_code_page: NO_PAGE,
            data_page: (NO_PAGE, 0),
            bus_taken_until: 0,
            refused: false,
        }
    }

    /// Master cycles the accesses of the instruction in progress took (`docs/hw/memory-timing.md`,
    /// "ARM9"), without a wait for the geometry FIFO.
    pub(crate) fn spent(&self) -> u64 {
        self.timing.spent()
    }

    /// A CP15 write may have moved a TCM (`docs/hw/arm9-memory-map.md`) or a cached region: the next
    /// instruction sees them where `cp15` has them.
    pub(crate) fn follow_cp15(&mut self, cp15: &Cp15) {
        self.tcm = TcmConfig::from_cp15(cp15);
        self.cache = CacheMap::from_cp15(cp15);
        self.free_code_page = NO_PAGE;
        self.data_page = (NO_PAGE, 0);
    }

    /// Times an opcode fetch of `size` bytes; false when a DMA has the bus it needs.
    fn time_fetch(&mut self, addr: u32, size: u32) -> bool {
        let page = addr >> PAGE_BITS;
        if page == self.free_code_page {
            return true;
        }
        let itcm = &self.tcm.itcm;
        if itcm.serves_fetch(addr) {
            // An ITCM smaller than a page does not hold all of it.
            if itcm.size.is_multiple_of(1 << PAGE_BITS) {
                self.free_code_page = page;
            }
        } else if self.cache.served(addr) & CODE != 0 {
            self.free_code_page = page;
        } else {
            self.refused |= self.now < self.bus_taken_until;
            self.timing.fetch(addr, size);
        }
        !self.refused
    }

    /// Times a data access of `size` bytes, a write when `write`; false when a DMA has the bus it needs.
    // TODO(hw-unverified): a buffered write needs no bus, during a DMA too (`dma.md`, "Unverified").
    fn time_data(&mut self, addr: u32, size: u32, write: bool) -> bool {
        if self.tcm.itcm.serves_data(addr, write) || self.tcm.dtcm.serves_data(addr, write) {
            self.timing.free_data();
            return !self.refused;
        }
        let page = addr >> PAGE_BITS;
        if page != self.data_page.0 {
            self.data_page = (page, self.cache.served(addr));
        }
        if self.data_page.1 & (if write { WRITE } else { READ }) != 0 {
            self.timing.free_data();
        } else {
            self.refused |= self.now < self.bus_taken_until;
            self.timing.data(addr, size);
        }
        !self.refused
    }

    /// The view is the CPU's and not a DMA unit's: it gets the bus when the ARM9's transfers under way
    /// have ended.
    pub(crate) fn behind_dma(mut self) -> Self {
        self.bus_taken_until = self.io.dma9().bus_taken_until();
        self
    }

    /// Whether a DMA has the bus at the ARM9's clock, so a step may be refused it.
    pub(crate) fn bus_taken(&self) -> bool {
        self.clock() < self.bus_taken_until
    }

    /// Whether the step in progress asked for the bus while a DMA had it.
    pub(crate) fn refused(&self) -> bool {
        self.refused
    }

    /// Holds the ARM9 until the DMA is done with the bus.
    pub(crate) fn wait_for_the_bus(&mut self) {
        self.hold(self.bus_taken_until);
    }

    /// The ARM9 is held until `time` already: the machine's saved hold.
    pub(crate) fn with_hold(mut self, time: u64) -> Self {
        self.hold_until = time;
        self
    }

    /// The master time the ARM9 is held until; at or before the clock it is not held.
    pub(crate) fn hold_until(&self) -> u64 {
        self.hold_until
    }

    /// Holds the ARM9 until `time` at least.
    pub(crate) fn hold(&mut self, time: u64) {
        self.hold_until = self.hold_until.max(time);
    }

    /// The master cycles the step's writes held the ARM9, which the caller adds to the instruction's
    /// cost; reading it clears it.
    pub(crate) fn take_stall(&mut self) -> u64 {
        std::mem::take(&mut self.stalled)
    }

    /// A write held the ARM9 for `cycles`: later accesses of the step happen that much later, and
    /// an event the step schedules cannot fire before the step's new end.
    fn stall(&mut self, cycles: u64) {
        self.stalled = self.stalled.saturating_add(cycles);
        self.now = self.now.saturating_add(cycles);
        self.floor = self.floor.saturating_add(cycles);
    }

    /// A new instruction starts at the ARM9 clock `now`; an event it schedules fires no earlier
    /// than `floor`. The view is kept across a batch of instructions and told each one's times.
    pub(crate) fn begin_step(&mut self, now: u64, floor: u64) {
        self.now = now;
        self.floor = floor;
        self.timing = Arm9Timing::default();
        self.refused = false;
    }

    /// The register devices, for the interrupt line and the wake test between instructions.
    pub(crate) fn io(&self) -> &Io {
        self.io
    }

    /// The master clock, which is the ARM9's.
    pub(crate) fn clock(&self) -> u64 {
        self.scheduler.now()
    }

    /// The time of the earliest queued event.
    pub(crate) fn next_event_time(&self) -> Option<u64> {
        self.scheduler.next_time()
    }

    /// Advances the master clock by `cycles`: the instruction's cost.
    pub(crate) fn advance(&mut self, cycles: u64) {
        self.scheduler.advance(cycles);
    }

    fn access(&mut self) -> Access<'_, true> {
        Access {
            memory: self.memory,
            io: self.io,
            scheduler: self.scheduler,
            rom: self.rom,
            tcm: self.tcm,
            now: self.now,
            floor: self.floor,
        }
    }
}

impl Bus for Arm9View<'_> {
    fn fetch32(&mut self, addr: u32) -> u32 {
        if !self.time_fetch(addr, 4) {
            return 0;
        }
        u32::from_le_bytes(self.access().fetch(addr))
    }
    fn fetch16(&mut self, addr: u32) -> u16 {
        if !self.time_fetch(addr, 2) {
            return 0;
        }
        u16::from_le_bytes(self.access().fetch(addr))
    }
    fn read8(&mut self, addr: u32) -> u8 {
        if !self.time_data(addr, 1, false) {
            return 0;
        }
        u8::from_le_bytes(self.access().read(addr))
    }
    fn read16(&mut self, addr: u32) -> u16 {
        if !self.time_data(addr, 2, false) {
            return 0;
        }
        u16::from_le_bytes(self.access().read(addr))
    }
    fn read32(&mut self, addr: u32) -> u32 {
        if !self.time_data(addr, 4, false) {
            return 0;
        }
        u32::from_le_bytes(self.access().read(addr))
    }
    fn write8(&mut self, addr: u32, value: u8) {
        if !self.time_data(addr, 1, true) {
            return;
        }
        let written = self.access().write(addr, value.to_le_bytes());
        self.stall(written.stall);
    }
    fn write16(&mut self, addr: u32, value: u16) {
        if !self.time_data(addr, 2, true) {
            return;
        }
        let written = self.access().write(addr, value.to_le_bytes());
        self.stall(written.stall);
    }
    fn write32(&mut self, addr: u32, value: u32) {
        if !self.time_data(addr, 4, true) {
            return;
        }
        let written = self.access().write(addr, value.to_le_bytes());
        self.stall(written.stall);
    }
}

/// The ARM7's bus: the same shape as the ARM9's without a TCM. It reaches main RAM, the shared
/// WRAM it owns, its own WRAM and WRAMSTAT (`docs/hw/wramcnt.md`) through the ARM7's own page
/// table, and its own registers through `Io`. Not state.
///
/// Like the ARM9's, one view serves a batch of instructions: it is the run loop's step context,
/// so the loop pays for the borrows once.
///
/// The view holds the ARM7's clock in master cycles, which runs apart from the scheduler's
/// (`docs/hw/scheduler.md`); [`Arm7View::advance`] moves it and the caller writes it back when
/// the batch ends. `now` is the clock as of the access. The view starts with `now` at the clock
/// and `floor` at the master clock; [`Arm7View::begin_step`] is the only way to change either.
pub struct Arm7View<'a> {
    memory: &'a mut Memory,
    io: &'a mut Io,
    scheduler: &'a mut Scheduler,
    rom: &'a [u8],
    clock: u64,
    now: u64,
    floor: u64,
    /// A write asked the ARM7 to halt and the owner of the view has not taken it yet
    /// ([`Arm7View::take_halt`]).
    halt: bool,
    /// What the accesses of the instruction in progress have cost.
    timing: Arm7Timing,
}

impl<'a> Arm7View<'a> {
    /// Builds the view at the ARM7 clock `clock`, in master cycles. `floor` is the master clock:
    /// the earliest an event the step schedules may fire, since the ARM7's step leaves the master
    /// clock where it is (`timers.md`, "Model"). A running machine builds its ARM7 views through
    /// `Machine::with_arm7_bus`, which acts on a halt request; boot and test code build them here.
    pub(crate) fn new(
        memory: &'a mut Memory,
        io: &'a mut Io,
        scheduler: &'a mut Scheduler,
        rom: &'a [u8],
        clock: u64,
    ) -> Self {
        let floor = scheduler.now();
        Self {
            memory,
            io,
            scheduler,
            rom,
            clock,
            now: clock,
            floor,
            halt: false,
            timing: Arm7Timing::default(),
        }
    }

    /// Goes on from the timing state `timing`, which the machine kept from the last instruction.
    pub(crate) fn with_timing(mut self, timing: Arm7Timing) -> Self {
        self.timing = timing;
        self
    }

    /// What the accesses of the instruction in progress took, and where its fetches go on.
    pub(crate) fn timing(&self) -> Arm7Timing {
        self.timing
    }

    /// A new instruction starts at the ARM7 clock `now`; an event it schedules fires no earlier
    /// than `floor`, the master clock. The view is kept across a batch of instructions.
    pub(crate) fn begin_step(&mut self, now: u64, floor: u64) {
        self.now = now;
        self.floor = floor;
        self.timing.begin();
    }

    /// The register devices, for the interrupt line and the wake test between instructions.
    pub(crate) fn io(&self) -> &Io {
        self.io
    }

    /// The ARM7's clock.
    pub(crate) fn clock(&self) -> u64 {
        self.clock
    }

    /// Advances the ARM7's clock by `cycles`: the instruction's cost. The master clock stays.
    pub(crate) fn advance(&mut self, cycles: u64) {
        self.clock = self.clock.saturating_add(cycles);
    }

    /// Whether a write through this view asked the ARM7 to halt (a HALTCNT write of the halt mode),
    /// once per request. The halt travels with the access that made it, so it is the view's owner,
    /// which holds the CPU, that acts on it (`interrupts.md`, "HALTCNT").
    pub(crate) fn take_halt(&mut self) -> bool {
        std::mem::take(&mut self.halt)
    }

    /// Times a data access of `size` bytes: the wireless block has waits of its own.
    fn time_data(&mut self, addr: u32, size: u32) {
        if is_wireless(addr) {
            let wait = self.io.cart().wireless_wait();
            self.timing.wireless_data(addr, size, wait);
        } else {
            self.timing.data(addr, size);
        }
    }

    /// The master clock, which the ARM7's steps leave where it is.
    pub(crate) fn master_clock(&self) -> u64 {
        self.scheduler.now()
    }

    fn access(&mut self) -> Access<'_, false> {
        Access {
            memory: self.memory,
            io: self.io,
            scheduler: self.scheduler,
            rom: self.rom,
            tcm: TcmConfig::NONE,
            now: self.now,
            floor: self.floor,
        }
    }
}

impl Bus for Arm7View<'_> {
    fn branch(&mut self) {
        self.timing.branch();
    }
    fn fetch32(&mut self, addr: u32) -> u32 {
        self.timing.fetch(addr, 4);
        u32::from_le_bytes(self.access().fetch(addr))
    }
    fn fetch16(&mut self, addr: u32) -> u16 {
        self.timing.fetch(addr, 2);
        u16::from_le_bytes(self.access().fetch(addr))
    }
    fn read8(&mut self, addr: u32) -> u8 {
        self.time_data(addr, 1);
        u8::from_le_bytes(self.access().read(addr))
    }
    fn read16(&mut self, addr: u32) -> u16 {
        self.time_data(addr, 2);
        u16::from_le_bytes(self.access().read(addr))
    }
    fn read32(&mut self, addr: u32) -> u32 {
        self.time_data(addr, 4);
        u32::from_le_bytes(self.access().read(addr))
    }
    // The ARM7 cannot reach the geometry block, the only source of a stall.
    fn write8(&mut self, addr: u32, value: u8) {
        self.time_data(addr, 1);
        let written = self.access().write(addr, value.to_le_bytes());
        debug_assert_eq!(written.stall, 0, "the ARM7 never stalls");
        self.halt |= written.halt;
    }
    fn write16(&mut self, addr: u32, value: u16) {
        self.time_data(addr, 2);
        let written = self.access().write(addr, value.to_le_bytes());
        debug_assert_eq!(written.stall, 0, "the ARM7 never stalls");
        self.halt |= written.halt;
    }
    fn write32(&mut self, addr: u32, value: u32) {
        self.time_data(addr, 4);
        let written = self.access().write(addr, value.to_le_bytes());
        debug_assert_eq!(written.stall, 0, "the ARM7 never stalls");
        self.halt |= written.halt;
    }
}
