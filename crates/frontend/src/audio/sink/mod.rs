// SPDX-License-Identifier: Apache-2.0
//! Where the emu loop sends each frame's audio (#47).

use super::prefill;
use super::resample::{Resampler, trim_for_fill};
use super::ring::AudioRing;
use super::volume::Volume;
use crate::speed::GameSpeed;
use std::sync::Arc;
use std::time::Duration;

/// Takes the audio of one machine frame: interleaved stereo `i16` at the machine's output rate.
pub trait AudioSink {
    /// A frame is about to run. The emulation takes a good part of a frame's time, in which the
    /// device keeps playing, so a sink that wants the ring's level reads it here.
    fn frame_started(&mut self) {}

    /// The run goes on after a pause, in which nothing was pushed and the device played what was
    /// left. Called before the first frame after it.
    fn resumed(&mut self) {}

    /// Plays what is pushed from now on at `volume`.
    fn set_volume(&mut self, _volume: Volume) {}

    /// The machine runs at `asked`, or on a host that is too slow for that `reached` times as fast as
    /// the real one, so what is pushed from now on is played that much faster.
    fn set_speed(&mut self, _asked: GameSpeed, _reached: Option<f64>) {}

    /// How much sound the device has asked for and not got, pauses included. It only grows.
    fn missed(&self) -> Duration {
        Duration::ZERO
    }

    /// Handles one frame's samples. Never called with an empty slice.
    fn push(&mut self, samples: &[i16]);
}

/// A sink that drops everything, for a run with no sound device.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoAudio;

impl AudioSink for NoAudio {
    fn push(&mut self, _samples: &[i16]) {}
}

/// About how many frames at the normal speed [`RingSink`]'s usual level looks back.
const USUAL_FRAMES: f64 = 16.0;

/// How much faster the sound is played for a ring that is a whole target above its own.
const LEVEL_GAIN: f64 = 0.1;

/// Resamples a frame's audio to the device's rate and stores it in the ring the device callback
/// reads. It sets the resampler's trim from how far the ring was from its target when the frame
/// started ([`trim_for_fill`]; read at the end of the frame the ring would be a frame's worth
/// emptier and the trim would lean slow), so the two clocks stay together without a click.
///
/// Above the normal speed the sound is played as much faster, and higher, as the machine runs. A host
/// that is too slow for the speed asked for makes too little sound for that, and it would be full of
/// gaps; the sound is then played at the speed that is reached. That is measured, so the ring still
/// wanders a little, and the sound follows its level a little too ([`LEVEL_GAIN`]).
#[derive(Debug)]
pub struct RingSink {
    ring: Arc<AudioRing>,
    device_hz: u32,
    resampler: Resampler,
    target: usize,
    /// The ring's fill when the frame started; the target before the first.
    level: usize,
    /// The level over the last frames: the device takes its sound in lumps, which must not be heard as
    /// a change of pitch.
    usual_level: f64,
    /// The speed asked for, and what a host that is too slow for it reaches as a factor.
    speed: GameSpeed,
    reached: Option<f64>,
    volume: Volume,
    scratch: Vec<i16>,
}

impl RingSink {
    /// A sink for `ring`, drained at `device_hz`, kept near `target` pairs.
    pub fn new(ring: Arc<AudioRing>, device_hz: u32, target: usize) -> Self {
        Self {
            ring,
            device_hz,
            resampler: Resampler::for_machine(device_hz),
            target,
            level: target,
            usual_level: target as f64,
            speed: GameSpeed::NORMAL,
            reached: None,
            volume: Volume::FULL,
            scratch: Vec::new(),
        }
    }

    /// How many times as fast as it was made the sound is played.
    fn played_speed(&self) -> f64 {
        let asked = f64::from(self.speed.percent()) / 100.0;
        match self.reached {
            // Below the normal speed the machine itself is too slow, as it can be without this.
            Some(reached) if asked > 1.0 => {
                let target = self.target.max(1) as f64;
                // A little below the target, so that the pacer has no reason to wait.
                let off = self.usual_level / target - 0.85;
                (reached * (1.0 + LEVEL_GAIN * off)).clamp(1.0, asked)
            }
            // The pacer keeps the ring at its target.
            _ => asked,
        }
    }
}

impl AudioSink for RingSink {
    fn frame_started(&mut self) {
        self.level = self.ring.fill();
        // As long a time at every speed.
        let frames = USUAL_FRAMES * f64::from(self.speed.percent()) / 100.0;
        self.usual_level += (self.level as f64 - self.usual_level) / frames;
    }

    /// Fills the ring back up to its target with silence, as before the first frame of a run
    /// ([`prefill`]): the device has played it empty, and the frames that follow would otherwise
    /// arrive at a device with nothing in hand. The level read at this frame's start
    /// ([`AudioSink::frame_started`]) was the drained ring's, so it is put at the target: the
    /// next trim must not take the pause for a clock that drifted.
    fn resumed(&mut self) {
        prefill(&self.ring, self.target.saturating_sub(self.ring.fill()));
        self.level = self.target;
        self.usual_level = self.target as f64;
    }

    fn set_volume(&mut self, volume: Volume) {
        self.volume = volume;
    }

    fn set_speed(&mut self, asked: GameSpeed, reached: Option<f64>) {
        self.speed = asked;
        self.reached = reached;
    }

    fn missed(&self) -> Duration {
        let nanos = u128::from(self.ring.underruns()) * 1_000_000_000;
        Duration::from_nanos((nanos / u128::from(self.device_hz)) as u64)
    }

    fn push(&mut self, samples: &[i16]) {
        self.resampler
            .set_trim_ppm(trim_for_fill(self.level, self.target));
        // At most four times, in thousandths.
        let played = (self.played_speed() * 1_000.0).round() as u32;
        self.resampler.set_speed(played);
        self.scratch.clear();
        self.resampler.process(samples, &mut self.scratch);
        self.volume.scale(&mut self.scratch);
        self.ring.push(&self.scratch);
    }
}

#[cfg(test)]
mod tests;
