// SPDX-License-Identifier: Apache-2.0
//! Tests of the audio sizes: the target is three frames, the capacity a quarter second.

use super::*;
use crate::pacing::Pacer;
use crate::speed::Reached;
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

/// What a run came to.
#[derive(Debug, PartialEq)]
struct Ran {
    /// The machine's speed in percent.
    percent: u128,
    /// The pairs the device missed after the first second.
    missed: u64,
    /// The least and the most times as fast as it was made the sound was played after that, in percent.
    played: (usize, usize),
}

/// Runs ten seconds at `speed` with a sink and a pacer on one ring, on a host that takes `cost` for
/// each frame. The device takes `lump` pairs at a time.
fn run_at(speed: GameSpeed, cost: Duration, lump: u32) -> Ran {
    let output = device_output();
    let ring = Arc::clone(&output.0);
    prefill(&ring, target_pairs(48_000));
    let start = Instant::now();
    let (mut pacing, mut sink) = paced(Some(output), start);
    let mut reached = Reached::new(speed);
    let lump_time = Duration::from_secs(1) * lump / 48_000;
    let (mut now, mut lumps, mut early) = (Duration::ZERO, 0, 0);
    let (mut machine, mut made) = (Duration::ZERO, Vec::new());
    while now < Duration::from_secs(10) {
        pacing.frame_started(start + now);
        sink.frame_started();
        pacing.set_speed(speed);
        reached.frame_started(start + now, FRAME_TIME, cost, speed);
        sink.set_speed(speed, reached.limited_to());
        now += cost;
        while lump_time * (lumps + 1) <= now {
            lumps += 1;
            ring.pop_into(&mut vec![0; lump as usize * 2]);
        }
        pacing.frame_ran(ninge_core::FRAME_CYCLES);
        let before = ring.fill();
        sink.push(&[0; 547 * 2]);
        machine += FRAME_TIME;
        if now < Duration::from_secs(1) {
            early = ring.underruns();
        } else {
            made.push(ring.fill() - before);
        }
        now += pacing.remaining(start + now);
    }
    // A frame's 547 pairs are 802 of the device's at the normal speed.
    let percent = |pairs: Option<&usize>| 80_200 / pairs.expect("frames");
    Ran {
        percent: machine.as_micros() * 100 / now.as_micros(),
        missed: ring.underruns() - early,
        played: (percent(made.iter().max()), percent(made.iter().min())),
    }
}

/// The runs of `rows`, each a speed, a frame's cost in microseconds and a lump, that miss sound, do not
/// run at between the two speeds in percent, or play their sound at speeds further apart than a part
/// of `steady`.
fn bad_runs(
    rows: &[(GameSpeed, u64, u32, (u128, u128))],
    steady: usize,
) -> Vec<(GameSpeed, u64, u32, Ran)> {
    rows.iter()
        .map(|(speed, cost, lump, wanted)| {
            let ran = run_at(*speed, Duration::from_micros(*cost), *lump);
            (*speed, *cost, *lump, wanted, ran)
        })
        .filter(|(_, _, _, wanted, ran)| {
            let (low, high) = ran.played;
            let even = high - low <= low / steady + 1;
            !(wanted.0..=wanted.1).contains(&ran.percent) || ran.missed > 0 || !even
        })
        .map(|(speed, cost, lump, _, ran)| (speed, cost, lump, ran))
        .collect()
}

const FASTEST: GameSpeed = GameSpeed::DOUBLE.faster().faster();

#[test]
fn given_a_host_that_is_fast_enough_when_a_speed_is_asked_for_then_it_is_kept_without_gaps() {
    let half = GameSpeed::NORMAL.slower();
    let rows = [
        (half, 4_000, 512, (49, 51)),
        (GameSpeed::NORMAL, 4_000, 512, (99, 101)),
        (GameSpeed::DOUBLE, 4_000, 512, (197, 203)),
        (GameSpeed::DOUBLE, 4_000, 2_048, (197, 203)),
        (FASTEST, 2_000, 512, (394, 406)),
        (FASTEST, 2_000, 2_048, (394, 406)),
    ];
    assert_eq!(bad_runs(&rows, 50), vec![]);
}

#[test]
fn given_a_host_that_is_too_slow_for_the_speed_when_it_runs_then_the_sound_has_no_gaps() {
    let triple = GameSpeed::DOUBLE.faster();
    // 16.7 ms of the machine in every 6, 11 or 15 are all the host can do.
    let rows = [
        (FASTEST, 6_000, 512, (278, 278)),
        (FASTEST, 6_000, 2_048, (278, 278)),
        (FASTEST, 11_000, 512, (151, 152)),
        (FASTEST, 11_000, 2_048, (151, 152)),
        (triple, 15_000, 512, (111, 111)),
        (FASTEST, 15_000, 1_024, (111, 111)),
        (FASTEST, 15_000, 2_048, (111, 111)),
    ];
    assert_eq!(bad_runs(&rows, 20), vec![]);
}
