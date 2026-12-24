// SPDX-License-Identifier: Apache-2.0
//! The bodies of the three threads (#218): emu, render and input.
//!
//! Each loop is a plain function over what it drives: a channel of [`HostEvent`]s, a
//! [`Handoff`] of [`Snapshot`]s, a [`Pacer`], a clock and a sleep, a terminal backend and a
//! writer, a [`TerminalInput`]. A test runs one without spawning a thread, with a pre-filled
//! channel, a no-op sleep, a `TestBackend`, a `Vec<u8>` and a scripted terminal. [`crate::term`]
//! keeps only the OS wiring: the real terminal, the real pads, and spawning.
//!
//! The emu thread owns the model ([`App`]); the render thread owns the [`Renderer`] and the
//! terminal; the input thread owns the event reader and the pads. Input hands the emu thread
//! [`Action`]s, not a built `Input`: the keys' frame counts, the cursor and the pen mapping all
//! count emu frames or need the layout, so they stay on the emu thread and the mapping is
//! unchanged.

use crate::app::{Action, App, map_event};
use crate::audio::sink::AudioSink;
use crate::gamepad::PadEvent;
use crate::handoff::Handoff;
use crate::layout::TermSize;
use crate::pacing::{FRAME_TIME, Pacer, machine_time};
use crate::render::{Renderer, Snapshot};
use crate::speed::{Meter, Reached};
use crate::transfer::ShmSink;
use anyhow::Context as _;
use crossterm::event::Event;
use ratatui::Terminal;
use ratatui::backend::Backend;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// How long the render thread waits for a frame before it looks at the stop flag again. A stop
/// wakes it at once ([`Handoff::wake`]); this only bounds a wake that was missed.
pub const RENDER_WAIT: Duration = Duration::from_millis(50);

/// How long the input thread waits for a terminal event before it polls the pads and looks at the
/// stop flag again: it bounds how fast the thread sees a stop, and how late a pad event is seen.
pub const INPUT_POLL: Duration = Duration::from_millis(4);

/// How long the run waits for the input thread once the other two have ended. A stop reaches it
/// within [`INPUT_POLL`]; one that takes this much longer is taken to be stuck in the terminal's
/// event reader and is left behind ([`finishes_within`]).
pub const INPUT_GRACE: Duration = Duration::from_millis(250);

/// How often [`finishes_within`] asks again.
pub const JOIN_POLL: Duration = Duration::from_millis(1);

/// How long the emu thread waits between two looks at its events while the run is paused: a
/// frame's time, so the focus coming back is acted on as fast as a key is.
pub const PAUSED_POLL: Duration = FRAME_TIME;

/// What the input thread tells the emu thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostEvent {
    /// A mapped terminal event. Never [`Action::Resized`] or [`Action::None`]: a resize carries
    /// its new size, and nothing is not worth a message.
    Action(Action),
    /// The terminal changed size.
    Resize(TermSize),
    /// A gamepad event.
    Pad(PadEvent),
    /// How many pads are plugged in now.
    PadsConnected(u32),
}

/// Sets the stop flag and wakes the render thread when dropped, so a thread that returns, fails or
/// panics stops the other two.
pub struct StopGuard<'a> {
    stop: &'a AtomicBool,
    handoff: &'a Handoff<Snapshot>,
}

impl<'a> StopGuard<'a> {
    /// A guard that stops the run through `stop` and wakes the reader of `handoff`.
    pub fn new(stop: &'a AtomicBool, handoff: &'a Handoff<Snapshot>) -> Self {
        Self { stop, handoff }
    }
}

impl Drop for StopGuard<'_> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.handoff.wake();
    }
}

/// Applies a host event to the model.
pub fn apply_host_event(app: &mut App, event: HostEvent) {
    match event {
        HostEvent::Action(action) => app.apply(action),
        HostEvent::Resize(size) => app.resize(size),
        HostEvent::Pad(pad) => app.apply_pad(pad),
        HostEvent::PadsConnected(connected) => app.set_pads_connected(connected),
    }
}

/// What paces the emu loop and takes its audio: the [`Pacer`] says when the next frame starts and
/// whether audio is still fed, the [`AudioSink`] takes each frame's audio.
pub struct Pace<'a, P, S> {
    /// When the next frame starts.
    pub pacer: &'a mut P,
    /// Where the frame's audio goes.
    pub sink: &'a mut S,
}

/// The shortest time between two pictures while the machine runs faster than normal: every second
/// frame at twice the speed, every third at four times.
const FAST_PICTURES: Duration = Duration::from_millis(10);

