// SPDX-License-Identifier: Apache-2.0
//! Pacing: how long the emu side waits after a frame before it starts the next.
//!
//! The pacers never read a clock; their caller passes the `Instant`s, so a test controls time.
//! The emu loop is generic over [`Pacer`], so the way the machine is kept to its speed changes
//! without touching the loop (#47, plan §4.3):
//!
//! - [`AudioPacer`] waits out a frame period too, a little shorter or longer as the audio ring is
//!   below or above its target, so the device's clock sets the speed, sound does not run dry or lag,
//!   and the pictures still come evenly: the device takes its sound in lumps of many milliseconds,
//!   and a frame started at each lump would show every one of them.
//! - [`FramePacer`] waits out a frame period, the machine's real one ([`FRAME_TIME`]), when
//!   there is no sound to follow.
//! - [`Pacing`] is the one the run uses: audio while the device keeps up, and frame pacing for
//!   good from the first sign that it does not.
//!
//! Pacing changes wall-clock time only. What the machine computes, when input is applied (at
//! frame boundaries) and what a savestate holds do not depend on it.

use crate::speed::GameSpeed;
use ninge_core::{FRAME_CYCLES, MASTER_CLOCK_HZ};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// One frame of the machine: [`FRAME_CYCLES`] master cycles at [`MASTER_CLOCK_HZ`], 16.715113 ms
/// (about 59.826 Hz; `docs/hw/scheduler.md`, "Clocks"), so a game runs at the same speed with
/// and without a sound device. The terminal's own output rate is #63, not this.
pub const FRAME_TIME: Duration =
    Duration::from_nanos(FRAME_CYCLES * 1_000_000_000 / MASTER_CLOCK_HZ);

/// How much of the ring's distance from its target one frame makes up for: an eighth, so a lump the
/// device has just taken moves the next frame by a millisecond or so.
const CORRECTION: i64 = 8;

/// [`FRAME_TIME`] in nanoseconds, to count with below zero.
const FRAME_NANOS: i64 = FRAME_TIME.as_nanos() as i64;

/// The longest one audio wait lasts: two frame periods, so a key press or a stop is still seen
/// when the ring is far above its target.
pub const MAX_AUDIO_WAIT: Duration = FRAME_TIME.saturating_mul(2);

/// How long the device may go without pulling a single pair before it counts as stopped, and the
/// run falls back to frame pacing. A running device calls back every few milliseconds; one that
/// does not would otherwise stall the emu thread.
pub const STALL_LIMIT: Duration = Duration::from_millis(250);

/// How many frame starts in a row must see no pull before the device counts as stopped, besides
/// [`STALL_LIMIT`] passing, and for how long they must see none ([`STALL_SEEN`]). One long pause of the whole process (a laptop waking from sleep, a
/// debugger) is one frame start, so it never alone condemns a device.
pub const STALL_FRAMES: u32 = 3;

/// How long frame starts must see no pull before the device counts as stopped. At four times the
/// speed [`STALL_FRAMES`] of them pass in less time than a device that has just woken needs to call.
const STALL_SEEN: Duration = Duration::from_millis(100);

/// What the pacer reads of the audio ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// Pairs stored now.
    pub fill: usize,
    /// Pairs the device has asked for so far, stored or missing (`AudioRing::pulled`).
    pub pulled: u64,
}

/// What decides when the next frame starts.
pub trait Pacer {
    /// A frame starts at `now`.
    fn frame_started(&mut self, now: Instant);

    /// The frame that started last took `cycles` master cycles of the machine's time. Most take
    /// [`FRAME_CYCLES`]; a program can stretch one by writing VCOUNT (`docs/hw/display-timing.md`,
    /// "Writing VCOUNT"). A longer frame made more sound, so a pacer that follows sound waits longer too.
    fn frame_ran(&mut self, _cycles: u64) {}

    /// Runs the machine at `speed` from the running frame on.
    fn set_speed(&mut self, _speed: GameSpeed) {}

