// SPDX-License-Identifier: Apache-2.0
//! Which key and which gamepad button stand for what: the defaults, the user's own, and the file they
//! are kept in. Pure but for that file; [`crate::input`] and [`crate::gamepad`] look presses up here.
//!
//! A key or button stands for one control at most. Giving it to another one swaps the two, so no
//! control is left without a key by accident. A control can be left without one on purpose.
//!
//! The file is a text of `key.a = X` and `pad.a = East` lines that a person can edit. It holds for
//! every run, whether its program was chosen on the start screen or on the command line. A line that
//! is not understood is skipped, so a typo costs one key and not all of them.

use crate::folders;
use crate::savefile::{read_optional, write_atomic};
use crossterm::event::KeyCode;
use gilrs::Button;
use ninge_core::Buttons;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

/// Something a key or a gamepad button can stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// The D-pad.
    Up,
    /// The D-pad.
    Down,
    /// The D-pad.
    Left,
    /// The D-pad.
    Right,
    /// The A button.
    A,
    /// The B button.
    B,
    /// The X button.
    X,
    /// The Y button.
    Y,
    /// The left shoulder button.
    L,
    /// The right shoulder button.
    R,
    /// Start.
    Start,
    /// Select.
    Select,
    /// The microphone: blowing while held.
    Mic,
    /// The lid: a press toggles it.
    Lid,
    /// Runs the machine slower.
    Slower,
    /// Runs the machine faster.
    Faster,
    /// Goes from the normal speed to the last other one, and back.
    FastForward,
}

/// How many controls there are.
pub const COUNT: usize = 17;

impl Control {
    /// Every control, in the order of the enum.
    pub const ALL: [Self; COUNT] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::A,
        Self::B,
        Self::X,
        Self::Y,
        Self::L,
        Self::R,
        Self::Start,
        Self::Select,
        Self::Mic,
        Self::Lid,
        Self::Slower,
        Self::Faster,
        Self::FastForward,
    ];

    /// The control's place in [`Control::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The console button it stands for, none for what is no button.
    pub const fn button(self) -> Buttons {
        match self {
            Self::Up => Buttons::UP,
            Self::Down => Buttons::DOWN,
            Self::Left => Buttons::LEFT,
            Self::Right => Buttons::RIGHT,
            Self::A => Buttons::A,
            Self::B => Buttons::B,
            Self::X => Buttons::X,
            Self::Y => Buttons::Y,
            Self::L => Buttons::L,
            Self::R => Buttons::R,
            Self::Start => Buttons::START,
            Self::Select => Buttons::SELECT,
            Self::Mic | Self::Lid | Self::Slower | Self::Faster | Self::FastForward => {
                Buttons::empty()
            }
        }
    }

    /// What it is called on the screen, and in lower case in the file.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::L => "L",
            Self::R => "R",
            Self::Start => "Start",
            Self::Select => "Select",
            Self::Mic => "Microphone",
            Self::Lid => "Lid",
            Self::Slower => "Slower",
            Self::Faster => "Faster",
            Self::FastForward => "Fast forward",
        }
    }
}

/// What stands for each control, at most one `T` each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bindings<T>([Option<T>; COUNT]);

impl<T: Copy + PartialEq> Bindings<T> {
    /// What stands for `control`.
    pub const fn of(&self, control: Control) -> Option<T> {
        self.0[control.index()]
    }

    /// What `input` stands for.
    pub fn control(&self, input: T) -> Option<Control> {
        Control::ALL
            .into_iter()
            .find(|control| self.of(*control) == Some(input))
    }

    /// Has `input` stand for `control`, or nothing. The control it stood for before gets the one
    /// `control` had, and is returned.
    pub fn set(&mut self, control: Control, input: Option<T>) -> Option<Control> {
        let had = self.of(control);
        let other = input
            .and_then(|input| self.control(input))
            .filter(|other| *other != control);
        if let Some(other) = other {
            self.0[other.index()] = had;
        }
        self.0[control.index()] = input;
        other
    }
}

/// The keys: the arrows are the D-pad, `X` A, `Z` B, `S` X, `A` Y, `Q` L, `W` R, Enter Start,
/// Backspace Select, `M` the microphone and the grave accent the lid (#44). `[` and `]` are slower and
/// faster, and `\` fast forward.
impl Default for Bindings<KeyCode> {
    fn default() -> Self {
        Self(
            [
                KeyCode::Up,
                KeyCode::Down,
                KeyCode::Left,
                KeyCode::Right,
                KeyCode::Char('x'),
                KeyCode::Char('z'),
                KeyCode::Char('s'),
                KeyCode::Char('a'),
                KeyCode::Char('q'),
                KeyCode::Char('w'),
                KeyCode::Enter,
                KeyCode::Backspace,
                KeyCode::Char('m'),
                KeyCode::Char('`'),
                KeyCode::Char('['),
                KeyCode::Char(']'),
                KeyCode::Char('\\'),
            ]
            .map(Some),
        )
    }
}

