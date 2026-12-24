// SPDX-License-Identifier: Apache-2.0
//! The microsecond counter and the beacon timers (`docs/hw/wireless.md`, "Clock and timers").
//!
//! The counter is not advanced: it is the master clock in microseconds plus an offset, and only its
//! ticks (each 1024 microseconds) and the pre-beacon time are events. Two kinds of microsecond appear
//! here: a *time* counts from the machine's start, and a *count* is what W_US_COUNT shows.

use super::Wireless;
use super::power::CLOCK_OFF;
use super::registers::{
    W_BEACON_COUNT, W_BEACONINT, W_CONTENTFREE, W_LISTENCOUNT, W_LISTENINT, W_POST_BEACON,
    W_POWER_TX, W_POWER_US, W_PRE_BEACON, W_TXREQ_READ, W_US_COMPARE, W_US_COMPARECNT, W_US_COUNT,
    W_US_COUNTCNT,
};
use crate::scheduler::MAX_LAG;
use serde::{Deserialize, Serialize};

/// Master cycles in a second (`scheduler.md`, "One master clock").
const MASTER_HZ: u128 = 67_027_964;
const MICROSECONDS: u128 = 1_000_000;
/// Microseconds from one tick to the next: the low 10 bits of the count wrap.
const TICK: u64 = 1024;

/// W_IF bits 13, 14 and 15: after the beacon, the beacon, and before it.
const IRQ_POST_BEACON: u16 = 1 << 13;
const IRQ_BEACON: u16 = 1 << 14;
const IRQ_PRE_BEACON: u16 = 1 << 15;
/// W_US_COMPARECNT bits 0 and 1: beacon interrupts, and one now.
const COMPARE_ON: u16 = 1 << 0;
const COMPARE_FORCE: u16 = 1 << 1;
/// W_US_COMPARE bit 0, as written: no beacon until the count reaches the compare value.
const COMPARE_BLOCK: u16 = 1 << 0;
/// The transmit requests a beacon clears: slots LOC1, LOC2 and LOC3.
const BEACON_CLEARS: u16 = 0b1101;
/// W_POWER_TX bits 0 and 1: wake before the beacon, and stay awake after it.
const WAKE_BEFORE: u16 = 1 << 0;
const STAY_AWAKE: u16 = 1 << 1;

/// The whole microseconds that have passed at master time `now`.
// TODO(hw-unverified): the block's own oscillator is independent of the master clock (`wireless.md`,
// "Unverified").
pub(super) fn microseconds_at(now: u64) -> u64 {
    (u128::from(now) * MICROSECONDS / MASTER_HZ) as u64
}

/// The first master cycle of microsecond `time`.
pub(super) fn master_time(time: u64) -> u64 {
    (u128::from(time) * MASTER_HZ).div_ceil(MICROSECONDS) as u64
}

/// Whether microsecond `time` is one an event can be due at when the master clock is at `now`: at most
/// `ahead` microseconds away, and no longer past than a round lags (`scheduler.md`, "Savestate
/// checks").
pub(super) fn near(time: u64, now: u64, ahead: u64) -> bool {
    time <= microseconds_at(now) + ahead && master_time(time) >= now.saturating_sub(MAX_LAG)
}

/// The clock's own state; the counters that only a tick changes are in their registers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Clock {
    /// While the counter runs, when it next ticks, and the count minus the time.
    running: Option<Running>,
    /// When W_CONTENTFREE is 0.
    free_at: u64,
    /// The time of the interrupt before the next beacon.
    pre_beacon_at: Option<u64>,
    /// Beacon interrupts wait for the count to reach W_US_COMPARE.
    blocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Running {
    tick_at: u64,
    offset: u64,
}

impl Clock {
    /// The master time of the next tick and of the pre-beacon interrupt.
    pub(super) fn tick_due(&self) -> Option<u64> {
        self.running.map(|running| master_time(running.tick_at))
    }

    pub(super) fn pre_beacon_due(&self) -> Option<u64> {
        self.pre_beacon_at.map(master_time)
    }

