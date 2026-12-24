// SPDX-License-Identifier: Apache-2.0
//! Tests of the speed meter, with made-up times.

use super::*;

const fn ms(count: u64) -> Duration {
    Duration::from_millis(count)
}

/// Runs `count` frames from `start`, each `every` apart, of 10 ms of the machine's time and made in
/// `took`; returns when the next would start.
fn frames(
    meter: &mut Meter,
    start: Instant,
    count: u32,
    every: Duration,
    took: Duration,
) -> Instant {
    (0..count).for_each(|n| {
        meter.frame_started(start + every * n);
        meter.frame_ran(ms(10), took, None);
    });
    start + every * count
}

/// The report after a window of frames `every` apart, the first of which took 9 ms.
fn report(every: Duration) -> Option<Report> {
    let mut meter = Meter::default();
    let next = frames(&mut meter, Instant::now(), 1, every, ms(9));
    let next = frames(&mut meter, next, 99, every, ms(4));
    meter.frame_started(next);
    meter.report()
}

#[test]
fn given_frames_on_time_and_late_when_a_second_is_over_then_the_speed_and_slowest_are_reported() {
    let expected = |percent| {
        Some(Report {
            percent,
            slowest: ms(9),
            silence: None,
        })
    };
    assert_eq!(report(ms(10)), expected(100));
    assert_eq!(report(ms(20)).map(|report| report.percent), Some(50));
}

#[test]
fn given_less_than_a_second_when_asked_then_there_is_no_report() {
    assert_eq!(report(ms(9)), None);
}

#[test]
fn given_a_slow_window_when_the_next_is_over_then_only_the_next_is_reported() {
    let mut meter = Meter::default();
    let next = frames(&mut meter, Instant::now(), 50, ms(20), ms(20));
    let next = frames(&mut meter, next, 100, ms(10), ms(2));
    meter.frame_started(next);
    let report = meter.report().expect("two windows");
    assert_eq!((report.percent, report.slowest), (100, ms(2)));
}

#[test]
fn given_a_long_pause_when_the_run_goes_on_then_the_pause_is_not_in_the_speed() {
    let mut meter = Meter::default();
    let next = frames(&mut meter, Instant::now(), 50, ms(10), ms(2));
    meter.paused();
    let next = frames(&mut meter, next + ms(60_000), 100, ms(10), ms(2));
    meter.frame_started(next);
    assert_eq!(meter.report().map(|report| report.percent), Some(100));
}

/// The silence after frames whose sink had missed `counts` so far; `None` stands for a pause.
fn silence(counts: &[Option<u64>]) -> Option<Duration> {
    let mut meter = Meter::default();
    counts.iter().for_each(|count| match count {
        Some(count) => meter.frame_ran(ms(10), ms(1), Some(ms(*count))),
        None => meter.paused(),
    });
    meter.silence
}

#[test]
fn given_a_sink_that_misses_sound_when_frames_run_then_what_it_missed_before_or_in_a_pause_is_left_out()
 {
    assert_eq!(silence(&[Some(30)]), Some(ms(0)));
    assert_eq!(silence(&[Some(30), Some(30), Some(35)]), Some(ms(5)));
    assert_eq!(
        silence(&[Some(30), Some(35), None, Some(900), Some(902)]),
        Some(ms(7))
    );
}

/// The silence after frames whose sink had missed `counts` so far; `None` stands for a frame whose
/// sound goes nowhere.
fn silence_told(counts: &[Option<u64>]) -> Option<Duration> {
    let mut meter = Meter::default();
    counts
        .iter()
        .for_each(|count| meter.frame_ran(ms(10), ms(1), count.map(ms)));
    meter.silence
}

#[test]
fn given_a_device_that_fails_when_frames_run_on_then_the_silence_until_then_is_still_told() {
    assert_eq!(silence_told(&[Some(30), Some(35), None, None]), Some(ms(5)));
}

#[test]
fn given_a_machine_that_is_shut_down_when_a_second_is_over_then_there_is_no_report() {
    let mut meter = Meter::default();
    let start = Instant::now();
    meter.frame_started(start);
    meter.frame_started(start + ms(1500));
    assert_eq!(meter.report(), None);
}

/// Each speed one comes to by `step` from `speed`, in percent, until it stays the same.
fn steps(speed: GameSpeed, step: fn(GameSpeed) -> GameSpeed) -> Vec<u32> {
    let next = |speed: &GameSpeed| Some(step(*speed)).filter(|next| next != speed);
    std::iter::successors(Some(speed), next)
        .map(GameSpeed::percent)
        .collect()
}