/// The gamepad's buttons. The face buttons go by position, not by label, so the layout feels like the
/// console's whatever the pad's own markings are: East is A, South B, North X, West Y (#44). The
/// microphone, the lid and the speed have no button.
impl Default for Bindings<Button> {
    fn default() -> Self {
        Self([
            Some(Button::DPadUp),
            Some(Button::DPadDown),
            Some(Button::DPadLeft),
            Some(Button::DPadRight),
            Some(Button::East),
            Some(Button::South),
            Some(Button::North),
            Some(Button::West),
            Some(Button::LeftTrigger),
            Some(Button::RightTrigger),
            Some(Button::Start),
            Some(Button::Select),
            None,
            None,
            None,
            None,
            None,
        ])
    }
}

/// `code` as it is compared: letters match in either case, so Shift never drops a button.
pub fn plain(code: KeyCode) -> KeyCode {
    match code {
        KeyCode::Char(c) => {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(lower), None) => KeyCode::Char(lower),
                _ => code,
            }
        }
        code => code,
    }
}

/// The keys that have a name instead of a character.
const NAMED_KEYS: [(KeyCode, &str); 9] = [
    (KeyCode::Up, "Up"),
    (KeyCode::Down, "Down"),
    (KeyCode::Left, "Left"),
    (KeyCode::Right, "Right"),
    (KeyCode::Enter, "Enter"),
    (KeyCode::Backspace, "Backspace"),
    (KeyCode::Insert, "Insert"),
    (KeyCode::Delete, "Delete"),
    (KeyCode::Char(' '), "Space"),
];

/// The most function keys a keyboard has.
const FUNCTION_KEYS: u8 = 24;

/// Why `code` cannot stand for a control, `None` when it can: ninge has its own use for it, or no
/// name for it.
pub fn refusal(code: KeyCode) -> Option<&'static str> {
    match plain(code) {
        KeyCode::Char('-' | '_' | '=' | '+') => Some("changes the volume"),
        KeyCode::Char('f' | 'v') | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home => {
            Some("is a key of the debugger panels")
        }
        KeyCode::Tab | KeyCode::BackTab => Some("turns the touch cursor on and off"),
        code if key_name(code).is_none() => Some("cannot be used"),
        _ => None,
    }
}

/// What a key is called.
pub fn key_name(code: KeyCode) -> Option<String> {
    match code {
        KeyCode::F(number) if (1..=FUNCTION_KEYS).contains(&number) => Some(format!("F{number}")),
        KeyCode::Char(c) if !c.is_whitespace() && !c.is_control() => {
            // By its capital, as on the key, unless that is read back as another letter.
            let capital = c.to_uppercase().next().unwrap_or(c);
            let same = plain(KeyCode::Char(capital)) == code;
            Some(if same { capital } else { c }.to_string())
        }
        code => NAMED_KEYS
            .iter()
            .find(|(key, _)| *key == code)
            .map(|(_, name)| (*name).to_string()),
    }
}

/// The key called `name`, in either case, if it can stand for a control.
fn key_from_name(name: &str) -> Option<KeyCode> {
    let mut chars = name.chars();
    let one = chars.next().filter(|_| chars.next().is_none());
    let function = || {
        let number = name.strip_prefix(['F', 'f'])?.parse().ok()?;
        Some(KeyCode::F(number))
    };
    let named = || {
        NAMED_KEYS
            .iter()
            .find(|(_, own)| own.eq_ignore_ascii_case(name))
            .map(|(key, _)| *key)
    };
    one.map(KeyCode::Char)
        .or_else(named)
        .or_else(function)
        .map(plain)
        .filter(|key| refusal(*key).is_none())
}

