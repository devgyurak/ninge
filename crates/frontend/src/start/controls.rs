// SPDX-License-Identifier: Apache-2.0
//! The start screen's page for the keys and gamepad buttons: a row for each control, a column for each
//! device. Enter on one waits for the key or button to use from then on.

use super::view::{accent, dim, lines};
use super::{Message, StartScreen};
use crate::controls::{Bindings, COUNT, Control, Controls, key_name, pad_name, plain, refusal};
use crate::gamepad::PadEvent;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Widget};

/// What is said once everything is put back.
pub(super) const ALL_DEFAULT: &str = "all keys and buttons are the default ones again";

/// The row under the controls, which puts them all back.
const RESET: usize = COUNT;
/// The columns of the page: a mark and the control's name, and each device's column.
const NAME: usize = 16;
const DEVICE: usize = 18;
/// The page's width, borders included.
pub(super) const WIDTH: u16 = (NAME + 2 * DEVICE + 2) as u16;
/// The page's height: borders, the head, the controls, a free line and the reset row.
pub(super) const HEIGHT: u16 = COUNT as u16 + 5;

/// The two devices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Device {
    #[default]
    Keyboard,
    Gamepad,
}

/// Where one is on the page.
#[derive(Clone, Debug, Default)]
pub(super) struct Page {
    /// A place in [`Control::ALL`], or [`RESET`].
    row: usize,
    device: Device,
    /// Whether the next key or button is taken for the control.
    waiting: bool,
    message: Option<Message>,
}

impl Page {
    /// Takes a key press. Returns whether the page stays open.
    pub(super) fn key(&mut self, key: &KeyEvent, controls: &mut Controls) -> bool {
        self.message = None;
        if self.waiting {
            // A repeat is of the Enter that began the wait.
            if key.kind == KeyEventKind::Press {
                self.take_key(key, controls);
            }
            return true;
        }
        match key.code {
            KeyCode::Esc => return false,
            KeyCode::Up | KeyCode::BackTab => self.row = (self.row + RESET) % (RESET + 1),
            KeyCode::Down | KeyCode::Tab => self.row = (self.row + 1) % (RESET + 1),
            KeyCode::Left => self.device = Device::Keyboard,
            KeyCode::Right => self.device = Device::Gamepad,
            KeyCode::Enter | KeyCode::Char(' ') => match self.control() {
                Some(_) => self.waiting = true,
                None => {
                    *controls = Controls::default();
                    self.note(ALL_DEFAULT.to_string());
                }
            },
            KeyCode::Backspace => self.set_default(controls),
            KeyCode::Delete => {
                if let Some(control) = self.control() {
                    match self.device {
                        Device::Keyboard => controls.keys.set(control, None),
                        Device::Gamepad => controls.pad.set(control, None),
                    };
                }
            }
            _ => {}
        }
        true
    }

    /// Takes a gamepad event: a button that goes down is the one that was waited for.
    pub(super) fn pad(&mut self, event: PadEvent, controls: &mut Controls) {
        let (PadEvent::Button(button, true), Some(control)) = (event, self.control()) else {
            return;
        };
        if !self.waiting || self.device != Device::Gamepad {
            return;
        }
        match pad_name(button) {
            Some(_) => {
                self.waiting = false;
                let swapped = controls.pad.set(control, Some(button));
                let name = |control| controls.pad.of(control).and_then(pad_name);
                self.tell(control, swapped, |control| name(control).map(String::from));
            }
            None => self.refuse("ninge does not know that button".to_string()),
        }
    }

    /// Whether the next key is taken for the control.
    pub(super) fn waits_for_key(&self) -> bool {
        self.waiting && self.device == Device::Keyboard
    }

    /// The control one is on, `None` on the reset row.
    fn control(&self) -> Option<Control> {
        Control::ALL.get(self.row).copied()
    }

    /// A key while one is waited for: Esc drops it.
    fn take_key(&mut self, key: &KeyEvent, controls: &mut Controls) {
        let Some(control) = self.control() else {
            return;
        };
        let code = plain(key.code);
        let chord = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
        if code == KeyCode::Esc {
            self.waiting = false;
        } else if self.device == Device::Gamepad {
            // The gamepad's turn.
        } else if key.modifiers.intersects(chord) {
            self.refuse("use a key by itself, without Ctrl, Alt or Cmd".to_string());
        } else if let Some(why) = refusal(code) {
            let name = key_name(code).unwrap_or_else(|| "that key".to_string());
            self.refuse(format!("{name} {why}: use another key"));
        } else {
            self.waiting = false;
            let swapped = controls.keys.set(control, Some(code));
            let name = |control| controls.keys.of(control).and_then(key_name);
            self.tell(control, swapped, name);
        }
    }

