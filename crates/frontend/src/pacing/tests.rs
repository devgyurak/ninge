// SPDX-License-Identifier: Apache-2.0
//! Tests of `pacing`.

use super::*;
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn given_time_left_when_the_pacer_is_asked_then_it_is_the_remainder() {
    let now = Instant::now();
    let mut pacer = FramePacer::new(now);
    pacer.frame_started(now);
    assert_eq!(
        pacer.remaining(now + Duration::from_millis(6)),
        FRAME_TIME - Duration::from_millis(6)
    );
}

#[test]
fn given_the_deadline_passed_when_the_pacer_is_asked_then_it_is_zero() {
    let now = Instant::now();
    let mut pacer = FramePacer::new(now);
    pacer.frame_started(now);
    assert_eq!(pacer.remaining(now + FRAME_TIME * 2), Duration::ZERO);
}

#[test]
fn given_a_new_pacer_when_it_is_asked_before_any_frame_then_the_first_frame_is_due() {
    let now = Instant::now();
    assert_eq!(FramePacer::new(now).remaining(now), Duration::ZERO);
}

#[test]
fn given_a_frame_of_526_lines_when_it_ran_then_the_wait_is_two_frame_times() {
    let started = Instant::now();
    let mut pacer = FramePacer::new(started);
    pacer.frame_started(started);
    pacer.frame_ran(2 * FRAME_CYCLES);
    // Twice the time of a frame, which FRAME_TIME rounds down to a whole nanosecond.
    let wait = pacer.remaining(started);
    assert!(wait - FRAME_TIME * 2 <= Duration::from_nanos(1), "{wait:?}");
}

#[test]
fn given_a_long_frame_when_the_next_starts_then_it_gets_the_normal_time_again() {
    let started = Instant::now();
    let mut pacer = Pacing::<fn() -> Level>::frame(started);
    pacer.frame_started(started);
    pacer.frame_ran(2 * FRAME_CYCLES);
    pacer.frame_started(started);
    assert_eq!(pacer.remaining(started), FRAME_TIME);
}

#[test]
fn given_a_wait_that_ended_late_when_the_next_frame_starts_then_it_makes_up_for_it() {
    let now = Instant::now();
    let late = Duration::from_millis(2);
    let mut pacer = FramePacer::new(now);
    pacer.frame_started(now);
    pacer.frame_started(now + FRAME_TIME + late);
    assert_eq!(pacer.remaining(now + FRAME_TIME + late), FRAME_TIME - late);
}

#[test]
fn given_an_overrun_frame_when_the_next_starts_then_it_gets_a_whole_frame_time() {
    let now = Instant::now();
    let mut pacer = FramePacer::new(now);
    pacer.frame_started(now);
    let late = now + FRAME_TIME * 3;
    pacer.frame_started(late);
    assert_eq!(pacer.remaining(late), FRAME_TIME);
}

// ------------------------------------------------------------------------------------ audio

const DEVICE_HZ: u32 = 48_000;
const TARGET: usize = 2_400;

/// A fake ring: what the pacer reads of it.
type Ring = Rc<Cell<Level>>;

fn ring(fill: usize, pulled: u64) -> Ring {
    Rc::new(Cell::new(Level { fill, pulled }))
}

/// An audio pacer whose ring is whatever `ring` holds.
fn audio_pacer(ring: &Ring) -> AudioPacer<impl Fn() -> Level + use<>> {
    let ring = Rc::clone(ring);
    AudioPacer::new(move || ring.get(), TARGET, DEVICE_HZ)
}

/// How long after a frame's start the next is due when the ring held `fill` pairs then.
fn wait_at_fill(fill: usize) -> Duration {
    let mut pacer = audio_pacer(&ring(fill, 0));
    let now = Instant::now();
    pacer.frame_started(now);
    pacer.remaining(now)
}

#[test]
fn given_the_hardware_clock_when_the_frame_time_is_asked_then_it_is_16715113_nanoseconds() {
    assert_eq!(FRAME_TIME, Duration::from_nanos(16_715_113));
}

#[test]
fn given_the_frame_time_when_the_longest_audio_wait_is_asked_then_it_is_two_frames() {
    assert_eq!(MAX_AUDIO_WAIT, FRAME_TIME * 2);
}

#[test]
fn given_a_ring_near_its_target_when_a_frame_starts_then_the_next_is_an_eighth_of_the_distance_off()
{
    // 480 pairs at 48 kHz are 10 ms.
    let eighth = Duration::from_micros(1_250);
    assert_eq!(
        [TARGET - 480, TARGET, TARGET + 480].map(wait_at_fill),
        [FRAME_TIME - eighth, FRAME_TIME, FRAME_TIME + eighth]
    );
}

