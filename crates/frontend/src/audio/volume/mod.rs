// SPDX-License-Identifier: Apache-2.0
//! How loud the run plays. It scales the samples on their way to the sound device; the machine and an
//! input log know nothing of it.

use std::fmt;

/// A volume in percent, from 0 (silent) to 100 (the machine's samples as they are).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume(u8);

impl Default for Volume {
    fn default() -> Self {
        Self::FULL
    }
}

impl Volume {
    /// The machine's samples unchanged.
    pub const FULL: Self = Self(100);
    /// The percent one press of a volume key changes.
    pub const STEP: i8 = 5;

    /// The volume of `percent`, or `None` above 100.
    pub fn new(percent: u8) -> Option<Self> {
        (percent <= Self::FULL.0).then_some(Self(percent))
    }

    /// The volume in percent.
    pub fn percent(self) -> u8 {
        self.0
    }

    /// The volume `percent` higher (lower when negative), held between 0 and 100.
    #[must_use]
    pub fn changed(self, percent: i8) -> Self {
        Self(self.0.saturating_add_signed(percent).min(Self::FULL.0))
    }

    /// Scales `samples`. The factor is the square of the volume: an ear hears about that as even
    /// steps, where a plain factor would do nearly all of its work near 0.
    pub fn scale(self, samples: &mut [i16]) {
        if self == Self::FULL {
            return;
        }
        let factor = i32::from(self.0) * i32::from(self.0);
        for sample in samples {
            // At most the sample itself: the factor is under 100 * 100.
            *sample = (i32::from(*sample) * factor / 10_000) as i16;
        }
    }
}

impl fmt::Display for Volume {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => write!(f, "muted"),
            percent => write!(f, "{percent}%"),
        }
    }
}

#[cfg(test)]
mod tests;
