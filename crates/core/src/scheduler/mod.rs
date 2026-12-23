// SPDX-License-Identifier: Apache-2.0
//! The event scheduler and the ARM9/ARM7 interleaving (`docs/hw/scheduler.md`).
//!
//! Events sit in a binary heap ordered by `(time, priority of the kind)`; the queue holds at most
//! one event of each kind. A round runs the ARM9, then the ARM7,
//! then the events due where the ARM9 stopped: the round's target, or earlier when the ARM9
//! queued an event before it; see [`run_round`].

use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

use crate::bus::MAX_ARM9_STEP;
use crate::cpu::ARM7_INSTRUCTION_COST;
use crate::io::DeviceId;
use crate::spu::OUTPUT_SAMPLE_CYCLES;

/// ARM9 cycles per line: 355 dots x 6 bus cycles x 2 (`display-timing.md`, "Frame layout").
pub const LINE_CYCLES: u64 = 355 * 6 * 2;
/// ARM9 cycles from the start of a line to its HBlank: 1,606 bus cycles x 2
/// (`display-timing.md`, "Flags").
// TODO(hw-unverified): one point for both CPUs (`display-timing.md`, "Unverified").
pub const HBLANK_START_CYCLES: u64 = 1_606 * 2;
/// The master clock the scheduler counts, in Hz: the ARM9 clock, twice the 33.513982 MHz bus and
/// ARM7 clock (`scheduler.md`, "Clocks"). A host derives the frame period and the output sample
/// rate from it; it never enters emulation.
pub const MASTER_CLOCK_HZ: u64 = 67_027_964;
/// ARM9 cycles per frame: 263 lines (`scheduler.md`, "Frame timing").
pub const FRAME_CYCLES: u64 = 263 * LINE_CYCLES;
/// Longest stretch one CPU runs before the other catches up, in master cycles (`scheduler.md`,
/// "Interleaving"). A model choice, not a hardware fact.
// TODO(hw-unverified): see `scheduler.md`, "Unverified". Decided in #102.
pub const SLICE: u64 = 64;
/// The most one CPU's clock lags the other's inside a round, and so the most an event is late: a
/// slice, and the ARM9 instruction that began just before its end (`scheduler.md`, "Interleaving").
pub(crate) const MAX_LAG: u64 = SLICE + MAX_ARM9_STEP;
/// Events the queue holds without growing: the line events and every event slot the
/// devices register ([`crate::io::EVENT_SLOTS`]: the timers and the DMA starts of both CPUs).
/// Reserved up front so scheduling on the hot path does not allocate.
const EVENT_CAPACITY: usize = LineEvent::ALL.len() + 1 + crate::io::EVENT_SLOTS;

/// The latest time the clock or an event may hold, about 2,180 years of emulated time. A
/// savestate beyond it is refused, so line starts never reach the saturation point of `u64`.
pub const MAX_TIME: u64 = 1 << 62;

/// The machine's own events: the two a line has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEvent {
    /// A line begins: VCOUNT advances and the next line start is scheduled. The start of line 0
    /// ends the frame, which draws the screens (`display-timing.md`).
    Start,
    /// HBlank begins in the current line and the next one is scheduled.
    HBlank,
}

impl LineEvent {
    /// Every line event, for sizing the queue.
    pub const ALL: [LineEvent; 2] = [LineEvent::Start, LineEvent::HBlank];
}

/// What an event does when it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    /// One of the machine's own events.
    Line(LineEvent),
    /// An output sample of the sound unit is due: the mixer reads every channel and the next one is
    /// scheduled. It is a kind of its own, not a device slot: it is no register's schedule but a
    /// fixed grid of the clock, `k * OUTPUT_SAMPLE_CYCLES`, so a load rebuilds the next one from the
    /// clock alone and the sound unit keeps no slot for it (`spu.md`, "Output samples";
    /// `scheduler.md`).
    Sample,
    /// One event slot of a registered device (`Device::SLOTS`): a timer's overflow, a DMA
    /// channel's start. The device says what it does when it fires, so adding a device with
    /// events adds no variant here (`timers.md`, "Model"; `dma.md`, "Model").
    Slot {
        /// The device the slot belongs to.
        device: DeviceId,
        /// Whether it is the ARM9's copy of the device; the ARM7's otherwise.
        arm9: bool,
        /// Which of the device's slots, from 0.
        slot: u8,
    },
}

