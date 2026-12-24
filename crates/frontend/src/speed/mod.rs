// SPDX-License-Identifier: Apache-2.0
//! How well a run keeps up with the machine it emulates, for the debugger panel: its speed, the
//! frame that took longest, and how much sound the device went without.

use std::time::{Duration, Instant};

/// How much of the run a report covers: long enough to read, short enough to show a bad moment.
pub const WINDOW: Duration = Duration::from_secs(1);

/// What the panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// The machine's time over the host's in the last [`WINDOW`], in percent: 100 is full speed.
    pub percent: u32,
    /// The longest a frame of that window took to make, without the wait for the next. Over a
    /// frame's 16.7 ms the picture or the sound may stutter.
    pub slowest: Duration,
    /// The sound the device asked for and did not get since the run started, pauses apart. `None`
    /// without a device; once a device has failed it stays at what it was then.
    pub silence: Option<Duration>,
}

/// Measures a run frame by frame. It reads no clock: the emu loop hands it the times it has.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    /// When the window began; `None` before the first frame and after a pause.
    began: Option<Instant>,
    /// The machine's time in the window.
    emulated: Duration,
    slowest: Duration,
    /// What the sink had missed at the last frame, and what of that counts.
    missed: Option<Duration>,
    silence: Option<Duration>,
    /// The last whole window.
    window: Option<(u32, Duration)>,
}

impl Meter {
    /// A frame starts at `now`. It ends the window once that is [`WINDOW`] long.
    pub fn frame_started(&mut self, now: Instant) {
        let Some(began) = self.began else {
            self.began = Some(now);
            return;
        };
        let took = now.saturating_duration_since(began);
        // A machine that lets no time pass has no speed.
        if took >= WINDOW && !self.emulated.is_zero() {
            let percent =
                (self.emulated.as_micros() * 100 + took.as_micros() / 2) / took.as_micros();
            self.window = Some((u32::try_from(percent).unwrap_or(u32::MAX), self.slowest));
            self.began = Some(now);
            self.emulated = Duration::ZERO;
            self.slowest = Duration::ZERO;
        }
    }

    /// The frame let `emulated` pass on the machine and took `took` to make. `missed` is all the
    /// sound its sink's device has gone without so far, `None` while no sound is fed.
    pub fn frame_ran(&mut self, emulated: Duration, took: Duration, missed: Option<Duration>) {
        self.emulated += emulated;
        self.slowest = self.slowest.max(took);
        if let Some(now) = missed {
            // The first count is from before the run, or from the pause it comes after.
            let more = now.saturating_sub(self.missed.unwrap_or(now));
            self.silence = Some(self.silence.unwrap_or_default() + more);
        }
        self.missed = missed;
    }

    /// The run pauses: neither the time nor the silence until the next frame counts.
    pub fn paused(&mut self) {
        *self = Self {
            silence: self.silence,
            window: self.window,
            ..Self::default()
        };
    }

    /// What to show, `None` until the first window is whole.
    pub fn report(&self) -> Option<Report> {
        self.window.map(|(percent, slowest)| Report {
            percent,
            slowest,
            silence: self.silence,
        })
    }
}

#[cfg(test)]
mod tests;
