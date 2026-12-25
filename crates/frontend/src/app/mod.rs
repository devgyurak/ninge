// SPDX-License-Identifier: Apache-2.0
//! Application state, input mapping, and one frame of output.
//!
//! # Three threads (#218)
//!
//! The frontend runs three threads (AGENTS.md §2 rule 12, plan §4.3), started by [`crate::term`]
//! and written as plain loops in [`crate::threads`]:
//!
//! - **emu** owns the [`App`]. At the start of each frame it applies every queued host event, runs
//!   [`App::step`] (not while paused, see "Focus"), fills a [`Snapshot`] with [`App::fill`] and publishes it through the
//!   [`crate::handoff`] triple buffer, then waits as a [`crate::pacing::Pacer`] says. A pacer that
//!   follows the sound device ([`crate::pacing::AudioPacer`], #47) and one that follows the
//!   machine's frame period ([`crate::pacing::FramePacer`]) drive the same loop; the frame's audio
//!   ([`App::audio`]) goes to a [`crate::audio::sink::AudioSink`].
//! - **render** owns the [`crate::render::Renderer`], the terminal and the graphics writer. It
//!   shows the newest published snapshot. If it is slower than the emu thread, a newer snapshot
//!   replaces one it never took: emulated frames are unchanged and only displayed frames are
//!   skipped.
//! - **input** owns the terminal's event reader and the gamepads, and sends the emu thread
//!   [`crate::threads::HostEvent`]s over a channel.
//!
//! The model and the renderer share nothing but the snapshot.
//!
//! # The debugger (#322, part 5)
//!
//! The debugger's panels are data too: [`crate::debugger`] fills plain view models from
//! `Machine::inspect` on this thread, they ride in the [`Snapshot`], and what a panel owns (which one
//! has the focus, the disassembly's scroll) is [`App::panel`]. [`Action::Break`] stops the run like a
//! pause does ([`App::stopped`]); the emu loop then publishes a snapshot only when an event came in.
//!
//! # Input (#44)
//!
//! Input mapping is a pure function from a terminal event to an [`Action`] ([`map_event`]) and
//! from the keys held to the host [`Input`] ([`Keys`]). The input thread only maps and forwards
//! [`Action`]s; the emu thread applies them, because the keys' frame counts, the cursor and the
//! pen mapping count emu frames or need the layout.
//!
//! # Focus
//!
//! A terminal that loses the focus always lets every key go. With `--focus-pause`
//! ([`App::with_focus_pause`]) the run is also paused while the terminal is not focused
//! ([`App::paused`]): no frame runs and no sound is made, and both go on from where they were
//! when the focus comes back. It is for a terminal that keeps a closed window's program alive
//! for a while (so that the close can be undone), which would otherwise go on sounding with no
//! window to see. It is off unless asked for: a game left running in a window one is not typing
//! in is a use too. It rests on the terminal reporting focus
//! changes; one that does not never pauses, and one that reported the loss and never reports
//! the return leaves the run paused until a signal ends it (the quit keys are keys, and reach
//! only a focused terminal). The machine is not told: its clock chip reads the host's time, so a
//! program sees the time that passed, as after a closed lid. A gamepad is not the terminal's:
//! its buttons are still followed in a pause, and one held when the focus comes back is held.

use crate::audio::volume::Volume;
use crate::clock::local_wall_time;
use crate::controls::{Control, Controls};
use crate::cursor::{self, Cursor};
use crate::debugger::{PanelState, Shown};
use crate::executor::FrameExecutor;
use crate::gamepad::{Pad, PadEvent};
use crate::input::Keys;
use crate::layout::{Areas, TermSize, compute};
use crate::net::{Online, Status};
use crate::pacing::FRAME_TIME;
use crate::pattern::dummy_frame;
use crate::pen::{Pen, Target, Unit};
use crate::record::Recorder;
use crate::render::Snapshot;
use crate::savefile::SaveFile;
use crate::source::Source;
use crate::speed::GameSpeed;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent};
use ninge_core::cart::SaveType;
use ninge_core::{Input, Machine, Screen};
use std::time::Duration;

