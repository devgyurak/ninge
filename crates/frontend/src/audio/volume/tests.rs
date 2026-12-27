// SPDX-License-Identifier: Apache-2.0
//! Tests of `volume`: its range, its steps and what it does to a sample.

use super::*;

/// `samples` at `percent`.
fn scaled(percent: u8, mut samples: [i16; 4]) -> [i16; 4] {
    Volume::new(percent).expect("in range").scale(&mut samples);
    samples
}

#[test]
fn given_the_full_volume_when_samples_are_scaled_then_they_are_unchanged() {
    let samples = [i16::MIN, -1, 1, i16::MAX];
    assert_eq!(scaled(100, samples), samples);
}

#[test]
fn given_half_the_volume_when_samples_are_scaled_then_a_quarter_is_left() {
    assert_eq!(
        scaled(50, [i16::MIN, -400, 400, i16::MAX]),
        [-8192, -100, 100, 8191]
    );
}

#[test]
fn given_no_volume_when_samples_are_scaled_then_they_are_silence() {
    assert_eq!(scaled(0, [i16::MIN, -1, 1, i16::MAX]), [0; 4]);
}

#[test]
fn given_a_volume_near_an_end_when_it_is_changed_then_it_stops_there() {
    let near = |percent| Volume::new(percent).expect("in range");
    let seen = [
        near(98).changed(5),
        near(2).changed(-5),
        near(50).changed(5),
        near(50).changed(-5),
    ];
    assert_eq!(seen.map(Volume::percent), [100, 0, 55, 45]);
}

#[test]
fn given_more_than_100_percent_when_a_volume_is_made_then_there_is_none() {
    assert_eq!(
        [Volume::new(100), Volume::new(101)],
        [Some(Volume::FULL), None]
    );
}

#[test]
fn given_volumes_when_shown_then_zero_reads_muted() {
    let shown = [0, 5, 100].map(|percent| Volume::new(percent).expect("in range").to_string());
    assert_eq!(shown, ["muted", "5%", "100%"]);
}
