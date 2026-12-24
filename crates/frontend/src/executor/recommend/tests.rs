// SPDX-License-Identifier: Apache-2.0
//! Tests of the recommended thread count: the rule on made-up times, and that every count is timed.

use super::*;
use std::cell::Cell;

/// Ten frames, of which `late` took `slow_us` and the others `usual_us` microseconds.
fn frames(usual_us: u64, late: usize, slow_us: u64) -> Vec<Duration> {
    let mut times = vec![Duration::from_micros(usual_us); 10 - late];
    times.extend(vec![Duration::from_micros(slow_us); late]);
    times
}

/// The count recommended for one to four threads with these times.
fn pick(times: [Vec<Duration>; 4]) -> usize {
    recommended(&[1, 2, 3, 4].into_iter().zip(times).collect::<Vec<_>>())
}

#[test]
fn given_an_idle_host_when_a_count_is_picked_then_it_is_the_fewest_that_nearly_reaches_the_best() {
    let times = [2400, 1300, 900, 700].map(|us| frames(us, 0, 0));
    assert_eq!(pick(times), 3);
}

#[test]
fn given_a_busy_host_whose_pools_are_often_late_when_a_count_is_picked_then_it_is_one() {
    let times = [
        frames(2400, 2, 3300),
        frames(1300, 2, 9000),
        frames(900, 2, 12000),
        frames(700, 2, 11000),
    ];
    assert_eq!(pick(times), 1);
}

#[test]
fn given_one_late_frame_in_ten_when_a_count_is_picked_then_it_does_not_count() {
    let times = [2400, 1300, 900, 100].map(|us| frames(us, 1, 30000));
    assert_eq!(pick(times), 4);
}

#[test]
fn given_no_times_when_a_count_is_picked_then_it_is_one() {
    assert_eq!(recommended(&[]), 1);
}

#[test]
fn given_hosts_of_several_sizes_when_the_counts_are_listed_then_none_exceeds_the_cores_left_over() {
    let lists = [1, 4, 7, 9, 64].map(counts);
    let expected: [&[usize]; 5] = [&[1], &[1], &[1, 2, 3], &[1, 2, 3, 4], &[1, 2, 3, 4, 6, 8]];
    assert_eq!(lists.each_ref().map(Vec::as_slice), expected);
}

/// How often each of two counts is timed by a clock that goes on by `step` at every look.
fn rounds(step: Duration, stop: bool) -> Vec<(usize, usize)> {
    let clock = Cell::new(Instant::now());
    let now = || {
        clock.set(clock.get() + step);
        clock.get()
    };
    measure(&[1, 2], &AtomicBool::new(stop), now)
        .iter()
        .map(|(count, times)| (*count, times.len()))
        .collect()
}

#[test]
fn given_a_fast_and_a_slow_clock_when_measured_then_the_limit_ends_it_but_not_before_the_least() {
    let times = |step| rounds(step, false);
    // Five looks at the clock a round.
    assert_eq!(times(Duration::from_micros(1)), [(1, ROUNDS), (2, ROUNDS)]);
    assert_eq!(times(LIMIT / 30), [(1, MIN_ROUNDS), (2, MIN_ROUNDS)]);
    assert_eq!(times(LAST / 6), [(1, 1), (2, 1)]);
}

#[test]
fn given_a_measurement_nobody_waits_for_when_it_runs_then_it_ends_before_the_first_round() {
    assert_eq!(rounds(Duration::from_micros(1), true), [(1, 0), (2, 0)]);
}

#[test]
fn given_a_running_measurement_when_it_is_dropped_then_its_thread_is_told_to_stop() {
    let (tell, told) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let measuring = Measuring::of(move |stop| {
        let _ = wait.recv();
        tell.send(stop.load(Ordering::Relaxed))
            .expect("the test listens");
        1
    });
    drop(measuring);
    drop(go);
    assert_eq!(told.recv(), Ok(true));
}

#[test]
fn given_a_measurement_when_it_is_asked_then_the_count_comes_only_once_it_is_done() {
    let (tell, told) = std::sync::mpsc::channel();
    let mut measuring = Measuring::of(move |_| told.recv().expect("a count"));
    let before = measuring.poll();
    tell.send(3).expect("the thread waits");
    assert_eq!(
        (before, measuring.wait(), measuring.poll(), measuring.wait()),
        (None, 3, Some(3), 3)
    );
}

#[test]
fn given_a_measurement_that_fails_when_it_is_waited_for_then_the_count_is_the_cores_left_over() {
    let mut measuring = Measuring::of(|_| std::panic::resume_unwind(Box::new("no times")));
    assert_eq!(measuring.wait(), fallback());
}

#[test]
fn given_this_host_when_it_is_measured_then_the_count_is_one_of_those_timed() {
    let available = thread::available_parallelism().map_or(1, usize::from);
    let count = Measuring::start().wait();
    assert!(counts(available).contains(&count), "{count}");
}
