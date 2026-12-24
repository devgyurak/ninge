// SPDX-License-Identifier: Apache-2.0
//! The start screen: what `ninge` shows without a ROM. One picks a program by dropping its file on the
//! window, by typing its path or from the ones that ran last, sets the save, the sound and the
//! network, and starts it.
//!
//! [`StartScreen`] is plain state: it takes terminal events and says what to do next ([`Next`]), and
//! [`view`] draws it. [`run`] is the loop between the two and the terminal. What it makes is the
//! [`Options`] the command line would have made, so there is one way to start a program.

mod controls;
pub mod dropped;
pub mod edit;
pub mod logo;
pub mod view;

use crate::audio::volume::Volume;
use crate::cli::{MAX_3D_THREADS, Options};
use crate::controls::Controls;
use crate::gamepad::PadEvent;
use crate::remembered::{Recent, Remembered};
use crate::threads::TerminalInput;
use anyhow::anyhow;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use edit::Line;
use ninge_core::cart::SaveType;
use ratatui::Terminal;
use ratatui::backend::Backend;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A row one can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The program's file.
    Rom,
    /// Its save file.
    Save,
    /// Its save chip.
    SaveType,
    /// The input log to write.
    Record,
    /// A program that ran before, the last one first.
    Recent(usize),
    /// How loud it plays.
    Volume,
    /// Whether the network is on.
    Network,
    /// Who answers name queries.
    Dns,
    /// The file of the console's network settings.
    NetworkSettings,
    /// Whether the run pauses without the focus.
    FocusPause,
    /// How many threads draw 3D.
    Threads,
    /// The keys and gamepad buttons, on a page of their own.
    Controls,
    /// The button.
    Start,
}

/// What is at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Nothing one could read.
    Nothing,
    /// A folder.
    Folder,
    /// A file of this many bytes.
    File(u64),
}

/// Looks at `path` on the disk.
pub fn look(path: &Path) -> Found {
    match std::fs::metadata(path) {
        Ok(data) if data.is_dir() => Found::Folder,
        Ok(data) => Found::File(data.len()),
        Err(_) => Found::Nothing,
    }
}

/// A line for the user under the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Something happened.
    Note(String),
    /// Something did not work.
    Error(String),
}

/// What an event leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// The screen goes on.
    Stay,
    /// Leave ninge.
    Quit,
    /// Start the program of [`StartScreen::options`].
    Start,
}

/// The start screen's state.
#[derive(Clone, Debug)]
pub struct StartScreen {
    options: Options,
    recent: Vec<Recent>,
    focus: Field,
    /// The text being typed into the row one is on.
    typing: Option<Line>,
    message: Option<Message>,
    /// What is at the ROM's path and at the save's.
    rom_found: Found,
    save_found: Found,
    /// The user's folder, which `~` stands for.
    home: Option<PathBuf>,
    look: fn(&Path) -> Found,
    /// The recommended count of 3D threads, once it is measured.
    recommended: Option<usize>,
    /// The user's keys and gamepad buttons.
    controls: Controls,
    /// The page they are changed on, while it is open.
    page: Option<controls::Page>,
    /// What was remembered when the options came from the command line. That stays remembered until
    /// the user changes a row here.
    kept: Option<Remembered>,
    /// The rows the user changed.
    changed: Vec<Field>,
}