    /// Moves the next tick, to build a corrupt state in a test.
    #[cfg(test)]
    pub(super) fn move_tick_for_test(&mut self, by: u64) {
        if let Some(running) = &mut self.running {
            running.tick_at = running.tick_at.wrapping_add(by);
        }
    }

    /// Stops the counter and leaves its events, to build a corrupt state in a test.
    #[cfg(test)]
    pub(super) fn stop_for_test(&mut self) {
        self.running = None;
    }

    /// The times are within the counters' reach of `now`, the next tick is where the count's low
    /// bits wrap, and a counter that stands has no beacon ahead.
    pub(super) fn well_formed(&self, now: u64) -> bool {
        let counters = (u64::from(u16::MAX) + 1) * TICK;
        self.free_at <= microseconds_at(now) + counters
            && match self.running {
                Some(running) => {
                    near(running.tick_at, now, 2 * TICK)
                        && running
                            .tick_at
                            .wrapping_add(running.offset)
                            .is_multiple_of(TICK)
                        && self.pre_beacon_at.is_none_or(|at| near(at, now, counters))
                }
                None => self.pre_beacon_at.is_none(),
            }
    }
}

impl Wireless {
    /// W_US_COUNT at master time `now`: its registers hold it only while it stands.
    fn count(&self, now: u64) -> u64 {
        self.count_at(microseconds_at(now))
    }

    /// W_US_COUNT at microsecond `time`.
    pub(super) fn count_at(&self, time: u64) -> u64 {
        match self.clock.running {
            Some(running) => time.wrapping_add(running.offset),
            None => self.wide(W_US_COUNT),
        }
    }

    /// The 64-bit value in the four registers from `first`.
    fn wide(&self, first: u16) -> u64 {
        (0..4).fold(0, |value, i| {
            value | u64::from(self.get(first + 2 * i)) << (16 * i)
        })
    }

    /// The halfword of a clock register that changes with time, or `None` for any other.
    pub(super) fn timed_register(&self, at: u16, now: u64) -> Option<u16> {
        match at {
            W_CONTENTFREE => Some(self.clock.free_at.saturating_sub(microseconds_at(now)) as u16),
            W_US_COUNT..=W_US_COUNT_LAST => {
                Some((self.count(now) >> (8 * (at - W_US_COUNT))) as u16)
            }
            _ => None,
        }
    }

    /// `value` was written to a register of the clock, which is stored already.
    pub(super) fn clock_written(&mut self, at: u16, value: u16, now: u64) {
        match at {
            W_CONTENTFREE => self.clock.free_at = microseconds_at(now) + u64::from(value),
            W_US_COUNT..=W_US_COUNT_LAST => {
                let shift = 8 * (at - W_US_COUNT);
                let count = self.count(now) & !(0xFFFF << shift) | u64::from(value) << shift;
                self.set_count(count, now);
            }
            // TODO(hw-unverified): what goes on meanwhile (`wireless.md`, "Unverified").
            W_US_COMPARE => self.clock.blocked = value & COMPARE_BLOCK != 0,
            W_US_COMPARECNT if value & COMPARE_FORCE != 0 => self.beacon(microseconds_at(now)),
            W_BEACON_COUNT | W_PRE_BEACON => self.plan_pre_beacon(microseconds_at(now)),
            _ => {}
        }
    }

    /// Whether the counter may run changed, or may have.
    pub(super) fn clock_switched(&mut self, now: u64) {
        let on = self.get(W_US_COUNTCNT) & 1 != 0 && self.get(W_POWER_US) & CLOCK_OFF == 0;
        if on != self.clock.running.is_some() {
            let count = self.count(now);
            // Something for `set_count` to replace; it stops the counter by writing its registers.
            self.clock.running = on.then_some(Running {
                tick_at: 0,
                offset: 0,
            });
            self.set_count(count, now);
        }
    }