    /// Puts the control's key or button back to the default one.
    fn set_default(&mut self, controls: &mut Controls) {
        let Some(control) = self.control() else {
            return;
        };
        match self.device {
            Device::Keyboard => {
                let key = Bindings::<KeyCode>::default().of(control);
                let swapped = controls.keys.set(control, key);
                let name = |control| controls.keys.of(control).and_then(key_name);
                self.tell(control, swapped, name);
            }
            Device::Gamepad => {
                let button = Bindings::<gilrs::Button>::default().of(control);
                let swapped = controls.pad.set(control, button);
                let name = |control| controls.pad.of(control).and_then(pad_name);
                self.tell(control, swapped, |control| name(control).map(String::from));
            }
        }
    }

    /// Says what `control` got, and what the control that lost it has now.
    fn tell(
        &mut self,
        control: Control,
        swapped: Option<Control>,
        now: impl Fn(Control) -> Option<String>,
    ) {
        let has = |control: Control| {
            let input = now(control).unwrap_or_else(|| "none".to_string());
            format!("{}: {input}", control.name())
        };
        let mut text = has(control);
        if let Some(other) = swapped {
            text.push_str(&format!(", and so {}", has(other)));
        }
        self.note(text);
    }

    fn note(&mut self, text: String) {
        self.message = Some(Message::Note(text));
    }

    fn refuse(&mut self, text: String) {
        self.message = Some(Message::Error(text));
    }

    pub(super) fn message(&self) -> Option<&Message> {
        self.message.as_ref()
    }

    /// What one can do here.
    pub(super) fn hint(&self) -> &'static str {
        match (self.waiting, self.device, self.control()) {
            (true, Device::Keyboard, _) => "Press the key to use.",
            (true, Device::Gamepad, _) => "Press the button on the gamepad.",
            (_, _, None) => "Enter puts every key and button back to the default one.",
            (_, Device::Keyboard, _) => {
                "Enter, then the key to use. H J K L, Space and D also move the touch cursor while that is on (Tab)."
            }
            (_, Device::Gamepad, _) => {
                "Enter, then the button to use. The left stick is always the D-pad."
            }
        }
    }

    /// The keys of the page, and what they do.
    pub(super) fn keys(&self) -> &'static [(&'static str, &'static str)] {
        if self.waiting {
            &[("Esc", "cancel")]
        } else {
            &[
                ("↑↓←→", "move"),
                ("Enter", "change"),
                ("Backspace", "default"),
                ("Delete", "none"),
                ("Esc", "back"),
            ]
        }
    }
}

/// Draws the page, and says on which line the row one is on is.
pub(super) fn draw(screen: &StartScreen, page: &Page, area: Rect, buffer: &mut Buffer) -> u16 {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(accent())
        .title(Span::styled(
            " Controls ",
            Style::new().add_modifier(Modifier::BOLD),
        ));
    let inside = block.inner(area);
    block.render(area, buffer);
    let line = |index: usize| Rect::new(inside.x, inside.y + lines(index), inside.width, 1);
    let head = format!("{:NAME$}{:DEVICE$}{:DEVICE$}", "", " Keyboard", " Gamepad");
    Line::styled(head, dim()).render(line(0), buffer);
    for (index, control) in Control::ALL.into_iter().enumerate() {
        control_line(screen, page, index, control).render(line(index + 1), buffer);
    }
    let on = page.row == RESET;
    let reset = Line::from_iter([
        Span::styled(if on { "› " } else { "  " }, accent()),
        Span::styled("all back to default", if on { accent() } else { dim() }),
    ]);
    reset.render(line(RESET + 2), buffer);
    line(if on { RESET + 2 } else { page.row + 1 }).y
}

fn control_line(
    screen: &StartScreen,
    page: &Page,
    index: usize,
    control: Control,
) -> Line<'static> {
    let on = page.row == index;
    let name = NAME - 2;
    let cell = |device: Device, text: Option<String>| {
        let here = on && page.device == device;
        let text = match text {
            _ if here && page.waiting => "press …".to_string(),
            Some(text) => text,
            None => "none".to_string(),
        };
        let shown = if here {
            format!("[{text}]")
        } else {
            format!(" {text} ")
        };
        let style = if here { accent() } else { Style::new() };
        Span::styled(format!("{shown:<DEVICE$}"), style)
    };
    let controls = &screen.controls;
    let button = controls.pad.of(control).and_then(pad_name);
    Line::from_iter([
        Span::styled(if on { "› " } else { "  " }, accent()),
        Span::styled(
            format!("{:<name$}", control.name()),
            if on { accent() } else { Style::new() },
        ),
        cell(
            Device::Keyboard,
            controls.keys.of(control).and_then(key_name),
        ),
        cell(Device::Gamepad, button.map(String::from)),
    ])
}