impl StartScreen {
    /// A screen with what is `remembered`, and with `options` of the command line over it.
    pub fn new(
        options: Options,
        remembered: &Remembered,
        home: Option<PathBuf>,
        look: fn(&Path) -> Found,
    ) -> Self {
        let options = Options {
            volume: Some(options.volume.unwrap_or(remembered.volume)),
            network: remembered.network,
            dns: remembered.dns,
            network_settings: remembered.network_settings.clone(),
            focus_pause: options.focus_pause || remembered.focus_pause,
            threads_3d: options.threads_3d.or(remembered.threads_3d),
            ..options
        };
        let recent = remembered.recent.clone();
        let mut screen = Self {
            options,
            // Enter alone starts the last program again.
            focus: if recent.is_empty() {
                Field::Rom
            } else {
                Field::Recent(0)
            },
            recent,
            typing: None,
            message: None,
            rom_found: Found::Nothing,
            save_found: Found::Nothing,
            home,
            look,
            recommended: None,
            controls: Controls::default(),
            page: None,
            kept: None,
            changed: Vec::new(),
        };
        // A person may have written `~` into the file.
        let full = |path: &PathBuf| match path.to_str() {
            Some(text) => screen.full_path(text),
            None => path.clone(),
        };
        let recent = screen
            .recent
            .iter()
            .map(|recent| Recent {
                rom: full(&recent.rom),
                save: recent.save.as_ref().map(full),
                save_type: recent.save_type,
            })
            .collect();
        let network_settings = screen.options.network_settings.as_ref().map(full);
        screen.recent = recent;
        screen.options.network_settings = network_settings;
        screen
    }

    /// A screen after a run that the command line started with `options` and that ended at `volume`.
    /// It is set as that run was, so that Enter starts it again. None of that is remembered but what
    /// the user changes here: such a run does only what its options say.
    pub fn after(
        options: &Options,
        volume: Volume,
        remembered: &Remembered,
        home: Option<PathBuf>,
        look: fn(&Path) -> Found,
    ) -> Self {
        // Its paths may be relative, and a program that is started here is remembered.
        let full = |path: &PathBuf| std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let mut screen = Self::new(Options::default(), remembered, home, look);
        screen.kept = Some(remembered.clone());
        screen.options = Options {
            rom: options.rom.as_ref().map(full),
            save: options.save.as_ref().map(full),
            network_settings: options.network_settings.as_ref().map(full),
            ..options.clone()
        };
        screen.stand_on_program(volume);
        screen
    }

    /// Shows the screen again after a run it started, which ended at `volume`.
    pub fn back(&mut self, volume: Volume) {
        self.recent = self.remember_started().recent;
        self.message = None;
        let before = self.options.clone();
        self.stand_on_program(volume);
        self.note_changes(&before);
    }

    /// Makes Enter start the program that ran again, at `volume`. No input log is written then unless
    /// one is chosen: the last one exists, and is not written over.
    fn stand_on_program(&mut self, volume: Volume) {
        self.options.volume = Some(volume);
        self.options.record = None;
        self.focus = Field::Start;
        self.look_again();
    }

    /// Shows `message`, if there is one.
    pub fn say(&mut self, message: Option<Message>) {
        self.message = message.or(self.message.take());
    }

    /// The screen with a line for the user.
    #[must_use]
    pub fn with_message(mut self, message: Option<Message>) -> Self {
        self.message = message;
        self
    }

    /// The screen with the user's keys and gamepad buttons.
    #[must_use]
    pub fn with_controls(mut self, controls: Controls) -> Self {
        self.controls = controls;
        self
    }

    /// The keys and gamepad buttons as they are set now.
    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// Whether the next key is one to use from then on.
    pub fn waits_for_key(&self) -> bool {
        self.page
            .as_ref()
            .is_some_and(controls::Page::waits_for_key)
    }

    /// Whether the gamepad matters now: only the page of the controls takes its buttons.
    pub fn wants_pad(&self) -> bool {
        self.page.is_some()
    }

    /// Takes a gamepad event.
    pub fn handle_pad(&mut self, event: PadEvent) {
        if let Some(page) = &mut self.page {
            page.pad(event, &mut self.controls);
        }
    }

    /// Shows `threads` as the recommended count of 3D threads.
    pub fn recommend(&mut self, threads: usize) {
        self.recommended = Some(threads);
    }

    /// What the screen is set to.
    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Shows why the program did not start.
    pub fn refuse(&mut self, why: String) {
        self.message = Some(Message::Error(why));
    }