/// What an input event asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do.
    None,
    /// Leave ninge.
    Quit,
    /// Leave the program for the start screen, once it was asked for twice.
    Leave,
    /// The terminal changed size; the input thread re-queries it and sends the new size, which
    /// the emu thread gives to [`App::resize`].
    Resized,
    /// A key event for the console's keys.
    Key(KeyEvent),
    /// A mouse report: the left button is the touch pen.
    Mouse(MouseEvent),
    /// The terminal lost focus: every key lets go, since a release sent after it would never
    /// arrive, and the run pauses if it was asked to ([`App::with_focus_pause`]).
    FocusLost,
    /// The terminal has the focus again: a paused run goes on.
    FocusGained,
    /// Plays louder by this many percent (negative is softer).
    Volume(i8),
    /// The debugger stops the run: no frame runs until [`Action::Resume`] (the CPU panels, #56, bind it to a key).
    Break,
    /// The debugger lets the run go on.
    Resume,
    /// The debugger gives the focus to its other slot.
    NextPanel,
    /// The debugger shows the next panel in its lower slot (disassembly, 3D commands, wireframe).
    CycleLower,
    /// The debugger scrolls its focused list (the disassembly or the 3D commands) by this many
    /// lines (negative is up).
    Scroll(i32),
    /// The debugger shows the next instruction to run again.
    Recenter,
}

/// Whether `event` is the press of a quit key: Ctrl-C or Ctrl-Q (raw mode delivers them as keys).
/// Neither `q` nor Esc quits: `q` is the L button, and Esc is too easy to hit in a game, so it leaves
/// for the start screen only when it is pressed twice ([`leave_action`]).
fn is_quit(event: &KeyEvent) -> bool {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let letter = |c: char| matches!(event.code, KeyCode::Char(k) if k.eq_ignore_ascii_case(&c));
    event.kind == KeyEventKind::Press && ctrl && (letter('c') || letter('q'))
}

/// Esc (no console key) leaves for the start screen. Only its press counts, so that holding it is not
/// pressing it twice.
fn leave_action(event: &KeyEvent) -> Option<Action> {
    let chord = event
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    let pressed = event.code == KeyCode::Esc && event.kind == KeyEventKind::Press;
    (pressed && !chord).then_some(Action::Leave)
}

/// Lines a PageUp or PageDown scrolls the debugger's list by.
pub const PAGE_LINES: i32 = 8;

/// The debugger's keys (none is a console key): `f` gives the focus to the other slot, `v` shows
/// the next panel in the lower slot, PageUp and PageDown scroll the focused list and Home goes back
/// to the top (the next instruction, or the frame's first command). The page keys repeat when held;
/// the others act on the press only.
fn debugger_action(event: &KeyEvent) -> Option<Action> {
    let letter = |c: char| matches!(event.code, KeyCode::Char(k) if k.eq_ignore_ascii_case(&c));
    // A chord with Control, Alt or Super is the terminal's or the system's, as for the cursor keys.
    let chord = event
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    let held = matches!(event.kind, KeyEventKind::Press | KeyEventKind::Repeat);
    match event.code {
        _ if chord => None,
        KeyCode::PageUp if held => Some(Action::Scroll(-PAGE_LINES)),
        KeyCode::PageDown if held => Some(Action::Scroll(PAGE_LINES)),
        KeyCode::Home if event.kind == KeyEventKind::Press => Some(Action::Recenter),
        _ if letter('f') && event.kind == KeyEventKind::Press => Some(Action::NextPanel),
        _ if letter('v') && event.kind == KeyEventKind::Press => Some(Action::CycleLower),
        _ => None,
    }
}