#[test]
fn given_the_normal_speed_when_changed_step_by_step_then_it_goes_to_the_ends_and_stays_there() {
    assert_eq!(
        steps(GameSpeed::NORMAL, GameSpeed::faster),
        [100, 150, 200, 300, 400]
    );
    assert_eq!(steps(GameSpeed::NORMAL, GameSpeed::slower), [100, 50]);
}

#[test]
fn given_speeds_when_shown_then_they_are_factors() {
    let speeds = [
        GameSpeed::NORMAL.slower(),
        GameSpeed::NORMAL.faster(),
        GameSpeed::DOUBLE,
    ];
    assert_eq!(
        speeds.map(|speed| speed.to_string()),
        ["0.5x", "1.5x", "2x"]
    );
    let frame = Duration::from_millis(12);
    assert_eq!(
        speeds.map(|speed| speed.lasts(frame).as_millis()),
        [24, 8, 6]
    );
}

/// What `limited_to` says in percent after each of `frames` frames at double speed that take the host
/// `cost` and start `every` so often.
fn limits(frames: u32, cost: Duration, every: Duration) -> Vec<Option<u32>> {
    let start = Instant::now();
    let machine = Duration::from_millis(16);
    let mut reached = Reached::new(GameSpeed::DOUBLE);
    (0..frames)
        .map(|n| {
            reached.frame_started(start + every * n, machine, cost, GameSpeed::DOUBLE);
            reached
                .limited_to()
                .map(|factor| (factor * 100.0).round() as u32)
        })
        .collect()
}

#[test]
fn given_a_host_with_time_to_spare_when_frames_come_unevenly_then_its_speed_is_not_limited() {
    let ms = Duration::from_millis;
    assert_eq!(limits(60, ms(7), ms(9)), vec![None; 60]);
}

#[test]
fn given_a_host_too_slow_for_the_speed_when_it_has_run_a_while_then_the_limit_is_what_it_reaches() {
    let ms = Duration::from_millis;
    let limits = limits(200, ms(10), ms(10));
    // It is taken to be fast enough at first.
    assert_eq!((limits[0], limits[199]), (None, Some(160)));
}

/// A frame of 16 ms on the machine that takes the host 10 and starts `at` ms after `start`.
fn slow_frame(reached: &mut Reached, start: Instant, at: u64, asked: GameSpeed) {
    let ms = Duration::from_millis;
    reached.frame_started(start + ms(at), ms(16), ms(10), asked);
}

/// A run at double speed that has had 50 such frames in a row.
fn limited(start: Instant) -> Reached {
    let mut reached = Reached::new(GameSpeed::DOUBLE);
    (0..50).for_each(|n| slow_frame(&mut reached, start, 10 * n, GameSpeed::DOUBLE));
    reached
}

#[test]
fn given_a_limit_when_the_run_pauses_or_the_speed_changes_then_neither_leaves_a_wrong_one() {
    let start = Instant::now();
    let mut reached = limited(start);
    let before = reached.limited_to();
    reached.paused();
    slow_frame(&mut reached, start, 60_000, GameSpeed::DOUBLE);
    let after = reached.limited_to();
    slow_frame(&mut reached, start, 60_010, GameSpeed::NORMAL);
    assert!(before.is_some());
    assert_eq!((after, reached.limited_to()), (before, None));
}

#[test]
fn given_a_slow_host_when_a_faster_speed_is_asked_for_then_the_limit_is_known_at_once() {
    let start = Instant::now();
    let mut reached = limited(start);
    slow_frame(&mut reached, start, 500, GameSpeed::DOUBLE.faster());
    let percent = reached.limited_to().map(|factor| (factor * 100.0) as u32);
    assert!(
        percent.is_some_and(|percent| (150..180).contains(&percent)),
        "{percent:?}"
    );
}

#[test]
fn given_a_host_with_time_to_spare_when_one_frame_takes_a_second_then_its_speed_is_not_limited() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let mut reached = Reached::new(GameSpeed::DOUBLE);
    let mut frame = |at, busy| {
        reached.frame_started(start + ms(at), ms(16), ms(busy), GameSpeed::DOUBLE);
        reached.limited_to()
    };
    let limits =
        [(0, 2), (8, 2), (16, 2), (1_016, 1_000), (1_024, 2)].map(|(at, busy)| frame(at, busy));
    assert_eq!(limits, [None; 5]);
}
