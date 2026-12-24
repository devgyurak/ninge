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
