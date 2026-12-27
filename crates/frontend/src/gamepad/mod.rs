// SPDX-License-Identifier: Apache-2.0
//! Gamepads through `gilrs`, mapped to console buttons (#44). The mapping is pure:
//! [`PadEvent`] is what a `gilrs` event means to the console, [`Pad`] the buttons a pad holds, and
//! only [`Gamepads`] touches the library, as a thin adapter the loop polls once a frame.
//!
//! Which button stands for what is in [`crate::controls`], and the user can change it. The left stick
//! (past [`DEADZONE`]) is always the D-pad. The pad's buttons are OR-ed with the keyboard's
//! (`App::step`).

use crate::controls::{Bindings, Control};
use gilrs::{Axis, Button, EventType, Gilrs};
use ninge_core::Buttons;

/// How far the left stick must lean, 0 to 1, before it presses the D-pad: half way, so a worn
/// stick that rests off center does not press by itself, and a deliberate lean always does.
pub const DEADZONE: f32 = 0.5;

/// What a gamepad event means to the console.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEvent {
    /// A button went down (`true`) or up.
    Button(Button, bool),
    /// An axis moved to a value in -1 to 1.
    Axis(Axis, f32),
    /// A pad was unplugged: its buttons let go.
    Disconnected,
}

/// What `event` means to the console, `None` for what it ignores.
pub fn translate(event: &EventType) -> Option<PadEvent> {
    match *event {
        EventType::ButtonPressed(button, _) => Some(PadEvent::Button(button, true)),
        EventType::ButtonReleased(button, _) => Some(PadEvent::Button(button, false)),
        EventType::AxisChanged(axis, value, _) => Some(PadEvent::Axis(axis, value)),
        EventType::Disconnected => Some(PadEvent::Disconnected),
        _ => None,
    }
}

/// The buttons the pads hold now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    /// Whether each control's button is held, a bit each in the order of [`Control::ALL`].
    held: u32,
    /// The left stick, each axis -1 to 1.
    stick: (f32, f32),
    /// Which button stands for what.
    bindings: Bindings<Button>,
}

impl Pad {
    /// No button held.
    pub fn new() -> Self {
        Self::default()
    }

    /// The same with the user's own buttons; none held.
    #[must_use]
    pub fn with_bindings(self, bindings: Bindings<Button>) -> Self {
        Self {
            bindings,
            ..Self::default()
        }
    }

    /// Takes an event, and says which control's button went down.
    pub fn handle(&mut self, event: PadEvent) -> Option<Control> {
        match event {
            PadEvent::Button(button, down) => {
                let control = self.bindings.control(button)?;
                let bit = 1 << control.index();
                let was_up = self.held & bit == 0;
                if down {
                    self.held |= bit;
                } else {
                    self.held &= !bit;
                }
                return (down && was_up).then_some(control);
            }
            PadEvent::Axis(Axis::LeftStickX, value) => self.stick.0 = value,
            PadEvent::Axis(Axis::LeftStickY, value) => self.stick.1 = value,
            PadEvent::Axis(..) => {}
            // With several pads, one leaving lets go of what the others hold too: the state is
            // one set of buttons, and the next event of a pad that is still held re-presses.
            PadEvent::Disconnected => self.release_all(),
        }
        None
    }

    /// Lets every button and the stick go, as when the terminal loses focus.
    pub fn release_all(&mut self) {
        self.held = 0;
        self.stick = (0.0, 0.0);
    }

    /// The console buttons held: the pad's buttons and the stick's leans. `gilrs` reports the
    /// stick's Y as positive going up.
    pub fn buttons(&self) -> Buttons {
        let (x, y) = self.stick;
        let lean = |on: bool, button: Buttons| if on { button } else { Buttons::empty() };
        let held = Control::ALL
            .iter()
            .filter(|control| self.is_held(**control))
            .fold(Buttons::empty(), |all, control| all | control.button());
        held | lean(x > DEADZONE, Buttons::RIGHT)
            | lean(x < -DEADZONE, Buttons::LEFT)
            | lean(y > DEADZONE, Buttons::UP)
            | lean(y < -DEADZONE, Buttons::DOWN)
    }

    /// Whether the button of the microphone is held.
    pub const fn mic(&self) -> bool {
        self.is_held(Control::Mic)
    }

    const fn is_held(&self, control: Control) -> bool {
        self.held & (1 << control.index()) != 0
    }
}

/// The `gilrs` library behind a thin adapter: `None` when it could not start (no input subsystem,
/// say), which is not an error: the keyboard and mouse still work.
pub struct Gamepads {
    gilrs: Option<Gilrs>,
}

impl Gamepads {
    /// Starts the library.
    pub fn open() -> Self {
        Self {
            gilrs: Gilrs::new().ok(),
        }
    }

    /// Whether the library started.
    pub const fn available(&self) -> bool {
        self.gilrs.is_some()
    }

    /// How many pads are plugged in now, asked of the library rather than counted from events.
    pub fn connected(&self) -> u32 {
        self.gilrs.as_ref().map_or(0, |g| {
            u32::try_from(g.gamepads().count()).unwrap_or(u32::MAX)
        })
    }

    /// The events since the last call, translated.
    pub fn poll(&mut self) -> Vec<PadEvent> {
        let mut events = Vec::new();
        if let Some(gilrs) = &mut self.gilrs {
            while let Some(event) = gilrs.next_event() {
                events.extend(translate(&event.event));
            }
        }
        events
    }
}

#[cfg(test)]
mod tests;
