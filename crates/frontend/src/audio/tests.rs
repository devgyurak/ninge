// SPDX-License-Identifier: Apache-2.0
//! Tests of the audio sizes: the target is three frames, the capacity a quarter second.

use super::*;
use crate::pacing::Pacer;
use std::time::Duration;

/// How many pairs a run's sink makes of 200 frames of sound when every frame starts with `fill`
/// pairs in the ring.
fn pairs_made(fill: usize) -> usize {
    let ring = Arc::new(AudioRing::new(1 << 14));
    let mut sink = Sink::Ring(RingSink::new(Arc::clone(&ring), 48_000, 2_048));
    (0..200)
        .map(|_| {
            ring.pop_into(&mut vec![0; ring.fill() * 2]);
            prefill(&ring, fill);
            sink.frame_started();
            sink.push(&[0; 1096]);
            ring.fill() - fill
        })
        .sum()
}

#[test]
fn given_a_ring_off_its_target_when_frames_are_pushed_then_the_sink_makes_more_or_less_sound() {
    let [low, right, high] = [512, 2_048, 4_096].map(pairs_made);
    assert!(low > right && right > high, "{low} {right} {high}");
}

#[test]
fn given_a_device_rate_when_the_target_is_asked_then_it_is_three_frame_periods_of_pairs() {
    // 3 x 16.715113 ms at 48 kHz = 2,406.97 pairs.
    assert_eq!(target_pairs(48_000), 2_406);
}

#[test]
fn given_a_device_rate_when_the_capacity_is_asked_then_it_is_a_quarter_second() {
    assert_eq!(ring_capacity(48_000), 12_000);
}

fn device_output() -> Output {
    (
        Arc::new(AudioRing::new(ring_capacity(48_000))),
        Arc::new(AtomicBool::new(false)),
        48_000,
    )
}

#[test]
fn given_an_open_device_when_the_run_is_paced_then_it_follows_the_ring() {
    let (pacing, _sink) = paced(Some(device_output()), Instant::now());
    assert!(pacing.feeds_audio());
}

#[test]
fn given_a_ring_when_prefilled_then_it_holds_the_target_in_silence() {
    let ring = AudioRing::new(ring_capacity(48_000));
    prefill(&ring, target_pairs(48_000));
    let mut out = vec![1; 8];
    ring.pop_into(&mut out);
    assert_eq!(
        (out, ring.fill(), ring.underruns()),
        (vec![0; 8], target_pairs(48_000) - 4, 0)
    );
}

#[test]
fn given_no_device_when_the_run_is_paced_then_it_keeps_the_frame_period_and_feeds_no_audio() {
    let now = Instant::now();
    let (pacing, _sink) = paced(None, now);
    assert_eq!(
        (pacing.feeds_audio(), pacing.remaining(now)),
        (false, Duration::ZERO)
    );
}

#[test]
fn given_a_device_sink_when_a_frame_is_pushed_then_the_ring_gains_pairs() {
    let output = device_output();
    let ring = Arc::clone(&output.0);
    let (_pacing, mut sink) = paced(Some(output), Instant::now());
    prefill(&ring, target_pairs(48_000));
    sink.frame_started();
    sink.push(&[100; 547 * 2]);
    assert!(ring.fill() > target_pairs(48_000) + 790);
}

#[test]
fn given_no_device_sink_when_a_frame_is_pushed_then_nothing_happens() {
    let (_pacing, mut sink) = paced(None, Instant::now());
    sink.push(&[100; 547 * 2]);
    assert!(matches!(sink, Sink::None(_)));
}

#[test]
fn given_a_ring_sink_on_an_empty_ring_when_resumed_through_the_enum_then_the_ring_holds_the_target()
{
    let ring = Arc::new(AudioRing::new(ring_capacity(48_000)));
    let target = target_pairs(48_000);
    let mut sink = Sink::Ring(RingSink::new(Arc::clone(&ring), 48_000, target));
    sink.resumed();
    assert_eq!(ring.fill(), target);
}

#[test]
fn given_no_device_sink_when_resumed_through_the_enum_then_it_is_still_the_dropping_sink() {
    let mut sink = Sink::None(NoAudio);
    sink.resumed();
    assert!(matches!(sink, Sink::None(_)));
}

#[test]
fn given_a_device_that_ran_dry_when_the_sink_is_asked_then_it_tells_how_much_sound_is_missing() {
    let ring = Arc::new(AudioRing::new(1024));
    let sink = Sink::Ring(RingSink::new(Arc::clone(&ring), 48_000, 256));
    ring.pop_into(&mut [0; 960]);
    assert_eq!(sink.missed(), Duration::from_millis(10));
    assert_eq!(Sink::None(NoAudio).missed(), Duration::ZERO);
}

/// Runs 600 frames at `speed` with a sink and a pacer on one ring, on a host that takes `cost` for
/// each. The device takes 512 pairs at a time. Returns the pairs it missed, and how many times as
/// fast as the real machine the run was, in percent.
fn run_at(speed: GameSpeed, cost: Duration) -> (u64, u128) {
    const LUMP: u32 = 512;
    let output = device_output();
    let ring = Arc::clone(&output.0);
    prefill(&ring, target_pairs(48_000));
    let start = Instant::now();
    let (mut pacing, mut sink) = paced(Some(output), start);
    let lump_time = Duration::from_secs(1) * LUMP / 48_000;
    let (mut now, mut lumps) = (Duration::ZERO, 0);
    for _ in 0..600 {
        pacing.frame_started(start + now);
        sink.frame_started();
        pacing.set_speed(speed);
        sink.set_speed(speed);
        now += cost;
        while lump_time * (lumps + 1) <= now {
            lumps += 1;
            ring.pop_into(&mut [0; LUMP as usize * 2]);
        }
        pacing.frame_ran(ninge_core::FRAME_CYCLES);
        sink.push(&[0; 547 * 2]);
        now += pacing.remaining(start + now);
    }
    let percent = (FRAME_TIME * 600).as_micros() * 100 / now.as_micros();
    (ring.underruns(), percent)
}

#[test]
fn given_a_host_that_is_fast_enough_when_a_speed_is_asked_for_then_it_is_kept_without_gaps() {
    let speeds = [
        GameSpeed::NORMAL.slower(),
        GameSpeed::NORMAL,
        GameSpeed::DOUBLE,
    ];
    let ran = speeds.map(|speed| run_at(speed, Duration::from_millis(4)));
    let close = ran.map(|(_, percent)| percent);
    assert_eq!(ran.map(|(missed, _)| missed), [0; 3]);
    assert!((49..=51).contains(&close[0]), "{close:?}");
    assert!((99..=101).contains(&close[1]), "{close:?}");
    assert!((195..=205).contains(&close[2]), "{close:?}");
}

#[test]
fn given_a_host_that_is_too_slow_for_the_speed_when_it_runs_then_the_sound_has_no_gaps() {
    let fastest = GameSpeed::DOUBLE.faster().faster();
    let (missed, percent) = run_at(fastest, Duration::from_millis(6));
    // 16.7 ms of the machine in every 6 are 278%, all the host can do.
    assert_eq!((missed, percent), (0, 278));
}