impl EventKind {
    /// Where the kind sorts among events at the same time (`scheduler.md`, "Events"): line start,
    /// HBlank start, the output sample, then device slots by registration order of the device, the ARM9's copy before
    /// the ARM7's, lower slot first. The registry fixes the device order: timers before DMA.
    /// Explicit, not derived: `bool` sorts `false` first, so `arm9` is negated on purpose or the
    /// ARM7 would go ahead.
    // TODO(hw-unverified): the order is a model choice (`scheduler.md`, "Unverified").
    fn priority(self) -> (u8, u8, u8, u8) {
        match self {
            Self::Line(LineEvent::Start) => (0, 0, 0, 0),
            Self::Line(LineEvent::HBlank) => (0, 1, 0, 0),
            Self::Sample => (0, 2, 0, 0),
            Self::Slot { device, arm9, slot } => (1, device as u8, u8::from(!arm9), slot),
        }
    }
}

/// One scheduled event, ordered by `(time, priority of the kind)`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Event {
    /// Master-clock time at which it fires.
    pub time: u64,
    /// Order in which it was scheduled in this run. Not saved and not part of the order: it only
    /// tells an event queued before a dispatch from one a handler queued during it.
    pub seq: u64,
    /// What it does.
    pub kind: EventKind,
}

// Ordered by `(time, priority)` only, so `Ord` agrees with `PartialEq`. `seq` is not part of the
// order: it is read only by the dispatch guard (`pop_due_before`).
impl Ord for Event {
    fn cmp(&self, other: &Self) -> Ordering {
        self.time
            .cmp(&other.time)
            .then_with(|| self.kind.priority().cmp(&other.kind.priority()))
    }
}

impl PartialOrd for Event {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Two events are equal when they fire at the same time and do the same thing; `seq` is
/// bookkeeping of one run, so a rebuilt queue equals the one it was rebuilt from.
impl PartialEq for Event {
    fn eq(&self, other: &Self) -> bool {
        self.time == other.time && self.kind == other.kind
    }
}

impl Eq for Event {}

/// A binary heap does not implement `PartialEq`. The queue holds at most one event of each kind,
/// so two queues are equal when each event of one is in the other; no allocation.
#[derive(Clone, Debug)]
struct Queue(BinaryHeap<Reverse<Event>>);

impl Queue {
    fn new() -> Self {
        Self(BinaryHeap::with_capacity(EVENT_CAPACITY))
    }
}

impl PartialEq for Queue {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .all(|event| other.0.iter().any(|other_event| other_event == event))
    }
}

impl Eq for Queue {}

/// The master clock and the pending events (`docs/hw/scheduler.md`).
///
/// Decided in #102 (a binary heap) and #112: keyed by `(time, priority of the kind)`, and not
/// saved. Only `now` is; a load rebuilds the queue from the devices (`Machine::schedule_events`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scheduler {
    pub(crate) now: u64,
    // Runtime only: the dispatch guard's counter (see `Event::seq`).
    #[serde(skip)]
    pub(crate) next_seq: u64,
    #[serde(skip, default = "Queue::new")]
    queue: Queue,
}

/// Equal when the clock and the pending events are; `next_seq` is bookkeeping of one run, which
/// a loaded machine does not share with the one it was saved from.
impl PartialEq for Scheduler {
    fn eq(&self, other: &Self) -> bool {
        self.now == other.now && self.queue == other.queue
    }
}

impl Eq for Scheduler {}

impl Scheduler {
    /// A scheduler at time 0 with no events.
    pub fn new() -> Self {
        Self {
            now: 0,
            next_seq: 0,
            queue: Queue::new(),
        }
    }

    /// The master clock: how far the ARM9 has run, in ARM9 cycles.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Adds an event at `time`. Among events at the same time it fires in the order of its kind's
    /// priority, not of scheduling (`scheduler.md`, "Events").
    pub(crate) fn schedule(&mut self, time: u64, kind: EventKind) {
        let seq = self.next_seq;
        // A u64 counter cannot realistically wrap; wrapping keeps a hand-made state from panicking.
        self.next_seq = seq.wrapping_add(1);
        self.queue.0.push(Reverse(Event { time, seq, kind }));
    }

    /// The time of the earliest pending event.
    pub(crate) fn next_time(&self) -> Option<u64> {
        self.queue.0.peek().map(|Reverse(event)| event.time)
    }

    /// Removes and returns the earliest event whose time is not after `now`.
    #[cfg(test)]
    pub(crate) fn pop_due(&mut self, now: u64) -> Option<Event> {
        match self.next_time() {
            Some(time) if time <= now => self.queue.0.pop().map(|Reverse(event)| event),
            _ => None,
        }
    }

    /// Removes every pending event of `kind`. The queue holds at most 24 events, so the scan is
    /// cheap and allocates nothing.
    pub(crate) fn cancel(&mut self, kind: EventKind) {
        self.queue.0.retain(|Reverse(event)| event.kind != kind);
    }