#[test]
fn given_a_ring_below_half_its_target_when_a_frame_starts_then_what_is_missing_is_made_up_for() {
    // At half the target the ring is 25 ms off; 240 pairs less are 5 ms more.
    let eighth = Duration::from_micros;
    assert_eq!(
        [TARGET / 2, TARGET / 2 - 240, 0].map(wait_at_fill),
        [
            FRAME_TIME - eighth(3_125),
            FRAME_TIME - eighth(3_750) - Duration::from_millis(5),
            Duration::ZERO
        ]
    );
}

#[test]
fn given_a_ring_more_than_a_frame_above_its_target_when_a_frame_starts_then_the_rest_is_waited_out()
{
    // 1,200 pairs are 25 ms: an eighth, and what is over a frame.
    let expected =
        FRAME_TIME + Duration::from_micros(3_125) + (Duration::from_millis(25) - FRAME_TIME);
    assert_eq!(wait_at_fill(TARGET + 1_200), expected);
}

#[test]
fn given_a_ring_far_above_its_target_when_the_pacer_is_asked_then_the_wait_is_capped_at_two_frames()
{
    assert_eq!(wait_at_fill(TARGET + 48_000), MAX_AUDIO_WAIT);
}

#[test]
fn given_an_audio_pacer_when_asked_then_it_feeds_audio_and_a_frame_pacer_does_not() {
    assert_eq!(
        (
            audio_pacer(&ring(0, 0)).feeds_audio(),
            FramePacer::new(Instant::now()).feeds_audio()
        ),
        (true, false)
    );
}

/// Whether a [`Pacing`] still feeds audio after frames start at the `(milliseconds, pulled)`
/// steps, the ring holding a steady `fill` throughout.
fn feeds_after(fill: usize, steps: &[(u64, u64)]) -> bool {
    let ring = ring(fill, 0);
    let start = Instant::now();
    let mut pacing = Pacing::audio(audio_pacer(&ring), Arc::new(AtomicBool::new(false)), start);
    steps.iter().for_each(|&(ms, pulled)| {
        ring.set(Level { fill, pulled });
        pacing.frame_started(start + Duration::from_millis(ms));
    });
    pacing.feeds_audio()
}

/// One frame start every 17 ms for `frames` frames; the device has pulled `pulled(i)` by frame `i`.
fn frame_starts(frames: u64, pulled: impl Fn(u64) -> u64) -> Vec<(u64, u64)> {
    (0..frames).map(|i| (i * 17, pulled(i))).collect()
}

#[test]
fn given_a_device_that_pulls_nothing_when_frames_run_past_the_stall_limit_then_pacing_falls_back() {
    // 20 frames, 323 ms.
    assert!(!feeds_after(12_000, &frame_starts(20, |_| 5)));
}

#[test]
fn given_a_device_that_pulls_nothing_when_the_stall_limit_has_not_passed_then_pacing_stays_on_audio()
 {
    // 14 frames, 221 ms.
    assert!(feeds_after(12_000, &frame_starts(14, |_| 5)));
}

#[test]
fn given_a_device_that_keeps_pulling_when_a_long_run_goes_by_then_pacing_stays_on_audio() {
    assert!(feeds_after(2_400, &frame_starts(200, |i| 800 * i)));
}

#[test]
fn given_an_emulator_slower_than_real_time_when_the_fill_stays_put_but_the_device_pulls_then_pacing_stays_on_audio()
 {
    // The fill is the same at every frame start, as in a debug build; the device keeps calling.
    assert!(feeds_after(2_400, &frame_starts(100, |i| 900 * i)));
}

#[test]
fn given_one_long_pause_between_two_frame_starts_when_the_device_pulled_meanwhile_then_pacing_stays_on_audio()
 {
    // A laptop waking from sleep: 20 s between two frame starts, and the device ran on.
    assert!(feeds_after(
        2_400,
        &[(0, 0), (17, 800), (20_017, 960_800), (20_034, 961_600)]
    ));
}

#[test]
fn given_one_long_pause_when_the_device_has_pulled_nothing_since_then_a_single_frame_start_does_not_condemn_it()
 {
    // Two frame starts without a pull are fewer than STALL_FRAMES, however far apart.
    assert!(feeds_after(2_400, &[(0, 5), (20_000, 5), (20_017, 5)]));
}

#[test]
fn given_a_device_that_stopped_after_running_when_enough_frame_starts_pass_then_pacing_falls_back()
{
    let mut steps = frame_starts(10, |i| 800 * i);
    steps.extend((10..30).map(|i| (i * 17, 7_200)));
    assert!(!feeds_after(2_400, &steps));
}