    /// How long to wait, at `now`, before the next frame; zero when it is already due.
    fn remaining(&self, now: Instant) -> Duration;

    /// Whether the audio ring is still being fed: false for a pacer that does not follow sound,
    /// and for [`Pacing`] once it has fallen back.
    fn feeds_audio(&self) -> bool {
        false
    }
}

/// The time of `cycles` master cycles on the machine.
pub fn machine_time(cycles: u64) -> Duration {
    let nanos = u128::from(cycles) * 1_000_000_000 / u128::from(MASTER_CLOCK_HZ);
    Duration::from_nanos(nanos as u64)
}

/// One frame every [`FRAME_TIME`], or in the time the machine's frame took when that is known
/// ([`Pacer::frame_ran`]). A frame is timed from when it was due, not from when it started, so a wait
/// that ends a little late does not slow the run. One that starts a whole frame late or more is not
/// made up for: the rate never catches up in a burst that shows. Above the normal speed that is still a
/// frame at the normal one, since frames there are short, and some of them take much longer than others.
#[derive(Clone, Copy, Debug)]
pub struct FramePacer {
    /// When the running frame was due, or started if it was far too late.
    due: Instant,
    deadline: Instant,
    /// How fast the machine's time passes.
    speed: GameSpeed,
}

impl FramePacer {
    /// A pacer whose first frame is due at `now`.
    pub fn new(now: Instant) -> Self {
        Self {
            due: now,
            deadline: now,
            speed: GameSpeed::NORMAL,
        }
    }

    /// The next frame is due `period` of the machine's time after this one was, and `correction`
    /// nanoseconds later.
    fn plan(&mut self, period: Duration, correction: i64) {
        let period = self.speed.lasts(period);
        let shift = Duration::from_nanos(correction.unsigned_abs());
        self.deadline = if correction < 0 {
            self.due + period.saturating_sub(shift)
        } else {
            self.due + period + shift
        };
    }
}

impl Pacer for FramePacer {
    fn frame_started(&mut self, now: Instant) {
        let on_time = now
            .checked_duration_since(self.deadline)
            .is_some_and(|late| late < self.speed.lasts(FRAME_TIME).max(FRAME_TIME));
        self.due = if on_time { self.deadline } else { now };
        self.plan(FRAME_TIME, 0);
    }

    fn frame_ran(&mut self, cycles: u64) {
        self.plan(machine_time(cycles), 0);
    }

    fn set_speed(&mut self, speed: GameSpeed) {
        self.speed = speed;
    }

    /// The time left until the deadline, or zero once it has passed. Zero still lets the caller
    /// poll, so pending keys and resizes are read every frame even when drawing overran.
    fn remaining(&self, now: Instant) -> Duration {
        self.deadline.saturating_duration_since(now)
    }
}

/// Follows the audio ring: a frame every frame period, as [`FramePacer`], corrected a little by how
/// far the ring was from `target` pairs when the frame started ([`CORRECTION`]). Two distances are made
/// up for in full: what the ring lacks to half its target, as it is about to run dry, and what it
/// holds beyond a frame above its target. The wait is capped at [`MAX_AUDIO_WAIT`], or at as much
/// longer as the machine runs slower.
///
/// `level` reads the ring, so a test gives it a fake.
#[derive(Clone, Debug)]
pub struct AudioPacer<F> {
    level: F,
    target: usize,
    device_hz: u32,
    /// `None` before the first frame.
    frames: Option<FramePacer>,
    /// What the ring's level at the start of the frame changes its wait by, in nanoseconds.
    correction: i64,
}

impl<F: Fn() -> Level> AudioPacer<F> {
    /// A pacer for a ring read through `level`, kept near `target` pairs, drained at `device_hz`
    /// pairs a second.
    ///
    /// # Panics
    ///
    /// When `device_hz` is zero.
    pub fn new(level: F, target: usize, device_hz: u32) -> Self {
        assert!(device_hz > 0, "a device rate of zero never drains");
        Self {
            level,
            target,
            device_hz,
            frames: None,
            correction: 0,
        }
    }