    /// The pending events in firing order.
    // The debugger's scheduler event timeline (#59) will show them.
    pub fn pending(&self) -> Vec<Event> {
        let mut events: Vec<Event> = self.queue.0.iter().map(|&Reverse(event)| event).collect();
        events.sort();
        events
    }

    /// Advances the master clock by `cycles`. Saturates: time never runs backwards.
    pub(crate) fn advance(&mut self, cycles: u64) {
        self.now = self.now.saturating_add(cycles);
    }

    /// Like [`Scheduler::pop_due`], but only an event scheduled before the sequence number
    /// `before_seq`. An event a handler schedules waits for the next round.
    pub(crate) fn pop_due_before(&mut self, now: u64, before_seq: u64) -> Option<Event> {
        match self.queue.0.peek() {
            Some(Reverse(event)) if event.time <= now && event.seq < before_seq => {
                self.queue.0.pop().map(|Reverse(event)| event)
            }
            _ => None,
        }
    }

    /// Whether decoded state keeps the invariant the run loop relies on: `now` is not above
    /// `MAX_TIME` (`scheduler.md`, "Savestate checks"). The queue is not saved, so it has none.
    pub(crate) fn is_well_formed(&self) -> bool {
        self.now <= MAX_TIME
    }

    /// The first line start strictly after `now`: line starts sit on the grid
    /// `k * LINE_CYCLES` (`scheduler.md`, "Savestate checks").
    pub(crate) fn next_line_start(now: u64) -> u64 {
        Self::next_on_grid(now, 0)
    }

    /// The first HBlank start strictly after `now`, on the grid
    /// `k * LINE_CYCLES + HBLANK_START_CYCLES`.
    pub(crate) fn next_hblank_start(now: u64) -> u64 {
        Self::next_on_grid(now, HBLANK_START_CYCLES)
    }

    /// The first output sample strictly after `now`, on the grid `k * OUTPUT_SAMPLE_CYCLES`.
    pub(crate) fn next_sample_time(now: u64) -> u64 {
        (now / OUTPUT_SAMPLE_CYCLES)
            .saturating_add(1)
            .saturating_mul(OUTPUT_SAMPLE_CYCLES)
    }