/// The volume's keys (none is a console key): `-` is softer, `=` or `+` louder. They repeat when held.
fn volume_action(event: &KeyEvent) -> Option<Action> {
    let chord = event
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    if chord || event.kind == KeyEventKind::Release {
        return None;
    }
    match event.code {
        KeyCode::Char('-' | '_') => Some(Action::Volume(-Volume::STEP)),
        KeyCode::Char('=' | '+') => Some(Action::Volume(Volume::STEP)),
        _ => None,
    }
}

/// Maps a terminal event to an [`Action`]: Ctrl-C and Ctrl-Q quit, Esc leaves, the volume's keys and the debugger's keys
/// ([`debugger_action`]) are theirs, a resize and a change of focus have their own actions,
/// and every other key goes to the console's keys.
pub fn map_event(event: &Event) -> Action {
    match event {
        Event::Key(key) if is_quit(key) => Action::Quit,
        Event::Key(key) => debugger_action(key)
            .or_else(|| volume_action(key))
            .or_else(|| leave_action(key))
            .unwrap_or(Action::Key(*key)),
        Event::Mouse(mouse) => Action::Mouse(*mouse),
        Event::Resize(..) => Action::Resized,
        Event::FocusLost => Action::FocusLost,
        Event::FocusGained => Action::FocusGained,
        _ => Action::None,
    }
}

/// Frames at the normal speed the panel shows the volume for after a change: about two seconds.
pub const VOLUME_SHOWN_FRAMES: u32 = 120;

/// How long after an Esc a second one leaves.
pub const LEAVE_ASKED: Duration = Duration::from_secs(3);

/// Fills `dst` with the pixels of a screen as shown: `src` unchanged while its backlight is on,
/// all black while it is off. The core's frame buffers are not dimmed; what an unlit screen looks
/// like is the host's choice (`touch-power.md`, "What the power register does"). `dst`'s buffer is
/// reused.
// TODO(hw-unverified): what an unlit screen shows (`touch-power.md`, "Unverified").
pub fn show_pixels(dst: &mut Vec<u32>, src: &[u32], backlight: bool) {
    dst.clear();
    if backlight {
        dst.extend_from_slice(src);
    } else {
        dst.resize(src.len(), 0);
    }
}

/// Frontend state: everything the emulation side owns, with no terminal in it.
pub struct App {
    size: TermSize,
    areas: Option<Areas>,
    frame_no: u64,
    /// See [`App::frame_cycles`].
    frame_cycles: Option<u64>,
    source: Source,
    save: Option<SaveFile>,
    /// The input log being written (`--record`).
    recorder: Option<Recorder>,
    /// What is behind the machine's virtual access point; `None` while the network is off.
    network: Option<Online>,
    quit: bool,
    /// Whether it ends for the start screen.
    to_start: bool,
    /// How much longer another Esc leaves for it.
    leave_asked: Duration,
    /// Whether the terminal has the focus, as it last reported; true until it says otherwise.
    focused: bool,
    /// Whether the run pauses while the terminal is not focused (`--focus-pause`).
    focus_pause: bool,
    /// The host's wall-clock time, read once a frame for the machine's clock chip.
    clock: fn() -> u32,
    /// The keys held, from which each frame's input is built.
    keys: Keys,
    /// The keyboard's virtual cursor.
    cursor: Cursor,
    /// The gamepads' buttons.
    pad: Pad,
    /// Whether the gamepad library started; the panel says so when it did not.
    pad_available: bool,
    /// How many pads are plugged in, as the library last said.
    pads_connected: u32,
    /// Where the mouse holds the touch pen.
    pen: Pen,
    /// What a mouse report's column and row count.
    mouse_unit: Unit,
    /// What the debugger panels own: which has the focus and how far the disassembly is scrolled.
    panel: PanelState,
    /// Whether the debugger has stopped the run (the break state).
    broken: bool,
    /// Draws the 3D frame's scanlines (`--3d-threads`); not machine state.
    executor: FrameExecutor,
    /// How loud the run plays.
    volume: Volume,
    /// Frames the panel still shows the volume for.
    volume_shown: u32,
    /// How fast the machine runs.
    speed: GameSpeed,
    /// The speed fast forward goes to: the last that was not the normal one.
    fast: GameSpeed,
}