/// A pacing that follows a fake ring, and the failed flag.
fn failed_pacing() -> (Pacing<impl Fn() -> Level>, Arc<AtomicBool>, Instant) {
    let ring = ring(TARGET + 480, 0);
    let failed = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let pacing = Pacing::audio(audio_pacer(&ring), Arc::clone(&failed), start);
    (pacing, failed, start)
}

#[test]
fn given_the_failed_flag_when_the_next_frame_starts_then_pacing_falls_back_to_frame_time() {
    let (mut pacing, failed, start) = failed_pacing();
    pacing.frame_started(start);
    let before = (pacing.feeds_audio(), pacing.remaining(start));
    failed.store(true, Ordering::Release);
    pacing.frame_started(start);
    assert_eq!(
        (before, pacing.feeds_audio(), pacing.remaining(start)),
        (
            (true, FRAME_TIME + Duration::from_micros(1_250)),
            false,
            FRAME_TIME
        )
    );
}

#[test]
fn given_a_fallback_when_the_failed_flag_clears_then_pacing_stays_on_frame_time() {
    let (mut pacing, failed, start) = failed_pacing();
    failed.store(true, Ordering::Release);
    pacing.frame_started(start);
    failed.store(false, Ordering::Release);
    pacing.frame_started(start);
    assert!(!pacing.feeds_audio());
}

#[test]
fn given_frame_pacing_from_the_start_when_asked_then_it_waits_a_frame_and_feeds_no_audio() {
    let start = Instant::now();
    let mut pacing = Pacing::<fn() -> Level>::frame(start);
    pacing.frame_started(start);
    assert_eq!(
        (pacing.feeds_audio(), pacing.remaining(start)),
        (false, FRAME_TIME)
    );
}

/// The shortest and the longest time between two frame starts, in microseconds, and the pairs the
/// device missed, of 600 frames after the first 100. The device takes `lump` pairs at a time; every
/// frame takes 4 ms to make, and every wait ends 0.1 ms late.
fn paced_run(lump: usize) -> (u128, u128, usize) {
    let ring = ring(TARGET, 0);
    let mut pacer = audio_pacer(&ring);
    let start = Instant::now();
    let lump_time = Duration::from_secs(1) * lump as u32 / DEVICE_HZ;
    let (mut now, mut lumps, mut missed, mut made) = (Duration::ZERO, 0, 0, 0);
    let mut starts = Vec::new();
    for frame in 1..=700 {
        starts.push(now);
        let mut play = |until: Duration| {
            while lump_time * (lumps + 1) <= until {
                lumps += 1;
                let fill = ring.get().fill;
                missed += lump.saturating_sub(fill);
                ring.set(Level {
                    fill: fill.saturating_sub(lump),
                    pulled: 0,
                });
            }
        };
        play(now);
        pacer.frame_started(start + now);
        now += Duration::from_millis(4);
        play(now);
        // The sound of `frame` frames, to the whole pair.
        let sound = (FRAME_TIME * frame).as_micros() as usize * DEVICE_HZ as usize / 1_000_000;
        let fill = ring.get().fill + sound - made;
        made = sound;
        ring.set(Level { fill, pulled: 0 });
        now += pacer.remaining(start + now) + Duration::from_micros(100);
    }
    let gaps = starts[100..]
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_micros());
    let shortest = gaps.clone().min().expect("frames");
    (shortest, gaps.max().expect("frames"), missed)
}

#[test]
fn given_a_device_that_takes_lumps_of_10_ms_when_frames_run_then_they_start_evenly_and_none_is_missed()
 {
    let (shortest, longest, missed) = paced_run(512);
    assert!(
        shortest > 15_000 && longest < 18_500 && missed == 0,
        "{shortest} to {longest} us, {missed} pairs missed"
    );
}

#[test]
fn given_a_device_that_takes_lumps_of_21_ms_when_frames_run_then_none_is_missed() {
    let (shortest, longest, missed) = paced_run(1_024);
    assert!(
        shortest > 13_500 && longest < 20_000 && missed == 0,
        "{shortest} to {longest} us, {missed} pairs missed"
    );
}

#[test]
fn given_a_device_that_takes_lumps_of_43_ms_when_frames_run_then_no_two_start_together() {
    let (shortest, longest, missed) = paced_run(2_048);
    assert!(
        shortest > 7_000 && longest < 25_000 && missed == 0,
        "{shortest} to {longest} us, {missed} pairs missed"
    );
}