    fn next_on_grid(now: u64, offset: u64) -> u64 {
        match now.checked_sub(offset) {
            None => offset,
            Some(since) => (since / LINE_CYCLES)
                .saturating_add(1)
                .saturating_mul(LINE_CYCLES)
                .saturating_add(offset),
        }
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

/// What one round of the run loop drives. `Machine` implements it; a test implements it with a
/// recorder to pin the order of a round. Static dispatch only (AGENTS.md §2 rule 3).
pub(crate) trait Participants {
    fn scheduler(&mut self) -> &mut Scheduler;
    /// Runs the ARM9 until the master clock reaches `target` or the earliest queued event,
    /// whichever is earlier, checked before every instruction. It may queue events while it runs.
    /// Returns false when a stop condition of the host ended the run before `target`
    /// ([`Machine::run_until`](crate::Machine::run_until)); the round then resumes from the same
    /// target ([`Round`]).
    fn run_arm9_until(&mut self, target: u64) -> bool;
    /// Runs the ARM7 until its clock reaches `target`: where the ARM9 stopped, not the round's
    /// original target. Returns false when a stop condition ended the run early.
    fn run_arm7_until(&mut self, target: u64) -> bool;
    /// Handles a fired event.
    fn dispatch(&mut self, event: Event);
}

/// Fires every event due at `at` that was queued when this started, in `(time, seq)` order.
///
/// An event a handler schedules waits for the next round. If a clock ever saturated, an event
/// that reschedules itself into the past would otherwise be popped forever and hang the host.
fn dispatch_due<P: Participants>(participants: &mut P, at: u64) {
    let before_seq = participants.scheduler().next_seq;
    while let Some(event) = participants.scheduler().pop_due_before(at, before_seq) {
        participants.dispatch(event);
    }
}

/// A round in progress: what a stop in the middle of one must keep so that resuming it gives the
/// run an uninterrupted one would have (`scheduler.md`, "Run control"). Plain data, saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Round {
    /// Where the ARM9 runs to, fixed when the round began.
    pub(crate) target: u64,
    /// Where the ARM9 stopped, once it has: the ARM7 runs to it and the events due at it fire.
    pub(crate) stop: Option<u64>,
}

impl Round {
    /// Whether the round is one a run can leave behind, at master time `now` with the ARM7 at
    /// `arm7_clock`, for a savestate load: the ARM9 is on its way to the target, or has stopped at
    /// `now` and the ARM7 is catching up; and the ARM7 lags by what one round can leave.
    pub(crate) fn well_formed(&self, now: u64, arm7_clock: u64) -> bool {
        let times = match self.stop {
            None => self.target <= MAX_TIME && self.target >= now,
            Some(stop) => stop == now,
        };
        times && now.saturating_sub(arm7_clock) <= MAX_LAG
    }
}

/// Starts a round: the target is the earlier of the next event and `now + SLICE`, and never before
/// `now`.
pub(crate) fn begin_round<P: Participants>(participants: &mut P) -> Round {
    let scheduler = participants.scheduler();
    let horizon = scheduler.now.saturating_add(SLICE);
    let target = scheduler
        .next_time()
        .map_or(horizon, |time| time.min(horizon))
        .max(scheduler.now);
    Round { target, stop: None }
}

/// Runs what is left of `round`: ARM9, then ARM7, then every event due where the ARM9 stopped
/// (`scheduler.md`, "Interleaving"). The ARM9 stops at `round.target`, or earlier when it queued an
/// event; the ARM7 and the events use its actual clock, so a later multi-cycle cost stays right.
/// Returns false when a stop condition ended it early, with `round` holding what resuming needs.
pub(crate) fn continue_round<P: Participants>(participants: &mut P, round: &mut Round) -> bool {
    let stop = match round.stop {
        Some(stop) => stop,
        None => {
            if !participants.run_arm9_until(round.target) {
                return false;
            }
            let stop = participants.scheduler().now;
            round.stop = Some(stop);
            stop
        }
    };
    if !participants.run_arm7_until(stop) {
        return false;
    }
    dispatch_due(participants, stop);
    true
}

/// One whole round (`scheduler.md`, "Interleaving").
#[cfg(test)]
pub(crate) fn run_round<P: Participants>(participants: &mut P) {
    let mut round = begin_round(participants);
    continue_round(participants, &mut round);
}

/// Brings the ARM9 and the events up to an ARM7 clock that a lone ARM7 step moved ahead: the master
/// clock follows it until the ARM7 leads by less than its shortest instruction, a settled state a
/// savestate load accepts (`scheduler.md`, "Debugger single-step"). It ends when a pass moved
/// neither the clock nor an event: a pass that only fired due events (the clock stands at an
/// event's time) still counts as progress, since the next pass can then run the ARM9 on.
pub(crate) fn catch_up<P: Participants>(participants: &mut P, arm7_clock: u64) {
    while participants
        .scheduler()
        .now
        .saturating_add(ARM7_INSTRUCTION_COST)
        <= arm7_clock
    {
        let before = participants.scheduler().now;
        // A `Machine` here has no stop conditions, so the run always completes (the result is true).
        participants.run_arm9_until(arm7_clock);
        let fired = settle(participants);
        if participants.scheduler().now == before && !fired {
            break;
        }
    }
}

/// How many passes of [`settle`] may find the earliest due event no later than the pass before
/// found it. A chain of events at one instant is short (a line start that starts a DMA that raises
/// an IRQ); an event that reschedules itself at its own time would otherwise never end.
const SETTLE_STALL_LIMIT: u32 = 64;

/// Brings the ARM7 up to the ARM9 clock and fires every event due at or before it, after a lone ARM9
/// step (`scheduler.md`, "Debugger single-step"). Returns whether an event fired.
///
/// A step can move the clock far past several events (a held ARM9 runs its whole hold), so the events
/// fire in passes until none is due, oldest first: VCOUNT, the HBlank flag and the sample grid then
/// agree with the time, as a load checks. Each pass fires the events due when it began; an event a
/// handler schedules waits for the next pass. When the stall limit ends it, nothing is reported as
/// fired, so a loop that runs on "an event fired" ends too.
pub(crate) fn settle<P: Participants>(participants: &mut P) -> bool {
    let now = participants.scheduler().now;
    // No stop conditions in a settle: the ARM7 run always completes.
    participants.run_arm7_until(now);
    let mut fired = false;
    let mut stalled = 0;
    let mut earliest = 0;
    while let Some(due) = participants
        .scheduler()
        .next_time()
        .filter(|&time| time <= now)
    {
        stalled = if due <= earliest { stalled + 1 } else { 0 };
        if stalled > SETTLE_STALL_LIMIT {
            // Giving up is no progress: a caller that loops on "fired" must not spin on it.
            return false;
        }
        earliest = due;
        dispatch_due(participants, now);
        fired = true;
    }
    fired
}

#[cfg(test)]
mod tests;
