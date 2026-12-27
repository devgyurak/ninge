// SPDX-License-Identifier: Apache-2.0
//! The microsecond counter and the beacon timers (`docs/hw/wireless.md`, "Clock and timers"). Times
//! are in microseconds.

use super::*;
use crate::wireless::clock::{master_time, microseconds_at};

const POST: u16 = 1 << 13;
const BEACON: u16 = 1 << 14;
const PRE: u16 = 1 << 15;
/// One tick of the beacon counters.
const TICK: u64 = 1024;

/// A block whose counter started at time 0 with beacon interrupts on.
fn counting() -> Wireless {
    let mut w = Wireless::new();
    write(&mut w, W_POWER_US, 0);
    write(&mut w, W_US_COMPARECNT, 1);
    write(&mut w, W_US_COUNTCNT, 1);
    w
}

/// Fires the block's events up to microsecond `until`, as the scheduler would, and returns the
/// microsecond and the new W_IF flags of each that set any. The flags are acknowledged.
pub(super) fn events_until(w: &mut Wireless, until: u64) -> Vec<(u64, u16)> {
    let next = |w: &Wireless| {
        (0..SLOTS)
            .filter_map(|slot| Some((Device::<false>::slot_due(w, slot)?, slot)))
            .min()
            .filter(|&(due, _)| due <= master_time(until))
    };
    let mut flags = Vec::new();
    while let Some((due, slot)) = next(w) {
        Device::<false>::slot_fire(w, slot, due);
        let set = w.get(W_IF);
        if set != 0 {
            flags.push((microseconds_at(due), set));
            w.set(W_IF, 0);
        }
    }
    flags
}

fn read_when(w: &mut Wireless, register: u16, time: u64) -> u16 {
    read_at(
        w,
        REGS + u32::from(register),
        Width::Half,
        master_time(time),
    ) as u16
}

fn write_when(w: &mut Wireless, register: u16, value: u16, time: u64) {
    let offset = REGS + u32::from(register);
    write_at(w, offset, Width::Half, value.into(), master_time(time));
}

/// Microseconds whose first master cycle is not where they begin: the cycle before it must belong
/// to the one before, and the cycle itself to it.
fn misplaced_microseconds(times: impl Iterator<Item = u64>) -> Vec<u64> {
    times
        .filter(|&time| {
            let first = master_time(time);
            microseconds_at(first) != time || microseconds_at(first - 1) != time - 1
        })
        .collect()
}

#[test]
fn given_microseconds_when_their_first_cycles_are_found_then_the_cycle_before_is_the_last_ones() {
    let near = misplaced_microseconds(1..5000);
    // Ten years on, the numbers still fit.
    let far = misplaced_microseconds((1..200).map(|i| 315_360_000_000_000 + i * 1_234_567));
    assert_eq!(
        (near, far, master_time(1_000_000)),
        (vec![], vec![], 67_027_964)
    );
}

#[test]
fn given_the_counter_when_it_is_stopped_and_started_then_it_goes_on_from_where_it_stood() {
    let mut w = counting();
    let running = read_when(&mut w, W_US_COUNT, 300);
    write_when(&mut w, W_US_COUNTCNT, 0, 500);
    let stopped = read_when(&mut w, W_US_COUNT, 900);
    write_when(&mut w, W_US_COUNTCNT, 1, 1000);
    let again = read_when(&mut w, W_US_COUNT, 1100);
    write_when(&mut w, W_POWER_US, 1, 1200);
    let no_clock = read_when(&mut w, W_US_COUNT, 2000);
    assert_eq!([running, stopped, again, no_clock], [300, 500, 600, 700]);
}

#[test]
fn given_a_running_counter_when_its_halves_are_written_then_each_half_goes_on() {
    let mut w = counting();
    write_when(&mut w, W_US_COUNT, 0xFFFE, 10);
    write_when(&mut w, W_US_COUNT + 6, 0x1234, 10);
    let seen = [0, 2, 4, 6].map(|half| read_when(&mut w, W_US_COUNT + half, 13));
    assert_eq!(seen, [1, 1, 0, 0x1234]);
}

#[test]
fn given_a_beacon_interval_when_time_passes_then_the_warnings_and_the_beacons_repeat() {
    let mut w = counting();
    write(&mut w, W_BEACONINT, 3);
    write(&mut w, W_PRE_BEACON, 100);
    write(&mut w, W_BEACON_COUNT, 2);
    assert_eq!(
        events_until(&mut w, 6 * TICK),
        [
            (2 * TICK - 100, PRE),
            (2 * TICK, BEACON),
            (5 * TICK - 100, PRE),
            (5 * TICK, BEACON)
        ]
    );
}

#[test]
fn given_no_time_before_the_beacon_when_it_comes_then_the_warning_is_at_the_same_time() {
    let mut w = counting();
    write(&mut w, W_BEACONINT, 2);
    write(&mut w, W_BEACON_COUNT, 1);
    assert_eq!(
        events_until(&mut w, 3 * TICK),
        [
            (TICK, PRE),
            (TICK, BEACON),
            (3 * TICK, PRE),
            (3 * TICK, BEACON)
        ]
    );
}

#[test]
fn given_a_warning_time_that_is_past_when_it_is_set_then_only_the_beacon_comes() {
    let mut w = counting();
    write(&mut w, W_BEACON_COUNT, 1);
    write(&mut w, W_PRE_BEACON, 2000);
    assert_eq!(events_until(&mut w, 2 * TICK), [(TICK, BEACON)]);
}