    /// The rows from the first to the last.
    fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Rom, Field::Save, Field::SaveType, Field::Record];
        fields.extend((0..self.recent.len()).map(Field::Recent));
        fields.extend([
            Field::Volume,
            Field::Network,
            Field::Dns,
            Field::NetworkSettings,
            Field::FocusPause,
            Field::Threads,
            Field::Controls,
            Field::Start,
        ]);
        fields
    }

    /// Takes a terminal event.
    pub fn handle(&mut self, event: &Event) -> Next {
        let before = self.options.clone();
        let next = self.take(event);
        self.note_changes(&before);
        next
    }

    /// Marks the rows that are not as they were `before`. A key that leaves a row as it is changes
    /// nothing.
    fn note_changes(&mut self, before: &Options) {
        let now = &self.options;
        // The save of another program is not the command line's.
        let other = now.rom != before.rom;
        let rows = [
            (Field::Volume, now.volume != before.volume),
            (Field::Network, now.network != before.network),
            (Field::Dns, now.dns != before.dns),
            (
                Field::NetworkSettings,
                now.network_settings != before.network_settings,
            ),
            (Field::FocusPause, now.focus_pause != before.focus_pause),
            (Field::Threads, now.threads_3d != before.threads_3d),
            (Field::Save, other || now.save != before.save),
            (Field::SaveType, other || now.save_type != before.save_type),
        ];
        for (field, changed) in rows {
            if changed && !self.changed.contains(&field) {
                self.changed.push(field);
            }
        }
    }

    fn take(&mut self, event: &Event) -> Next {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Paste(text) => {
                // A dropped file is for the settings.
                self.page = None;
                self.paste(text);
                Next::Stay
            }
            _ => Next::Stay,
        }
    }

    fn key(&mut self, key: &KeyEvent) -> Next {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('c' | 'q')) {
            return Next::Quit;
        }
        if let Some(page) = &mut self.page {
            if !page.key(key, &mut self.controls) {
                self.page = None;
            }
            return Next::Stay;
        }
        if self.typing.is_some() {
            self.type_key(key);
            return Next::Stay;
        }
        match key.code {
            KeyCode::Char('q') => return Next::Quit,
            KeyCode::Up | KeyCode::BackTab => self.step(-1),
            KeyCode::Down | KeyCode::Tab => self.step(1),
            KeyCode::Left => self.change(-1),
            KeyCode::Right => self.change(1),
            KeyCode::Backspace | KeyCode::Delete => self.clear(),
            KeyCode::Enter => return self.press(),
            // Not on the rows that start a program: a space may be part of a path typed too early.
            KeyCode::Char(' ') if !matches!(self.focus, Field::Recent(_) | Field::Start) => {
                return self.press();
            }
            _ => {}
        }
        Next::Stay
    }

    /// Moves to the next row or the one before, around the ends.
    fn step(&mut self, by: isize) {
        let fields = self.fields();
        let at = fields.iter().position(|field| *field == self.focus);
        let next = at.unwrap_or(0).cast_signed() + by;
        self.focus = fields[next.rem_euclid(fields.len().cast_signed()).cast_unsigned()];
        self.message = None;
    }

    /// Enter on the row, or Space on one that starts nothing.
    fn press(&mut self) -> Next {
        self.message = None;
        match self.focus {
            Field::Rom | Field::Save | Field::Record | Field::Dns | Field::NetworkSettings => {
                self.typing = Some(Line::new(&self.text(self.focus)));
            }
            Field::Recent(index) => {
                self.pick(index);
                return self.start();
            }
            Field::Start => return self.start(),
            Field::Network | Field::FocusPause | Field::SaveType => self.change(1),
            Field::Controls => self.page = Some(controls::Page::default()),
            Field::Volume | Field::Threads => {}
        }
        Next::Stay
    }

    fn start(&mut self) -> Next {
        if self.options.rom.is_some() {
            return Next::Start;
        }
        self.focus = Field::Rom;
        self.refuse("no program yet: drop its file on this window, or type its path".to_string());
        Next::Stay
    }

    /// Left or right on the row.
    fn change(&mut self, by: i8) {
        let options = &mut self.options;
        match self.focus {
            Field::Volume => {
                let volume = options.volume.unwrap_or_default();
                options.volume = Some(volume.changed(by * Volume::STEP));
            }
            Field::Network => options.network = !options.network,
            Field::FocusPause => options.focus_pause = !options.focus_pause,
            Field::Threads => {
                // From the recommended count, which is ninge's own choice again when it is reached.
                let Some(threads) = options.threads_3d.or(self.recommended) else {
                    // Not measured yet: there is no count to go up or down from.
                    return;
                };
                let next = threads
                    .saturating_add_signed(by.into())
                    .clamp(1, MAX_3D_THREADS);
                options.threads_3d = (Some(next) != self.recommended).then_some(next);
            }
            Field::SaveType => {
                let types: Vec<Option<SaveType>> = std::iter::once(None)
                    .chain(SaveType::names().map(SaveType::from_name))
                    // Finding it out is what no choice does already.
                    .filter(|kind| *kind != Some(SaveType::Auto))
                    .collect();
                let at = types.iter().position(|kind| *kind == options.save_type);
                let next = at.unwrap_or(0).cast_signed() + isize::from(by);
                options.save_type =
                    types[next.rem_euclid(types.len().cast_signed()).cast_unsigned()];
            }
            _ => {}
        }
    }

    /// Puts the row back to what it is when nothing is chosen.
    fn clear(&mut self) {
        match self.focus {
            Field::SaveType => self.options.save_type = None,
            Field::Threads => self.options.threads_3d = None,
            Field::Controls => {
                self.controls = Controls::default();
                self.message = Some(Message::Note(controls::ALL_DEFAULT.to_string()));
            }
            Field::Recent(index) => {
                self.recent.remove(index);
                self.focus = match self.recent.len() {
                    0 => Field::Rom,
                    len => Field::Recent(index.min(len - 1)),
                };
            }
            field => {
                // An empty text is never refused.
                let _ = self.set_text(field, "");
            }
        }
    }

    /// A key while text is typed: Enter takes it, Esc drops it.
    fn type_key(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Enter => self.take_typed(),
            KeyCode::Esc => {
                self.typing = None;
                self.message = None;
            }
            _ => {
                if let Some(line) = &mut self.typing {
                    line.handle(key);
                }
            }
        }
    }

    fn take_typed(&mut self) {
        let Some(line) = &self.typing else {
            return;
        };
        match self.set_text(self.focus, line.text().trim()) {
            Ok(()) => {
                self.typing = None;
                self.message = None;
            }
            // The text stays, to be put right.
            Err(why) => self.refuse(why),
        }
    }

    /// The text one edits on a row.
    fn text(&self, field: Field) -> String {
        let path = |path: &Option<PathBuf>| {
            path.as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        };
        match field {
            Field::Rom => path(&self.options.rom),
            Field::Save => path(&self.options.save),
            Field::Record => path(&self.options.record),
            Field::NetworkSettings => path(&self.options.network_settings),
            Field::Dns => self
                .options
                .dns
                .map(|dns| dns.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Sets a row from its text; an empty one stands for nothing chosen.
    fn set_text(&mut self, field: Field, text: &str) -> Result<(), String> {
        let path = (!text.is_empty()).then(|| self.full_path(text));
        match field {
            Field::Rom => match path {
                Some(path) => return self.set_rom(path),
                // Without a program, a chosen save waits for the next one.
                None if self.options.rom.is_none() => {}
                None => {
                    // The save was this program's, and the next one must not write to it.
                    self.options.rom = None;
                    self.options.save = None;
                    self.options.save_type = None;
                }
            },
            Field::Save => self.options.save = path,
            Field::Record => self.options.record = path,
            Field::NetworkSettings => self.options.network_settings = path,
            Field::Dns if text.is_empty() => self.options.dns = None,
            Field::Dns => match text.parse() {
                Ok(address) => self.options.dns = Some(address),
                Err(_) => return Err(format!("{text} is no IPv4 address, such as 192.0.2.53")),
            },
            _ => {}
        }
        self.look_again();
        Ok(())
    }

    /// The path `text` means: `~` is the user's folder, and a relative one starts where ninge did.
    fn full_path(&self, text: &str) -> PathBuf {
        let path = match (text.strip_prefix('~'), &self.home) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(text),
        };
        std::path::absolute(&path).unwrap_or(path)
    }

    /// Chooses the program at `path`, if there is one.
    fn set_rom(&mut self, path: PathBuf) -> Result<(), String> {
        match (self.look)(&path) {
            Found::File(_) => {}
            Found::Folder => return Err(format!("{} is a folder", path.display())),
            Found::Nothing => return Err(format!("there is no file {}", path.display())),
        }
        self.choose(path);
        Ok(())
    }

    /// Makes `rom` the program. A save chosen for it on this screen stays, whether that was before the
    /// program or after; else it has the save it ran with before. It never has another program's.
    fn choose(&mut self, rom: PathBuf) {
        let options = &mut self.options;
        if options.rom.as_ref() != Some(&rom) {
            // Without a program, a save can only have been chosen for the one to come.
            let chosen = options.rom.is_none();
            let before = self.recent.iter().find(|recent| recent.rom == rom);
            let save = options.save.take().filter(|_| chosen);
            options.save = save.or_else(|| before.and_then(|recent| recent.save.clone()));
            let save_type = options.save_type.filter(|_| chosen);
            options.save_type = save_type.or_else(|| before.and_then(|recent| recent.save_type));
            options.rom = Some(rom);
        }
        self.look_again();
    }

    /// Chooses a program that ran before.
    fn pick(&mut self, index: usize) {
        if let Some(recent) = self.recent.get(index) {
            self.choose(recent.rom.clone());
        }
    }

    /// Looks at the ROM's and the save's file.
    fn look_again(&mut self) {
        let at = |path: Option<PathBuf>| path.map_or(Found::Nothing, |path| (self.look)(&path));
        self.rom_found = at(self.options.rom.clone());
        self.save_found = at(self.save_path());
    }

    /// The save file a run would use, `None` without a ROM.
    fn save_path(&self) -> Option<PathBuf> {
        let beside = || {
            self.options
                .rom
                .as_deref()
                .map(crate::savefile::default_path)
        };
        self.options.save.clone().or_else(beside)
    }

    /// Takes a paste: files dropped on the window, or text for the row being typed in.
    fn paste(&mut self, text: &str) {
        let look = self.look;
        let mut paths = dropped::paths(text, |path| look(path) != Found::Nothing);
        if let Some(line) = &mut self.typing {
            // A dropped file has its whole path. Anything else is a part of the text.
            let dropped =
                |path: &PathBuf| path.is_absolute() && matches!(look(path), Found::File(_));
            if self.focus == Field::Dns || paths.is_empty() || !paths.iter().all(dropped) {
                line.insert(text.trim());
                return;
            }
        }
        self.typing = None;
        self.message = None;
        if self.focus == Field::Dns && text.trim().parse::<Ipv4Addr>().is_ok() {
            // An address is never refused.
            let _ = self.set_text(Field::Dns, text.trim());
            return;
        }
        // A ROM first: it puts the save back to its own, which a save dropped with it then replaces.
        paths.sort_by_key(|path| !is_rom(path));
        let mut refused = false;
        for path in paths {
            // A save that came with a refused program is not for the one chosen before.
            if !(refused && has_extension(&path, SAVES)) {
                refused |= !self.drop_file(path);
            }
        }
    }

    /// Puts a dropped file where it belongs: a ROM and a save by their names, any other on the row one
    /// is on. Returns whether it was taken.
    fn drop_file(&mut self, path: PathBuf) -> bool {
        let field = match self.focus {
            _ if has_extension(&path, SAVES) => Field::Save,
            _ if is_rom(&path) => Field::Rom,
            field @ (Field::Save | Field::Record | Field::NetworkSettings) => field,
            _ => Field::Rom,
        };
        let text = path.display().to_string();
        let taken = self.set_text(field, &text);
        let ok = taken.is_ok();
        match taken {
            Ok(()) => {
                let what = match field {
                    Field::Rom => "program",
                    Field::Save => "save",
                    Field::Record => "input log",
                    _ => "network settings",
                };
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                // An error of another file of the same drop stays.
                if !matches!(self.message, Some(Message::Error(_))) {
                    self.message = Some(Message::Note(format!("{what}: {name}")));
                }
                // Enter starts it.
                if self.options.rom.is_some() {
                    self.focus = Field::Start;
                }
            }
            Err(why) => self.refuse(why),
        }
        ok
    }

    /// What to remember of the screen, with the programs it still lists.
    pub fn remember(&self) -> Remembered {
        let mut all = Remembered {
            recent: self.recent.clone(),
            ..Remembered::default()
        };
        all.set(&self.options);
        if let Some(kept) = &self.kept {
            let given = |field| !self.changed.contains(&field);
            if given(Field::Volume) {
                all.volume = kept.volume;
            }
            if given(Field::Network) {
                all.network = kept.network;
            }
            if given(Field::Dns) {
                all.dns = kept.dns;
            }
            if given(Field::NetworkSettings) {
                all.network_settings.clone_from(&kept.network_settings);
            }
            if given(Field::FocusPause) {
                all.focus_pause = kept.focus_pause;
            }
            if given(Field::Threads) {
                all.threads_3d = kept.threads_3d;
            }
        }
        all
    }

    /// What to remember once the program is started: it is the first of those that ran.
    pub fn remember_started(&self) -> Remembered {
        let mut all = self.remember();
        let ran = |recent: &&Recent| Some(&recent.rom) == self.options.rom.as_ref();
        let before = self.recent.iter().find(ran);
        all.ran(&self.options);
        if let Some(first) = all.recent.first_mut().filter(|_| self.kept.is_some()) {
            // The command line's save is for its own run. The one chosen here before stays.
            if !self.changed.contains(&Field::Save) {
                first.save = before.and_then(|recent| recent.save.clone());
            }
            if !self.changed.contains(&Field::SaveType) {
                first.save_type = before.and_then(|recent| recent.save_type);
            }
        }
        all
    }
}

/// How a save's file name ends.
const SAVES: &[&str] = &["sav"];

/// Whether `path` ends in one of `extensions`, in either case.
fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .is_some_and(|own| extensions.iter().any(|one| own.eq_ignore_ascii_case(one)))
}