impl App {
    /// A new app for a terminal of `size`.
    pub fn new(size: TermSize) -> Self {
        Self {
            size,
            areas: compute(size),
            frame_no: 0,
            frame_cycles: None,
            source: Source::Pattern,
            save: None,
            recorder: None,
            network: None,
            quit: false,
            to_start: false,
            leave_asked: Duration::ZERO,
            focused: true,
            focus_pause: false,
            clock: local_wall_time,
            keys: Keys::new(false),
            cursor: Cursor::new(false),
            pad: Pad::new(),
            pad_available: true,
            pads_connected: 0,
            pen: Pen::new(),
            mouse_unit: Unit::Cells,
            panel: PanelState::default(),
            broken: false,
            executor: FrameExecutor::sequential(),
            volume: Volume::FULL,
            volume_shown: 0,
            speed: GameSpeed::NORMAL,
            fast: GameSpeed::DOUBLE,
        }
    }

    /// Tells the app whether the gamepad library started and how many pads are plugged in.
    #[must_use]
    pub fn with_gamepads(mut self, available: bool, connected: u32) -> Self {
        self.pad_available = available;
        self.pads_connected = connected;
        self
    }

    /// Records how many pads are plugged in now, for the panel.
    pub fn set_pads_connected(&mut self, connected: u32) {
        self.pads_connected = connected;
    }

    /// Takes a gamepad event.
    pub fn apply_pad(&mut self, event: PadEvent) {
        let pressed = self.pad.handle(event);
        // The keyboard toggles its lid itself.
        if pressed == Some(Control::Lid) {
            self.keys.toggle_lid();
        }
        self.change_speed(pressed);
    }

    /// Changes the speed if `pressed` is one of its controls.
    fn change_speed(&mut self, pressed: Option<Control>) {
        self.speed = match pressed {
            Some(Control::Slower) => self.speed.slower(),
            Some(Control::Faster) => self.speed.faster(),
            Some(Control::FastForward) if self.speed == GameSpeed::NORMAL => self.fast,
            Some(Control::FastForward) => GameSpeed::NORMAL,
            _ => return,
        };
        if self.speed != GameSpeed::NORMAL {
            self.fast = self.speed;
        }
    }

    /// How fast the machine is to run.
    pub fn speed(&self) -> GameSpeed {
        self.speed
    }

    /// Takes the user's own keys and gamepad buttons instead of the default ones.
    #[must_use]
    pub fn with_controls(mut self, controls: Controls) -> Self {
        self.keys = self.keys.with_bindings(controls.keys);
        self.pad = self.pad.with_bindings(controls.pad);
        self
    }

    /// Tells the app whether to pause the run while the terminal is not focused; it does not
    /// unless told to.
    #[must_use]
    pub fn with_focus_pause(mut self, pause: bool) -> Self {
        self.focus_pause = pause;
        self
    }

    /// Draws the machine's 3D scanlines with `executor`; the sequential one unless told to.
    #[must_use]
    pub fn with_executor(mut self, executor: FrameExecutor) -> Self {
        self.executor = executor;
        self
    }

    /// Plays at `volume`; the machine's own loudness unless told otherwise.
    #[must_use]
    pub fn with_volume(mut self, volume: Volume) -> Self {
        self.volume = volume;
        self
    }

    /// How loud the run plays.
    pub fn volume(&self) -> Volume {
        self.volume
    }

    /// Tells the app whether mouse reports count cells or pixels (SGR-Pixels is on).
    #[must_use]
    pub fn with_mouse_unit(mut self, unit: Unit) -> Self {
        self.mouse_unit = unit;
        self
    }