#[test]
fn given_beacon_interrupts_off_when_the_counter_runs_out_then_it_is_reloaded_and_nothing_comes() {
    let mut w = counting();
    write(&mut w, W_US_COMPARECNT, 0);
    write(&mut w, W_BEACONINT, 5);
    write(&mut w, W_BEACON_COUNT, 1);
    let flags = events_until(&mut w, TICK);
    assert_eq!((flags, read(&mut w, W_BEACON_COUNT)), (vec![], 5));
}

#[test]
fn given_a_compare_value_when_the_count_reaches_it_then_a_beacon_comes_once() {
    let mut w = counting();
    write(&mut w, W_US_COMPARE, 2 * TICK as u16);
    write_each(
        &mut w,
        &[W_US_COMPARE + 2, W_US_COMPARE + 4, W_US_COMPARE + 6],
        0,
    );
    assert_eq!(events_until(&mut w, 5 * TICK), [(2 * TICK, BEACON)]);
}

#[test]
fn given_beacons_blocked_when_the_count_reaches_the_compare_value_then_they_come_again() {
    let mut w = counting();
    write(&mut w, W_BEACONINT, 1);
    write(&mut w, W_BEACON_COUNT, 1);
    write(&mut w, W_PRE_BEACON, 2000);
    write(&mut w, W_US_COMPARE, (3 * TICK as u16) | 1);
    write_each(
        &mut w,
        &[W_US_COMPARE + 2, W_US_COMPARE + 4, W_US_COMPARE + 6],
        0,
    );
    assert_eq!(
        events_until(&mut w, 4 * TICK),
        [(3 * TICK, BEACON), (4 * TICK, BEACON)]
    );
}

#[test]
fn given_a_forced_beacon_when_it_is_written_then_everything_but_the_reload_happens() {
    let mut w = counting();
    write(&mut w, W_BEACONINT, 9);
    write(&mut w, W_BEACON_COUNT, 4);
    write(&mut w, W_POST_BEACON, 7);
    write(&mut w, W_TXREQ_SET, 0xF);
    write(&mut w, W_US_COMPARECNT, 2);
    let seen = [
        W_IF,
        W_BEACON_COUNT,
        W_POST_BEACON,
        W_TXREQ_READ,
        W_US_COMPARECNT,
    ]
    .map(|at| read(&mut w, at));
    assert_eq!(seen, [BEACON, 4, 0xFFFF, 0x12, 0]);
}

#[test]
fn given_a_listen_interval_when_beacons_come_then_the_count_is_reloaded_before_it_goes_down() {
    let mut w = counting();
    write(&mut w, W_LISTENINT, 4);
    let mut after_a_beacon = || {
        write(&mut w, W_US_COMPARECNT, 3);
        read(&mut w, W_LISTENCOUNT)
    };
    let seen = [(); 5].map(|()| after_a_beacon());
    assert_eq!(seen, [3, 2, 1, 0, 3]);
}

/// The interrupts of the counter after the beacon, and what W_POWERSTATE and W_TXREQ_READ then hold,
/// with W_POWER_TX `power`, for a radio that was on.
fn after_the_post_beacon(power: u16) -> (Vec<(u64, u16)>, [u16; 3]) {
    let mut w = counting();
    write(&mut w, W_MODE_RST, 1);
    write(&mut w, W_POWERSTATE, 2);
    write(&mut w, W_IF, 0xFFFF);
    write(&mut w, W_POWER_TX, power);
    write(&mut w, W_TXREQ_SET, 1);
    write(&mut w, W_POST_BEACON, 2);
    let flags = events_until(&mut w, 5 * TICK);
    let state = [W_POST_BEACON, W_POWERSTATE, W_TXREQ_READ].map(|at| read(&mut w, at));
    (flags, state)
}

#[test]
fn given_the_counter_after_the_beacon_when_it_runs_out_then_the_radio_sleeps_unless_kept_awake() {
    let flags = vec![(2 * TICK, POST)];
    assert_eq!(
        [after_the_post_beacon(0), after_the_post_beacon(2)],
        [(flags.clone(), [0, 0x0200, 0x10]), (flags, [0, 2, 0x11])]
    );
}

#[test]
fn given_a_sleeping_radio_when_the_warning_comes_then_it_wakes_if_w_power_tx_says_so() {
    let on_after = |power: u16| {
        let mut w = counting();
        write(&mut w, W_POWER_TX, power);
        write(&mut w, W_BEACON_COUNT, 1);
        events_until(&mut w, TICK);
        (w.radio_on(), read(&mut w, W_RF_STATUS))
    };
    assert_eq!([on_after(0), on_after(1)], [(false, 9), (true, 1)]);
}

#[test]
fn given_w_contentfree_when_time_passes_then_it_counts_down_to_0_and_stays() {
    let mut w = Wireless::new();
    write_when(&mut w, W_CONTENTFREE, 500, 1000);
    let seen = [1000, 1200, 1500, 9000].map(|time| read_when(&mut w, W_CONTENTFREE, time));
    assert_eq!(seen, [500, 300, 0, 0]);
}

/// Whether a state is accepted at microsecond 3000 after `change`.
fn accepted(change: impl FnOnce(&mut Wireless)) -> bool {
    let mut w = counting();
    write(&mut w, W_BEACON_COUNT, 5);
    events_until(&mut w, 3000);
    change(&mut w);
    Checked::well_formed(&w, StateTimes::at(master_time(3000)))
}

#[test]
fn given_clock_events_that_cannot_be_when_the_state_is_checked_then_it_is_refused() {
    let seen = [
        accepted(|_| {}),
        accepted(|w| w.clock.move_tick_for_test(1)),
        accepted(|w| w.clock.move_tick_for_test(TICK * 3)),
        accepted(|w| w.clock.move_tick_for_test((2 * TICK).wrapping_neg())),
        accepted(|w| w.clock.stop_for_test()),
    ];
    assert_eq!(seen, [true, false, false, false, false]);
}