    /// The ring now.
    fn level(&self) -> Level {
        (self.level)()
    }

    /// How much later the next frame is due with `fill` pairs in the ring, in nanoseconds.
    fn correction(&self, fill: usize) -> i64 {
        // Pair counts are far below i64's range, and a second has 10^9 nanoseconds.
        let nanos = |pairs: i64| pairs.saturating_mul(1_000_000_000) / i64::from(self.device_hz);
        let excess = nanos(fill as i64 - self.target as i64);
        let near_dry = (excess + nanos(self.target as i64 / 2)).min(0);
        let far_above = (excess - FRAME_NANOS).max(0);
        excess / CORRECTION + near_dry + far_above
    }
}

impl<F: Fn() -> Level> Pacer for AudioPacer<F> {
    fn frame_started(&mut self, now: Instant) {
        self.correction = self.correction(self.level().fill);
        let frames = self.frames.get_or_insert(FramePacer::new(now));
        frames.frame_started(now);
        frames.plan(FRAME_TIME, self.correction);
    }

    fn frame_ran(&mut self, cycles: u64) {
        if let Some(frames) = &mut self.frames {
            frames.plan(machine_time(cycles), self.correction);
        }
    }

    fn set_speed(&mut self, speed: GameSpeed) {
        if let Some(frames) = &mut self.frames {
            frames.set_speed(speed);
        }
    }

    fn remaining(&self, now: Instant) -> Duration {
        self.frames.map_or(Duration::ZERO, |frames| {
            let longest = frames.speed.lasts(MAX_AUDIO_WAIT).max(MAX_AUDIO_WAIT);
            frames.remaining(now).min(longest)
        })
    }

    fn feeds_audio(&self) -> bool {
        true
    }
}

/// Notices a device that stopped pulling: seen once a frame, the count of pairs it has asked for
/// has not grown for [`STALL_FRAMES`] frame starts in a row, for [`STALL_SEEN`] of them, and longer
/// than [`STALL_LIMIT`].
///
/// It watches what the device does, not how full the ring is: an emulator that runs slower than
/// real time leaves the fill where it was while the device keeps calling back.
#[derive(Clone, Copy, Debug)]
struct StallWatch {
    last_pulled: Option<u64>,
    last_progress: Instant,
    idle_frames: u32,
    /// The first of those frame starts.
    idle_since: Instant,
    /// The last frame start.
    seen: Instant,
}

impl StallWatch {
    fn new(now: Instant) -> Self {
        Self {
            last_pulled: None,
            last_progress: now,
            idle_frames: 0,
            idle_since: now,
            seen: now,
        }
    }

    /// Notes that the device had asked for `pulled` pairs at `now`; true once it has stopped.
    fn stalled(&mut self, pulled: u64, now: Instant) -> bool {
        // After a long gap the whole process may have slept, and what was seen before it tells nothing.
        if now.saturating_duration_since(self.seen) >= STALL_SEEN {
            self.idle_frames = 0;
        }
        self.seen = now;
        if self.last_pulled == Some(pulled) {
            if self.idle_frames == 0 {
                self.idle_since = now;
            }
            self.idle_frames += 1;
        } else {
            self.idle_frames = 0;
            self.last_progress = now;
        }
        self.last_pulled = Some(pulled);
        self.idle_frames >= STALL_FRAMES
            && now.saturating_duration_since(self.last_progress) > STALL_LIMIT
            && now.saturating_duration_since(self.idle_since) >= STALL_SEEN
    }
}