/// Whether `path` is named as a ROM is.
fn is_rom(path: &Path) -> bool {
    has_extension(path, &["nds", "srl"])
}

/// How long the loop waits for the terminal before it looks whether that is still there.
const WAIT: Duration = Duration::from_millis(50);

/// Shows `screen` until the user starts a program that `open` opens, or leaves (`None`). When `open`
/// refuses, the screen says why and goes on. `recommended` is asked for the count of 3D threads until
/// it has one, and `pads` for what the gamepads did, while the page of the controls is open.
///
/// # Errors
/// The terminal is gone, or cannot be read or drawn on.
pub fn run<B: Backend, T: TerminalInput, R, E: std::fmt::Display>(
    screen: &mut StartScreen,
    terminal: &mut Terminal<B>,
    input: &mut T,
    mut recommended: impl FnMut() -> Option<usize>,
    mut pads: impl FnMut() -> Vec<PadEvent>,
    mut open: impl FnMut(&Options) -> Result<R, E>,
) -> anyhow::Result<Option<R>> {
    let mut changed = true;
    let mut all_keys = false;
    loop {
        if screen.recommended.is_none()
            && let Some(threads) = recommended()
        {
            screen.recommend(threads);
            changed = true;
        }
        if screen.wants_pad() {
            for event in pads() {
                screen.handle_pad(event);
                changed = true;
            }
        }
        if std::mem::take(&mut changed) {
            terminal
                .draw(|frame| view::draw(screen, frame))
                .map_err(|error| anyhow!("{error}"))?;
        }
        // Asked first, as in `run_input`: an event reader can hang on a terminal that is gone.
        anyhow::ensure!(!input.gone(WAIT), "the terminal is gone");
        while let Some(event) = input.next_event()? {
            changed = true;
            let next = screen.handle(&event);
            if screen.waits_for_key() != all_keys {
                all_keys = !all_keys;
                input.report_all_keys(all_keys)?;
            }
            match next {
                Next::Stay => {}
                Next::Quit => return Ok(None),
                Next::Start => match open(screen.options()) {
                    Ok(opened) => return Ok(Some(opened)),
                    Err(why) => screen.refuse(why.to_string()),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests;