/// The gamepad buttons and their names. The face buttons have their position, since their markings
/// differ from pad to pad.
const PAD_BUTTONS: [(Button, &str); 19] = [
    (Button::East, "East"),
    (Button::South, "South"),
    (Button::North, "North"),
    (Button::West, "West"),
    (Button::C, "C"),
    (Button::Z, "Z"),
    (Button::LeftTrigger, "L1"),
    (Button::RightTrigger, "R1"),
    (Button::LeftTrigger2, "L2"),
    (Button::RightTrigger2, "R2"),
    (Button::LeftThumb, "L3"),
    (Button::RightThumb, "R3"),
    (Button::Start, "Start"),
    (Button::Select, "Select"),
    (Button::Mode, "Mode"),
    (Button::DPadUp, "D-pad up"),
    (Button::DPadDown, "D-pad down"),
    (Button::DPadLeft, "D-pad left"),
    (Button::DPadRight, "D-pad right"),
];

/// What a gamepad button is called, `None` for one that is not known and so cannot be used.
pub fn pad_name(button: Button) -> Option<&'static str> {
    PAD_BUTTONS
        .iter()
        .find(|(own, _)| *own == button)
        .map(|(_, name)| *name)
}

fn pad_from_name(name: &str) -> Option<Button> {
    PAD_BUTTONS
        .iter()
        .find(|(_, own)| own.eq_ignore_ascii_case(name))
        .map(|(button, _)| *button)
}

/// What the file has for a control that nothing stands for.
const NONE: &str = "none";

/// A line of the file.
enum Named {
    Key(Control, Option<KeyCode>),
    Button(Control, Option<Button>),
}

impl Named {
    /// `None` for a line that is not understood.
    fn parse(line: &str) -> Option<Self> {
        // At the first: the key `=` itself cannot be used.
        let (what, input) = line.split_once('=')?;
        let (device, control) = what.trim().split_once('.')?;
        let control = Control::ALL
            .into_iter()
            .find(|own| own.name().eq_ignore_ascii_case(control))?;
        let input = Some(input.trim()).filter(|input| !input.eq_ignore_ascii_case(NONE));
        match (device, input) {
            ("key", None) => Some(Self::Key(control, None)),
            ("pad", None) => Some(Self::Button(control, None)),
            ("key", Some(name)) => Some(Self::Key(control, Some(key_from_name(name)?))),
            ("pad", Some(name)) => Some(Self::Button(control, Some(pad_from_name(name)?))),
            _ => None,
        }
    }
}

/// The keys and the gamepad's buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    /// The keyboard.
    pub keys: Bindings<KeyCode>,
    /// The gamepad.
    pub pad: Bindings<Button>,
}

impl Controls {
    /// Reads the text form. What it does not name stays as it is by default, unless that key or button
    /// is one the text gives to another control; then nothing stands for it. When two lines give the
    /// same one, the later has it.
    pub fn parse(text: &str) -> Self {
        let mut all = Self::default();
        let named: Vec<Named> = text.lines().filter_map(Named::parse).collect();
        // All let go first, so that nothing is swapped with a key that is on its way out.
        for line in &named {
            match *line {
                Named::Key(control, _) => all.keys.set(control, None),
                Named::Button(control, _) => all.pad.set(control, None),
            };
        }
        for line in named {
            match line {
                Named::Key(control, key) => all.keys.set(control, key),
                Named::Button(control, button) => all.pad.set(control, button),
            };
        }
        all
    }

    /// The text form, with every control.
    pub fn to_text(&self) -> String {
        let mut text = "# The keys and gamepad buttons of ninge.\n".to_string();
        let mut line = |device: &str, control: Control, input: Option<String>| {
            let input = input.unwrap_or_else(|| NONE.to_string());
            let control = control.name().to_ascii_lowercase();
            // Writing to a string does not fail.
            let _ = writeln!(text, "{device}.{control} = {input}");
        };
        for control in Control::ALL {
            line("key", control, self.keys.of(control).and_then(key_name));
        }
        for control in Control::ALL {
            let name = self.pad.of(control).and_then(pad_name);
            line("pad", control, name.map(String::from));
        }
        text
    }

    /// Reads the file at `path`; one that is not there changes nothing.
    ///
    /// # Errors
    /// The file is there and cannot be read.
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = read_optional(path)?.unwrap_or_default();
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Writes the file at `path`, and its folder when it is not there.
    ///
    /// # Errors
    /// The folder or the file cannot be written.
    pub fn store(&self, path: &Path) -> io::Result<()> {
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        write_atomic(path, self.to_text().as_bytes())
    }
}

/// Where the file is: `ninge/controls.conf` in the folder the system has for a user's settings, `None`
/// when it names none.
pub fn default_path(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    folders::config(std::env::consts::OS, variable).map(|folder| folder.join("ninge/controls.conf"))
}

#[cfg(test)]
mod tests;