/// Runs frames until the user quits, the program shuts the console down, or `stop` is set.
///
/// At the start of each frame it applies every event queued since the last one, so input is never
/// dropped and never starves a frame. It then runs the frame, hands the frame's audio to `sink`
/// while its pacer still feeds audio and there is any (none without a ROM), publishes a snapshot,
/// and waits as `pacer` says. `sleep` is called once a turn; `now` is the pacer's clock.
///
/// While the app is stopped ([`App::stopped`]: the terminal is not focused, or the debugger has broken
/// the run) a turn runs no frame
/// and pushes no audio, so the device plays out what it has and falls silent. It publishes a
/// snapshot only when an event came in (the pause itself, a resize) or the panel's question about
/// leaving is over, and waits [`PAUSED_POLL`]
/// whatever the pacer says: the last frame's time is long over, so it would ask for the next one at
/// once. A paused turn is not a frame, so the pacer and the sink are not told one started: to a
/// pacer the whole pause is one long gap between two frames, which never alone makes it give a
/// device up. The turn the pause begins writes the save file if anything is pending
/// ([`App::finish`]), since no frame will come to do it and the terminal may end the program
/// before the focus is back. The first turn after the pause tells the sink
/// ([`AudioSink::resumed`]).
///
/// The machine runs at [`App::speed`]. Above the normal speed frames come faster than a terminal can
/// show them, so only every so many are published ([`FAST_PICTURES`]).
///
/// A [`Meter`] measures the frames, and each snapshot carries its report.
pub fn run_emu<P: Pacer, S: AudioSink>(
    app: &mut App,
    events: &Receiver<HostEvent>,
    handoff: &Handoff<Snapshot>,
    pace: &mut Pace<'_, P, S>,
    stop: &AtomicBool,
    now: impl Fn() -> Instant,
    mut sleep: impl FnMut(Duration),
) {
    let mut was_stopped = false;
    let mut meter = Meter::default();
    let mut reached = Reached::new(app.speed());
    // The machine's time in the last frame, and the host's for it.
    let mut last_frame = (Duration::ZERO, Duration::ZERO);
    // When the last frame that was published started.
    let mut published = None;
    let fill = |app: &App, meter: &Meter, snapshot: &mut Snapshot| {
        app.fill(snapshot);
        snapshot.speed = meter.report();
    };
    loop {
        let mut began = now();
        if !app.stopped() {
            pace.pacer.frame_started(began);
            pace.sink.frame_started();
        }
        // A closed channel (the input thread is gone) ends nothing by itself: its guard has set
        // `stop`.
        let mut changed = false;
        while let Ok(event) = events.try_recv() {
            apply_host_event(app, event);
            changed = true;
        }
        if app.should_quit() || stop.load(Ordering::SeqCst) {
            break;
        }
        if app.stopped() {
            if !was_stopped {
                // A failed write is not lost: the memory stays pending, and the flush at the
                // end of the run tries again and reports it.
                let _ = app.finish();
                meter.paused();
                reached.paused();
            }
            changed |= app.wait(PAUSED_POLL);
            if changed {
                handoff.publish(|snapshot| fill(app, &meter, snapshot));
            }
            was_stopped = true;
            sleep(PAUSED_POLL);
            continue;
        }
        if std::mem::take(&mut was_stopped) {
            // Fills the ring again, before the pacer looks at how full it is.
            pace.sink.resumed();
            // This turn began paused, so its start was not announced above.
            began = now();
            pace.pacer.frame_started(began);
            pace.sink.frame_started();
        }
        meter.frame_started(began);
        let speed = app.speed();
        pace.pacer.set_speed(speed);
        reached.frame_started(began, last_frame.0, last_frame.1, speed);
        pace.sink.set_speed(speed, reached.limited_to());
        app.step();
        if let Some(cycles) = app.frame_cycles() {
            pace.pacer.frame_ran(cycles);
        }
        if pace.pacer.feeds_audio() && !app.audio().is_empty() {
            pace.sink.set_volume(app.volume());
            pace.sink.push(app.audio());
        }
        let recent = |shown: Instant| began.saturating_duration_since(shown) < FAST_PICTURES;
        if speed.percent() <= 100 || !published.is_some_and(recent) {
            published = Some(began);
            handoff.publish(|snapshot| fill(app, &meter, snapshot));
        }
        let made = now();
        if let Some(cycles) = app.frame_cycles() {
            let missed = pace.pacer.feeds_audio().then(|| pace.sink.missed());
            let took = made.saturating_duration_since(began);
            last_frame = (machine_time(cycles), took);
            meter.frame_ran(machine_time(cycles), took, missed);
        }
        sleep(pace.pacer.remaining(made));
    }
}

/// The whole emu thread: the frame loop, then the save. The save is written however the loop
/// ended, even when render or input failed, so a game's save is not lost.
pub fn run_emu_and_save<P: Pacer, S: AudioSink>(
    app: &mut App,
    events: &Receiver<HostEvent>,
    handoff: &Handoff<Snapshot>,
    pace: &mut Pace<'_, P, S>,
    stop: &AtomicBool,
    now: impl Fn() -> Instant,
    sleep: impl FnMut(Duration),
) -> anyhow::Result<()> {
    run_emu(app, events, handoff, pace, stop, now, sleep);
    app.finish()
        .context("writing the save file or the network settings")
}