    /// Tells the app whether the terminal reports key release (the kitty keyboard protocol is on);
    /// without it a press holds its key for [`crate::input::FALLBACK_HOLD_FRAMES`] frames. Resets
    /// the keys.
    #[must_use]
    pub fn with_key_release(mut self, reported: bool) -> Self {
        self.keys = Keys::new(reported).with_bindings(self.keys.bindings());
        self.cursor = Cursor::new(reported);
        self
    }

    /// Reads the host's time from `clock` instead of the system clock, so a test controls it.
    #[must_use]
    pub fn with_clock(mut self, clock: fn() -> u32) -> Self {
        self.clock = clock;
        self
    }

    /// Takes frames from `source` instead of the dummy pattern.
    #[must_use]
    pub fn with_source(mut self, source: Source) -> Self {
        self.source = source;
        self
    }

    /// Writes the machine's save memory to `save` as it changes, and at exit ([`App::finish`]).
    #[must_use]
    pub fn with_save(mut self, save: Option<SaveFile>) -> Self {
        self.save = save;
        self
    }

    /// Writes the input of every frame [`App::step`] runs to `recorder`.
    #[must_use]
    pub fn with_recorder(mut self, recorder: Option<Recorder>) -> Self {
        self.recorder = recorder;
        self
    }

    /// Connects the machine's virtual access point to `network`. The machine's own access point is
    /// turned on where the machine is made ([`crate::source::open_network`]): it belongs to the
    /// machine's state.
    #[must_use]
    pub fn with_network(mut self, network: Option<Online>) -> Self {
        self.network = network;
        self
    }

    /// A line for the user once the program ends: how much was recorded, or why recording
    /// stopped; `None` when nothing was being recorded.
    pub fn recording_note(&self) -> Option<String> {
        self.recorder.as_ref().map(Recorder::note)
    }

    /// Writes any save memory and network settings their files do not hold yet; both are tried, and
    /// the first failure is returned. Called when the main loop ends, and
    /// when a pause begins: no frame runs in a pause, so the usual write a quiet second after a
    /// save would wait for the focus to come back.
    pub fn finish(&mut self) -> std::io::Result<()> {
        let Source::Machine(machine) = &self.source else {
            return Ok(());
        };
        let saved = self.save.as_mut().map_or(Ok(()), |s| s.finish(machine));
        let settings = self.network.as_mut().and_then(|n| n.settings.as_mut());
        saved.and(settings.map_or(Ok(()), |s| s.finish(machine)))
    }

    /// A line for the user once the program ends: the save chip and its file, `None` without one.
    pub fn save_note(&self) -> Option<String> {
        match (&self.save, &self.source) {
            (Some(save), Source::Machine(machine)) if machine.save_type() != SaveType::None => {
                Some(save.describe(machine))
            }
            _ => None,
        }
    }

    /// The machine behind the screens, `None` while the dummy pattern is shown.
    pub fn machine(&self) -> Option<&Machine> {
        match &self.source {
            Source::Machine(machine) => Some(machine),
            Source::Pattern => None,
        }
    }

    /// Records that the terminal is now `size`; the next frame places the images anew.
    pub fn resize(&mut self, size: TermSize) {
        self.size = size;
        self.areas = compute(size);
        // The bottom screen moved under the pen.
        self.pen.lift();
    }

