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

    /// The machine runs at `speed`, so what is pushed from now on is played that much faster.
    fn set_speed(&mut self, _speed: GameSpeed) {}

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

/// About how many frames [`RingSink`]'s usual level looks back.
const USUAL_FRAMES: usize = 16;

/// Resamples a frame's audio to the device's rate and stores it in the ring the device callback
/// reads. It sets the resampler's trim from how far the ring was from its target when the frame
/// started ([`trim_for_fill`]; read at the end of the frame the ring would be a frame's worth
/// emptier and the trim would lean slow), so the two clocks stay together without a click.
///
/// Above the normal speed the sound is played as much faster, and higher, as the machine runs. A host
/// that does not reach the speed asked for makes too little sound for that, and the ring stays below
/// its target; the sound is then played as much less fast as the ring is low, so that it is slower
/// than asked for and not full of gaps.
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
    usual_level: usize,
    speed: GameSpeed,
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
            usual_level: target,
            speed: GameSpeed::NORMAL,
            volume: Volume::FULL,
            scratch: Vec::new(),
        }
    }

    /// How many times as fast as it was made the sound is played, in thousandths.
    fn played_speed(&self) -> u32 {
        let normal = 1_000;
        let asked = self.speed.percent() * 10;
        if asked <= normal || self.target == 0 {
            return asked;
        }
        let share = self.usual_level.min(self.target) as u64;
        let reached = u64::from(asked) * share / self.target as u64;
        // At most `asked`, so it fits.
        (reached as u32).max(normal)
    }
}

impl AudioSink for RingSink {
    fn frame_started(&mut self) {
        self.level = self.ring.fill();
        self.usual_level = (self.usual_level * (USUAL_FRAMES - 1) + self.level) / USUAL_FRAMES;
    }

    /// Fills the ring back up to its target with silence, as before the first frame of a run
    /// ([`prefill`]): the device has played it empty, and the frames that follow would otherwise
    /// arrive at a device with nothing in hand. The level read at this frame's start
    /// ([`AudioSink::frame_started`]) was the drained ring's, so it is put at the target: the
    /// next trim must not take the pause for a clock that drifted.
    fn resumed(&mut self) {
        prefill(&self.ring, self.target.saturating_sub(self.ring.fill()));
        self.level = self.target;
        self.usual_level = self.target;
    }

    fn set_volume(&mut self, volume: Volume) {
        self.volume = volume;
    }

    fn set_speed(&mut self, speed: GameSpeed) {
        if speed != self.speed {
            self.speed = speed;
            self.usual_level = self.target;
        }
    }

    fn missed(&self) -> Duration {
        let nanos = u128::from(self.ring.underruns()) * 1_000_000_000;
        Duration::from_nanos((nanos / u128::from(self.device_hz)) as u64)
    }

    fn push(&mut self, samples: &[i16]) {
        self.resampler
            .set_trim_ppm(trim_for_fill(self.level, self.target));
        let played = self.played_speed();
        self.resampler.set_speed(played);
        self.scratch.clear();
        self.resampler.process(samples, &mut self.scratch);
        self.volume.scale(&mut self.scratch);
        self.ring.push(&self.scratch);
    }
}

#[cfg(test)]
mod tests;