/// The pacing a run uses: [`AudioPacer`] while the device keeps up, [`FramePacer`] after it does
/// not, for good (as the shared-memory to zlib switch is, AGENTS.md §2 rule 12).
///
/// It leaves audio at the first frame start that sees `failed` set (the device's error
/// callback sets it) or a stall ([`STALL_LIMIT`], [`STALL_FRAMES`]). It never goes back, so the
/// speed does not wander between two clocks, and [`Pacer::feeds_audio`] turns false so nothing
/// more is pushed.
#[derive(Debug)]
pub struct Pacing<F>(Mode<F>);

#[derive(Debug)]
enum Mode<F> {
    /// Following the device.
    Audio {
        pacer: AudioPacer<F>,
        /// Set by the device's error callback.
        failed: Arc<AtomicBool>,
        watch: StallWatch,
    },
    /// Frame pacing, for good.
    Frame(FramePacer),
}

impl<F: Fn() -> Level> Pacing<F> {
    /// Audio pacing from `now`, falling back when `failed` is set or the device stalls.
    pub fn audio(pacer: AudioPacer<F>, failed: Arc<AtomicBool>, now: Instant) -> Self {
        Self(Mode::Audio {
            pacer,
            failed,
            watch: StallWatch::new(now),
        })
    }

    /// Frame pacing from `now`, for a run with no sound device.
    pub fn frame(now: Instant) -> Self {
        Self(Mode::Frame(FramePacer::new(now)))
    }
}

impl<F: Fn() -> Level> Pacer for Pacing<F> {
    fn frame_started(&mut self, now: Instant) {
        if let Mode::Audio {
            pacer,
            failed,
            watch,
        } = &mut self.0
        {
            // `stalled` runs every frame, even after `failed`, so its record stays current.
            let stalled = watch.stalled(pacer.level().pulled, now);
            if failed.load(Ordering::Acquire) || stalled {
                let speed = pacer
                    .frames
                    .map_or(GameSpeed::NORMAL, |frames| frames.speed);
                let mut frames = FramePacer::new(now);
                frames.set_speed(speed);
                self.0 = Mode::Frame(frames);
            }
        }
        match &mut self.0 {
            Mode::Audio { pacer, .. } => pacer.frame_started(now),
            Mode::Frame(pacer) => pacer.frame_started(now),
        }
    }

    fn frame_ran(&mut self, cycles: u64) {
        match &mut self.0 {
            Mode::Audio { pacer, .. } => pacer.frame_ran(cycles),
            Mode::Frame(pacer) => pacer.frame_ran(cycles),
        }
    }

    fn set_speed(&mut self, speed: GameSpeed) {
        match &mut self.0 {
            Mode::Audio { pacer, .. } => pacer.set_speed(speed),
            Mode::Frame(pacer) => pacer.set_speed(speed),
        }
    }

    fn remaining(&self, now: Instant) -> Duration {
        match &self.0 {
            Mode::Audio { pacer, .. } => pacer.remaining(now),
            Mode::Frame(pacer) => pacer.remaining(now),
        }
    }

    fn feeds_audio(&self) -> bool {
        matches!(self.0, Mode::Audio { .. })
    }
}

/// Waits for `wait`, in steps that get shorter towards its end. A system wakes a thread later the
/// longer it slept, on macOS about 2 ms after a wait of 12 ms, and that would show from frame to
/// frame; a wait in steps ends within a tenth of a millisecond, and without keeping a core busy.
pub fn wait_in_steps(wait: Duration, now: impl Fn() -> Instant, mut sleep: impl FnMut(Duration)) {
    let end = now() + wait;
    loop {
        let left = end.saturating_duration_since(now());
        if left.is_zero() {
            break;
        }
        sleep(if left > FINE_WAIT {
            left * 3 / 4
        } else {
            left.min(LAST_STEP)
        });
    }
}

/// Below this much time left, [`wait_in_steps`] sleeps [`LAST_STEP`] at a time.
const FINE_WAIT: Duration = Duration::from_millis(2);
const LAST_STEP: Duration = Duration::from_micros(500);

#[cfg(test)]
mod tests;