    /// Applies an [`Action`]; `Resized` is handled by the caller through [`App::resize`].
    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Quit => {
                self.quit = true;
                self.to_start = false;
            }
            Action::Leave if self.leave_asked > Duration::ZERO => {
                self.quit = true;
                self.to_start = true;
            }
            Action::Leave => self.leave_asked = LEAVE_ASKED,
            Action::Key(key) => {
                let pressed = self.keys.handle(&key);
                self.change_speed(pressed);
                self.cursor.handle(&key);
            }
            Action::Mouse(mouse) => {
                let bottom = self.areas.map(|areas| areas.bottom);
                match bottom {
                    Some(bottom) => self.pen.handle(
                        &mouse,
                        &Target {
                            unit: self.mouse_unit,
                            bottom,
                            cell: (self.size.cell_w, self.size.cell_h),
                        },
                    ),
                    None => self.pen.lift(),
                }
            }
            Action::FocusLost => {
                self.keys.release_all();
                self.cursor.release_all();
                self.pad.release_all();
                self.pen.lift();
                self.focused = false;
            }
            Action::FocusGained => self.focused = true,
            Action::Volume(percent) => {
                self.volume = self.volume.changed(percent);
                self.volume_shown = VOLUME_SHOWN_FRAMES * self.speed.percent() / 100;
            }
            Action::Break => self.broken = true,
            Action::Resume => self.broken = false,
            Action::NextPanel => self.panel.next_panel(),
            Action::CycleLower => self.panel.cycle_lower(),
            Action::Scroll(rows) => {
                // Held in range before the scroll too: the log can have shrunk since the last
                // scroll, and a scroll from a stale value would not move the list.
                let total = self
                    .machine()
                    .map_or(0, |machine| crate::debugger::gx_total(&machine.inspect()));
                self.panel.clamp_gx(total);
                self.panel.scroll_by(rows);
                self.panel.clamp_gx(total);
            }
            Action::Recenter => self.panel.recenter(),
            Action::None | Action::Resized => {}
        }
    }

    /// Whether the user asked to quit.
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Whether the run ends for the start screen, and not to leave ninge.
    pub fn to_start_screen(&self) -> bool {
        self.to_start
    }

    /// Whether the run is paused: it was asked to pause without the focus
    /// ([`App::with_focus_pause`]), and the terminal reported that it lost the focus and has not
    /// reported getting it back. The emu loop runs no frame while this holds.
    pub fn paused(&self) -> bool {
        self.focus_pause && !self.focused
    }

    /// Whether the debugger has stopped the run: the break state. Like a pause it runs no frame,
    /// and the emu loop publishes a snapshot only when an event changed what the panels show.
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// Whether the emu loop runs no frame: paused without the focus, or stopped by the debugger.
    pub fn stopped(&self) -> bool {
        self.paused() || self.broken
    }

    /// What the debugger panels own.
    pub fn panel(&self) -> PanelState {
        self.panel
    }

    /// The current layout, `None` when the terminal is too small.
    pub fn areas(&self) -> Option<Areas> {
        self.areas
    }

    /// Lets `time` pass in which no frame runs, as the app is stopped. Returns whether that changed
    /// what the panel shows.
    pub fn wait(&mut self, time: Duration) -> bool {
        let asked = self.leave_asked > Duration::ZERO;
        self.leave_asked = self.leave_asked.saturating_sub(time);
        asked && self.leave_asked.is_zero()
    }

    /// Runs one frame: with a machine, one of its frames, even when the terminal is too small to
    /// show it; then the held keys age by a frame and the frame counter advances.
    pub fn step(&mut self) {
        self.frame_cycles = None;
        if let Source::Machine(machine) = &mut self.source {
            // The keys held make the buttons, the microphone and the lid; the host's local time
            // feeds the clock chip (`rtc.md`).
            let input: Input = self
                .keys
                .input()
                .with_buttons(self.keys.buttons() | self.pad.buttons())
                .with_mic(self.keys.mic() || self.pad.mic())
                // The mouse's pen wins while its button is down; else the cursor's.
                .with_touch(self.pen.touch().or(self.cursor.touch()))
                .with_wall_time((self.clock)());
            // What the program sent in the last frame goes out, and what came back arrives before
            // this one: between frames, so a replay can put it in at the same place.
            let arrived = self
                .network
                .as_mut()
                .map(|online| online.network.exchange(machine.network_frames()))
                .unwrap_or_default();
            for frame in &arrived {
                machine.receive_network_frame(frame);
            }
            let began = machine.inspect().scheduler().now();
            machine.run_frame_with(input, &self.executor);
            // A machine that is shut down, or has no program, lets no time pass.
            let took = machine.inspect().scheduler().now().saturating_sub(began);
            self.frame_cycles = (took > 0).then_some(took);
            // The very input and frames the frame ran with, so a replay of the log is this run.
            if let Some(recorder) = &mut self.recorder {
                recorder.record(&input, &arrived);
            }
            if let Some(save) = &mut self.save {
                save.after_frame(machine);
            }
            if let Some(settings) = self.network.as_mut().and_then(|n| n.settings.as_mut()) {
                settings.after_frame(machine);
            }
            // The program shut the console down: end the run the way a quit does, so `finish`
            // writes the save as usual. The frontend only reads what the machine reports
            // (`touch-power.md`, "What the power register does").
            self.quit |= machine.is_shut_down();
        }
        self.keys.end_frame();
        self.cursor.end_frame();
        self.volume_shown = self.volume_shown.saturating_sub(1);
        self.leave_asked = self
            .leave_asked
            .saturating_sub(self.speed.lasts(FRAME_TIME));
        self.frame_no += 1;
    }

    /// The master cycles the frame [`App::step`] just ran took, or `None` when no machine time
    /// passed.
    pub fn frame_cycles(&self) -> Option<u64> {
        self.frame_cycles
    }

    /// The audio of the frame [`App::step`] just ran: interleaved stereo `i16` at the machine's
    /// output rate, empty without a ROM (the dummy pattern makes no sound) and before the first
    /// frame.
    pub fn audio(&self) -> &[i16] {
        match &self.source {
            Source::Machine(machine) => machine.audio(),
            Source::Pattern => &[],
        }
    }

    /// Fills `snapshot` with what the renderer needs for the frame [`App::step`] just ran. The
    /// pixels are filled only while the screens have somewhere to go, and `snapshot`'s buffers are
    /// reused.
    pub fn fill(&self, snapshot: &mut Snapshot) {
        snapshot.areas = self.areas;
        snapshot.px_known = self.size.px_known;
        snapshot.key_release_reported = self.keys.release_reported();
        snapshot.cursor = self.cursor.active().then(|| self.cursor.position());
        snapshot.pad_available = self.pad_available;
        snapshot.pads_connected = self.pads_connected;
        snapshot.paused = self.paused();
        snapshot.network = self.network_status();
        snapshot.threads_3d = self.executor.threads();
        snapshot.game_speed = self.speed;
        snapshot.leave_asked = self.leave_asked > Duration::ZERO;
        snapshot.volume = (self.volume_shown > 0).then_some(self.volume);
        let shown = Shown::of(self.areas.is_some(), self.panel);
        snapshot
            .debug
            .fill(self.machine(), self.panel, self.broken, shown);
        if self.areas.is_some() {
            self.fill_screens(snapshot);
        } else {
            snapshot.top.clear();
            snapshot.bottom.clear();
        }
    }

    /// What the panel says about the network, `None` while it is off.
    fn network_status(&self) -> Option<Status> {
        let (connections, ports) = self.network.as_ref()?.network.open();
        Some(Status {
            station: self.machine()?.station()?,
            open: connections + ports,
        })
    }

    /// The pixels of both screens for the frame just run.
    fn fill_screens(&self, snapshot: &mut Snapshot) {
        match &self.source {
            Source::Machine(machine) => {
                show_pixels(
                    &mut snapshot.top,
                    machine.frame(Screen::Top),
                    machine.backlight(Screen::Top),
                );
                show_pixels(
                    &mut snapshot.bottom,
                    machine.frame(Screen::Bottom),
                    machine.backlight(Screen::Bottom),
                );
            }
            Source::Pattern => {
                // `frame_no` already counts the frame just run; the pattern starts at phase 0.
                let phase = self.frame_no.saturating_sub(1);
                snapshot.top = dummy_frame(phase, 0);
                snapshot.bottom = dummy_frame(phase, 1);
            }
        }
        if self.cursor.active() {
            cursor::overlay(&mut snapshot.bottom, self.cursor.position());
        }
    }
}

#[cfg(test)]
mod tests;
