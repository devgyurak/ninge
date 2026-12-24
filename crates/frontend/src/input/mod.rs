// SPDX-License-Identifier: Apache-2.0
//! The keyboard as a host input: which console buttons are held, whether the player blows into
//! the microphone, and whether the lid is closed. Pure state, no terminal: [`Keys`] takes crossterm
//! key events and gives back the buttons, so a mapping is tested without a terminal and the poll
//! can move to an input thread (#218) without touching it.
//!
//! Which key stands for what is in [`crate::controls`], and the user can change it. Letters match in
//! either case, so Shift never drops a button.
//!
//! # Key release
//!
//! A terminal reports key release only after the kitty keyboard protocol is on (`kitty`, #44). Without
//! it a press is all the app ever sees, so the key counts as held for [`FALLBACK_HOLD_FRAMES`]
//! frames, then lets go. A key held down keeps its button only until the terminal's first repeat,
//! which usually comes 250 to 600 ms after the press, much later than the hold ends: the button
//! drops for the gap, then each repeat press renews it. That is a limit of the fixed count, not
//! of the terminal; a terminal with the keyboard protocol has no gap. The lid key toggles on the
//! press that finds it up, so holding it past the hold toggles it again at the first repeat.

use crate::controls::{Bindings, COUNT, Control, plain};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ninge_core::{Buttons, Input};

/// Frames a press stays held when the terminal does not report release: 6, about 100 ms at the 60
/// Hz output rate. A game polls the keys once a frame, so a tap must outlast a frame or two to be
/// seen; much longer and a tap feels sticky, because nothing ends it early. A held key is not kept
/// held across the delay before its first repeat (see the module doc).
pub const FALLBACK_HOLD_FRAMES: u8 = 6;

/// How long a key stays held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Hold {
    /// Not held.
    #[default]
    Up,
    /// Held until the terminal reports its release.
    UntilRelease,
    /// Held for this many more frames (at least 1): the terminal does not report release.
    Frames(u8),
}

/// The keys held now, and the lid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    /// Whether the terminal reports key release (the kitty keyboard protocol is on).
    release_reported: bool,
    /// The hold of each control's key, in the order of [`Control::ALL`].
    held: [Hold; COUNT],
    /// Whether the lid is closed.
    hinge_closed: bool,
    /// Which key stands for what.
    bindings: Bindings<KeyCode>,
}

impl Hold {
    /// The hold a press starts: until release when the terminal reports it, else a fixed count.
    pub(crate) const fn pressed(release_reported: bool) -> Self {
        if release_reported {
            Self::UntilRelease
        } else {
            Self::Frames(FALLBACK_HOLD_FRAMES)
        }
    }

    /// Whether the key is held.
    pub(crate) fn is_held(self) -> bool {
        self != Self::Up
    }

    /// The hold after one frame: a fixed count runs down.
    pub(crate) const fn after_frame(self) -> Self {
        match self {
            Self::Frames(1) => Self::Up,
            Self::Frames(n) => Self::Frames(n - 1),
            other => other,
        }
    }
}

impl Keys {
    /// No key held, the lid open, on a terminal that reports key release or not.
    pub fn new(release_reported: bool) -> Self {
        Self {
            release_reported,
            held: [Hold::Up; COUNT],
            hinge_closed: false,
            bindings: Bindings::default(),
        }
    }

    /// The same with the user's own keys; none held.
    #[must_use]
    pub fn with_bindings(self, bindings: Bindings<KeyCode>) -> Self {
        Self {
            bindings,
            held: [Hold::Up; COUNT],
            ..self
        }
    }

    /// Which key stands for what.
    pub const fn bindings(&self) -> Bindings<KeyCode> {
        self.bindings
    }

    /// Whether the terminal reports key release.
    pub const fn release_reported(&self) -> bool {
        self.release_reported
    }

    /// Takes a key event: a press holds the key (and a press of the lid key toggles the lid), a
    /// release lets it go. A repeat changes nothing; a legacy terminal sends its repeats as
    /// presses, which renew the hold. A key with Ctrl, Alt or Super is not the player's.
    /// Returns the control whose key went down.
    pub fn handle(&mut self, event: &KeyEvent) -> Option<Control> {
        let key = self.bindings.control(plain(event.code))?;
        match event.kind {
            // A release is honored whatever the modifiers are now: Ctrl may have gone down after
            // the key did, and the key must not stay held.
            KeyEventKind::Release => self.held[key.index()] = Hold::Up,
            KeyEventKind::Repeat => {}
            KeyEventKind::Press => {
                let others = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
                if event.modifiers.intersects(others) {
                    return None;
                }
                // The lid toggles on the press that finds it up, so a key's repeats that come
                // within the hold do not flip it back and forth. A hold that has run out before
                // the first repeat (see the module doc) lets that repeat toggle it again.
                let was_up = self.held[key.index()] == Hold::Up;
                if key == Control::Lid && was_up {
                    self.toggle_lid();
                }
                self.held[key.index()] = Hold::pressed(self.release_reported);
                return was_up.then_some(key);
            }
        }
        None
    }

    /// Lets every key go, as when the terminal loses focus: the release of a key held while the
    /// window changed would never arrive. The lid keeps its state.
    pub fn release_all(&mut self) {
        self.held = [Hold::Up; COUNT];
    }

    /// The console buttons held.
    pub fn buttons(&self) -> Buttons {
        Control::ALL
            .iter()
            .filter(|key| self.is_held(**key))
            .fold(Buttons::empty(), |all, key| all | key.button())
    }

    /// Whether the player is blowing into the microphone.
    pub fn mic(&self) -> bool {
        self.is_held(Control::Mic)
    }

    /// Whether the lid is closed.
    pub const fn hinge_closed(&self) -> bool {
        self.hinge_closed
    }

    /// Closes the lid, or opens it.
    pub const fn toggle_lid(&mut self) {
        self.hinge_closed = !self.hinge_closed;
    }

    /// The host input for the frame about to run, without the wall time.
    pub fn input(&self) -> Input {
        Input::new()
            .with_buttons(self.buttons())
            .with_mic(self.mic())
            .with_hinge_closed(self.hinge_closed)
    }

    /// One frame has passed: a hold without a release event runs down.
    pub fn end_frame(&mut self) {
        self.held
            .iter_mut()
            .for_each(|hold| *hold = hold.after_frame());
    }

    fn is_held(&self, key: Control) -> bool {
        self.held[key.index()].is_held()
    }
}

#[cfg(test)]
mod tests;