/// Shows frames from `handoff` until `stop` is set, then shows one more if a frame is still
/// waiting, so the last frame the emu thread published is on screen. A frame the render side was
/// too slow for is skipped, not waited for. Flushes the graphics at the end.
pub fn run_render<S: ShmSink, B: Backend, W: Write>(
    renderer: &mut Renderer<S>,
    terminal: &mut Terminal<B>,
    gfx: &mut W,
    handoff: &Handoff<Snapshot>,
    stop: &AtomicBool,
) -> anyhow::Result<()> {
    let mut show = |wait: Duration| {
        handoff
            .take(wait, |snapshot| renderer.present(snapshot, terminal, gfx))
            .transpose()
    };
    while !stop.load(Ordering::SeqCst) {
        show(RENDER_WAIT)?;
    }
    // The emu thread publishes before it stops, so anything it published is already waiting.
    show(Duration::ZERO)?;
    gfx.flush()?;
    Ok(())
}

/// The terminal as the input loop reads it. [`crate::term`] has the real one; a test scripts one.
pub trait TerminalInput {
    /// Waits up to `wait` for the terminal to have something to read, and says whether the
    /// terminal is gone: its window closed, or the connection to it dropped.
    fn gone(&mut self, wait: Duration) -> bool;

    /// The next event that is already waiting, `None` when there is none. Never waits.
    fn next_event(&mut self) -> io::Result<Option<Event>>;

    /// Has the terminal report every key as it does during a run, or as text again. The start screen
    /// asks for it while it waits for the key to use: the same key can be another character in the two.
    ///
    /// # Errors
    /// The terminal cannot be written to.
    fn report_all_keys(&mut self, _on: bool) -> io::Result<()> {
        Ok(())
    }

    /// The terminal's size now.
    fn size(&self) -> io::Result<TermSize>;
}

/// Reads terminal events and the pads and sends them to the emu thread until `stop` is set or
/// the emu thread has gone. `pads` returns the pad events since it was last asked and how many
/// pads are plugged in now; `connected` is that count at the start.
///
/// Each turn first asks whether the terminal is gone, and ends with an error if it is, before
/// any event is read: an event reader given a terminal that hung up can read "nothing" from it
/// for ever and never return, so a run whose terminal went away without a signal would stay
/// behind, busy. The same call is the loop's wait ([`INPUT_POLL`]): it bounds how fast the thread
/// sees `stop` and how late a pad event is seen. Every event already waiting is then forwarded,
/// so a burst is not spread over several waits; a stop ends a burst too.
pub fn run_input<T: TerminalInput>(
    terminal: &mut T,
    mut pads: impl FnMut() -> (Vec<PadEvent>, u32),
    connected: u32,
    tx: &Sender<HostEvent>,
    stop: &AtomicBool,
) -> anyhow::Result<()> {
    let mut connected = connected;
    while !stop.load(Ordering::SeqCst) {
        anyhow::ensure!(!terminal.gone(INPUT_POLL), "the terminal is gone");
        while let Some(event) = terminal.next_event()? {
            if stop.load(Ordering::SeqCst) || !forward_event(&event, || terminal.size(), tx)? {
                return Ok(());
            }
        }
        let (events, now_connected) = pads();
        if !forward_pads(events, now_connected, &mut connected, tx) {
            break;
        }
    }
    Ok(())
}

/// Whether `done` turns true within `limit`, asked again every [`JOIN_POLL`]. The run uses it to
/// wait for the input thread without depending on it: a thread stuck in the terminal's event
/// reader never ends, and the process is about to exit anyway.
pub fn finishes_within(
    done: impl Fn() -> bool,
    limit: Duration,
    now: impl Fn() -> Instant,
    mut sleep: impl FnMut(Duration),
) -> bool {
    let deadline = now() + limit;
    while !done() {
        if now() >= deadline {
            return false;
        }
        sleep(JOIN_POLL);
    }
    true
}

/// Sends the emu thread what a terminal `event` means: a resize with the size `query_size` reads
/// now, everything else as the [`Action`] it maps to. `false` once the emu thread has gone.
pub fn forward_event(
    event: &Event,
    query_size: impl FnOnce() -> io::Result<TermSize>,
    tx: &Sender<HostEvent>,
) -> anyhow::Result<bool> {
    let host = match map_event(event) {
        Action::None => return Ok(true),
        Action::Resized => HostEvent::Resize(query_size()?),
        action => HostEvent::Action(action),
    };
    Ok(tx.send(host).is_ok())
}

/// Sends the emu thread the pad `events` and, when `connected` differs from `last`, the new count.
/// `false` once the emu thread has gone.
pub fn forward_pads(
    events: impl IntoIterator<Item = PadEvent>,
    connected: u32,
    last: &mut u32,
    tx: &Sender<HostEvent>,
) -> bool {
    let counted = (connected != *last).then_some(HostEvent::PadsConnected(connected));
    *last = connected;
    events
        .into_iter()
        .map(HostEvent::Pad)
        .chain(counted)
        .all(|event| tx.send(event).is_ok())
}

#[cfg(test)]
mod tests;