    /// Puts `count` in the counter at master time `now`, and its events where that makes them.
    fn set_count(&mut self, count: u64, now: u64) {
        let time = microseconds_at(now);
        if let Some(running) = &mut self.clock.running {
            *running = Running {
                tick_at: time + TICK - count % TICK,
                offset: count.wrapping_sub(time),
            };
        } else {
            for i in 0..4 {
                self.set(W_US_COUNT + 2 * i, (count >> (16 * i)) as u16);
            }
        }
        self.plan_pre_beacon(time);
    }

    /// Finds the time before the next beacon; one that is past already does not come.
    // TODO(hw-unverified): that it does not (`wireless.md`, "Unverified").
    fn plan_pre_beacon(&mut self, time: u64) {
        let ticks = u64::from(self.get(W_BEACON_COUNT));
        let early = u64::from(self.get(W_PRE_BEACON));
        self.clock.pre_beacon_at = self
            .clock
            .running
            .filter(|_| ticks != 0)
            .and_then(|running| (running.tick_at + (ticks - 1) * TICK).checked_sub(early))
            .filter(|&at| at >= time);
    }

    /// The interrupt before the beacon.
    pub(super) fn pre_beacon(&mut self) {
        let Some(time) = self.clock.pre_beacon_at.take() else {
            return;
        };
        if self.get(W_US_COMPARECNT) & COMPARE_ON != 0 {
            self.raise(IRQ_PRE_BEACON);
            if self.get(W_POWER_TX) & WAKE_BEFORE != 0 {
                self.wake();
                self.send_next(time);
            }
        }
    }

    /// The low bits of the count wrap.
    pub(super) fn tick(&mut self) {
        let Some(running) = &mut self.clock.running else {
            return;
        };
        let time = running.tick_at;
        let count = time.wrapping_add(running.offset);
        running.tick_at += TICK;
        if self.count_tick(W_POST_BEACON) {
            self.raise(IRQ_POST_BEACON);
            if self.get(W_POWER_TX) & STAY_AWAKE == 0 {
                self.sleep();
            }
        }
        let compared = count == self.wide(W_US_COMPARE);
        if compared {
            self.clock.blocked = false;
        }
        let compare_on = self.get(W_US_COMPARECNT) & COMPARE_ON != 0;
        if self.count_tick(W_BEACON_COUNT) || compared && compare_on {
            self.set(W_BEACON_COUNT, self.get(W_BEACONINT));
            // The next beacon may be so near that its warning belongs to this very tick.
            self.plan_pre_beacon(time);
            if compare_on && !self.clock.blocked {
                self.beacon(time);
            }
        }
    }

    /// Takes a tick off a counter; true when that makes it 0. One at 0 stays there.
    fn count_tick(&mut self, counter: u16) -> bool {
        let left = self.get(counter);
        self.set(counter, left.saturating_sub(1));
        left == 1
    }

    /// What the hardware does at a beacon time, at microsecond `time`.
    fn beacon(&mut self, time: u64) {
        self.raise(IRQ_BEACON);
        self.set(W_POST_BEACON, u16::MAX);
        self.set(W_TXREQ_READ, self.get(W_TXREQ_READ) & !BEACON_CLEARS);
        let listens = match self.get(W_LISTENCOUNT) {
            0 => self.get(W_LISTENINT),
            left => left,
        };
        // An interval of 0 wraps the 8-bit counter.
        // TODO(hw-unverified): what a listen interval of 0 does (`wireless.md`, "Unverified").
        self.set(W_LISTENCOUNT, listens.wrapping_sub(1) & 0xFF);
        self.beacon_due(time);
    }
}

/// The last halfword of W_US_COUNT.
const W_US_COUNT_LAST: u16 = W_US_COUNT + 6;

/// Whether `at` is a register whose write [`Wireless::clock_written`] acts on.
pub(super) const fn is_clock_register(at: u16) -> bool {
    matches!(
        at,
        W_CONTENTFREE | W_US_COUNT
            ..=W_US_COUNT_LAST | W_US_COMPARE | W_US_COMPARECNT | W_BEACON_COUNT | W_PRE_BEACON
    )
}
