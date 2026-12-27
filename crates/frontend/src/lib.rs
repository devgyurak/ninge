// SPDX-License-Identifier: Apache-2.0
//! ninge: the terminal frontend.
//!
//! `ninge [<rom>]` runs a ROM and shows both of the machine's screens; without a ROM it shows the
//! start screen ([`start`]), where one is chosen.
//!
//! The original vertical layout; other layout modes are #62 and adaptive output rate #63. Three
//! threads (#218): emu runs the machine, render writes the frames and draws, input reads the
//! terminal and the pads ([`threads`]). Frames pass from emu to render through a triple buffer
//! ([`handoff`]), and the emu thread's rate comes from a [`pacing::Pacer`]: the sound device's
//! ring when there is one ([`audio`], #47), the machine's frame period otherwise. Frames go over
//! shared memory when the terminal accepts it and as zlib otherwise ([`transfer`], #6).

pub mod app;
pub mod audio;
pub mod cli;
pub mod clock;
pub mod controls;
pub mod cursor;
pub mod debugger;
mod diacritics;
pub mod executor;
pub mod folders;
pub mod gamepad;
pub mod handoff;
pub mod input;
pub mod kitty;
pub mod layout;
pub mod net;
pub mod pacing;
pub mod pattern;
pub mod pen;
pub mod placeholder;
pub mod record;
pub mod remembered;
pub mod render;
pub mod savefile;
#[cfg(unix)]
pub mod shm;
pub mod source;
pub mod speed;
pub mod start;
pub mod term;
pub mod threads;
pub mod transfer;
pub mod wireframe;