/// How long a wait of `wait` lasts and in how many sleeps, when each ends a fifth too late.
fn stepped(wait: Duration) -> (Duration, u32) {
    let start = Instant::now();
    let clock = Cell::new(start);
    let sleeps = Cell::new(0);
    wait_in_steps(
        wait,
        || clock.get(),
        |step| {
            sleeps.set(sleeps.get() + 1);
            clock.set(clock.get() + step * 6 / 5);
        },
    );
    (clock.get() - start, sleeps.get())
}

#[test]
fn given_sleeps_that_end_late_when_a_wait_is_taken_in_steps_then_it_ends_within_a_tenth_of_a_ms() {
    let wait = Duration::from_millis(12);
    let (took, sleeps) = stepped(wait);
    assert!(
        took >= wait && took - wait <= Duration::from_micros(100),
        "{took:?}"
    );
    assert!(sleeps < 10, "{sleeps}");
    assert_eq!(stepped(Duration::ZERO), (Duration::ZERO, 0));
}

/// How long after the first frame's start, at `now`, the next is due at `speed`.
fn wait_at_speed(mut pacing: impl Pacer, speed: GameSpeed, now: Instant) -> Duration {
    pacing.frame_started(now);
    pacing.set_speed(speed);
    pacing.frame_ran(FRAME_CYCLES);
    let first = pacing.remaining(now);
    // The next frame is timed at that speed too, before it is known how long it is.
    pacing.frame_started(now + first);
    let second = pacing.remaining(now + first);
    // The clock may count in steps of some nanoseconds.
    assert!(
        second.abs_diff(first) < Duration::from_micros(1),
        "{second:?}"
    );
    first
}

#[test]
fn given_a_speed_when_frames_are_paced_then_each_lasts_as_much_shorter_or_longer() {
    let double = GameSpeed::DOUBLE;
    let half = GameSpeed::NORMAL.slower();
    let ring = ring(TARGET, 0);
    let now = Instant::now();
    let frame = |speed| wait_at_speed(FramePacer::new(now), speed, now);
    let audio = |speed| wait_at_speed(audio_pacer(&ring), speed, now);
    // The clock may count in steps of some nanoseconds: 8.35 ms, and 33.43.
    let close = |waits: [Duration; 2]| waits.map(|wait| wait.as_micros() / 10);
    assert_eq!(close([double, half].map(frame)), [835, 3_343]);
    assert_eq!(close([double, half].map(audio)), [835, 3_343]);
}

#[test]
fn given_a_speed_when_the_device_fails_then_the_run_keeps_it() {
    let ring = ring(TARGET, 0);
    let failed = Arc::new(AtomicBool::new(false));
    let now = Instant::now();
    let mut pacing = Pacing::audio(audio_pacer(&ring), Arc::clone(&failed), now);
    pacing.frame_started(now);
    pacing.set_speed(GameSpeed::DOUBLE);
    failed.store(true, Ordering::Release);
    pacing.frame_started(now);
    assert_eq!(
        (pacing.feeds_audio(), pacing.remaining(now)),
        (false, FRAME_TIME / 2)
    );
}

#[test]
fn given_a_long_sleep_when_frames_then_come_fast_then_the_device_has_time_to_call_again() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let mut watch = StallWatch::new(start);
    // The device had not called for some frames when a minute of sleep began. Then a frame comes every
    // 4 ms, and no pull for 80 ms.
    let before = [0, 4, 8, 12].map(|at| watch.stalled(1, start + ms(at)));
    let woke = start + ms(60_000);
    let early: Vec<bool> = (0..20)
        .map(|n| watch.stalled(1, woke + ms(4 * n)))
        .collect();
    assert_eq!((before, early), ([false; 4], vec![false; 20]));
    assert!(watch.stalled(1, woke + ms(100)));
}

/// How long 60 frames take at four times the speed when every fourth costs `heavy` and the rest
/// nothing.
fn uneven_run(heavy: Duration) -> Duration {
    let start = Instant::now();
    let mut pacer = FramePacer::new(start);
    pacer.set_speed(GameSpeed::DOUBLE.faster().faster());
    let mut now = start;
    (0..60).for_each(|n| {
        pacer.frame_started(now);
        now += heavy * u32::from(n % 4 == 0);
        now += pacer.remaining(now);
    });
    now - start
}

#[test]
fn given_a_fast_run_with_heavy_frames_when_the_light_ones_follow_then_they_make_up_for_them() {
    // 60 frames of 4.2 ms are 251; a heavy one takes nearly three of them.
    let took = uneven_run(Duration::from_millis(12));
    assert!(took < Duration::from_millis(256), "{took:?}");
}
