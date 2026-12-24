// SPDX-License-Identifier: Apache-2.0
//! The `ninge` binary.

use ninge::cli::Options;
use ninge::controls::{self, Controls};
use ninge::executor::FrameExecutor;
use ninge::executor::recommend::Measuring;
use ninge::gamepad::Gamepads;
use ninge::remembered::{Remembered, default_path};
use ninge::source::{Opened, StartError, open};
use ninge::start::{Message, StartScreen, look};
use ninge::term::{Ended, Run};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ninge: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

/// Runs the ROM of the command line, or shows the start screen when there is none or the user leaves
/// the ROM for it.
fn start() -> Result<(), StartError> {
    let options = ninge::cli::parse_args(std::env::args_os().skip(1)).map_err(StartError::Usage)?;
    if options.rom.is_none() {
        return from_start_screen(options, None, None);
    }
    // Read and checked before the terminal changes mode, so a refusal prints on the normal screen.
    let opened = open(&options)?;
    let controls = match controls_file().as_deref().map(Controls::load) {
        Some(Ok(controls)) => controls,
        Some(Err(why)) => {
            eprintln!("ninge: the keys are the default ones, as yours could not be read: {why}");
            Controls::default()
        }
        None => Controls::default(),
    };
    let threads = options
        .threads_3d
        .unwrap_or_else(|| Measuring::start().wait());
    let mut pads = None;
    let ended = run(opened, &options, controls, threads, &mut pads)?;
    if ended.to_start_screen {
        return from_start_screen(options, Some(ended), pads);
    }
    Ok(())
}

/// Where the user's keys and gamepad buttons are kept.
fn controls_file() -> Option<PathBuf> {
    controls::default_path(|name| std::env::var_os(name))
}

/// Shows the start screen, runs what is chosen there, and remembers it, until the user leaves ninge.
/// `left` is how a run of `options` ended, if the command line started one, and `pads` its gamepads.
fn from_start_screen(
    options: Options,
    left: Option<Ended>,
    mut pads: Option<Gamepads>,
) -> Result<(), StartError> {
    let file = default_path(|name| std::env::var_os(name));
    let mut problems = Problems::default();
    // A file that could not be read is left alone.
    let (mut before, file) = match file.as_deref().map(Remembered::load) {
        Some(Ok(before)) => (before, file),
        Some(Err(why)) => {
            problems.0.push(format!(
                "the last settings could not be read, so changes will not be kept: {why}"
            ));
            (Remembered::default(), None)
        }
        None => (Remembered::default(), None),
    };
    let (mut keys, keys_file) = match controls_file() {
        Some(file) => match Controls::load(&file) {
            Ok(keys) => (keys, Some(file)),
            Err(why) => {
                problems.0.push(format!(
                    "your keys could not be read, so changes will not be kept: {why}"
                ));
                (Controls::default(), None)
            }
        },
        None => (Controls::default(), None),
    };
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let home = home.map(PathBuf::from);
    let mut screen = match &left {
        Some(left) => StartScreen::after(&options, left.volume, &before, home, look),
        None => StartScreen::new(options, &before, home, look),
    }
    .with_controls(keys);
    screen.say(problems.message(left.and_then(|left| left.note)));
    let mut measured = None;
    loop {
        let mut measuring = measured.take().unwrap_or_else(Measuring::start);
        let opened = ninge::term::start_screen(&mut screen, &mut measuring, &mut pads, open)
            .map_err(failed)?;
        if let Some(file) = keys_file.as_ref().filter(|_| screen.controls() != keys) {
            match screen.controls().store(file) {
                Ok(()) => keys = screen.controls(),
                Err(why) => problems.tell(format!(
                    "your keys were not kept in {}: {why}",
                    file.display()
                )),
            }
        }
        let Some(opened) = opened else {
            store(&screen.remember(), &before, file.as_ref(), &mut problems);
            return Ok(());
        };
        // Before the run, which may not end well.
        let started = screen.remember_started();
        store(&started, &before, file.as_ref(), &mut problems);
        let threads = screen.options().threads_3d;
        let threads = threads.unwrap_or_else(|| measuring.wait());
        // One that is not done ends here, so that it takes nothing from the run.
        measured = measuring.poll().is_some().then_some(measuring);
        let volume = screen.options().volume.unwrap_or_default();
        let ended = run(
            opened,
            screen.options(),
            screen.controls(),
            threads,
            &mut pads,
        )?;
        // Read again: another ninge may have written it during the run.
        match file.as_deref().map(Remembered::load) {
            Some(Ok(stored)) => before = stored,
            Some(Err(why)) => problems.tell(format!("the settings could not be read: {why}")),
            None => {}
        }
        if ended.volume != volume {
            let louder = Remembered {
                volume: ended.volume,
                ..before.clone()
            };
            if store(&louder, &before, file.as_ref(), &mut problems) {
                before = louder;
            }
        }
        if !ended.to_start_screen {
            return Ok(());
        }
        screen.back(ended.volume);
        screen.say(problems.message(ended.note));
    }
}

/// What did not work, for the user: at once on the normal screen, which the start screen covers, and
/// on the start screen when it is shown next.
#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    fn tell(&mut self, why: String) {
        eprintln!("ninge: {why}");
        self.0.push(why);
    }

    /// The start screen's line about them, or else with the `note` of the last run.
    fn message(&mut self, note: Option<String>) -> Option<Message> {
        let problems = std::mem::take(&mut self.0);
        if problems.is_empty() {
            return note.map(|note| Message::Note(note.replace('\n', "; ")));
        }
        Some(Message::Error(problems.join("; ")))
    }
}

/// Writes what is remembered when it is not what the file has. A failure stops nothing. Returns whether
/// the file has it now.
fn store(
    remembered: &Remembered,
    stored: &Remembered,
    file: Option<&PathBuf>,
    problems: &mut Problems,
) -> bool {
    let Some(file) = file else {
        return false;
    };
    if remembered == stored {
        return true;
    }
    match remembered.store(file) {
        Ok(()) => true,
        Err(why) => {
            problems.tell(format!(
                "the settings were not kept in {}: {why}",
                file.display()
            ));
            false
        }
    }
}

/// Runs `opened`, with `threads` for 3D.
fn run(
    opened: Opened,
    options: &Options,
    controls: Controls,
    threads: usize,
    pads: &mut Option<Gamepads>,
) -> Result<Ended, StartError> {
    let executor = FrameExecutor::with_threads(threads)
        .map_err(|e| StartError::Run(format!("starting the 3D thread pool: {e}")))?;
    let ended = ninge::term::run(
        Run {
            source: opened.source,
            save: opened.save,
            network: opened.network,
            recorder: opened.recorder,
            audio: !options.no_audio,
            volume: options.volume.unwrap_or_default(),
            focus_pause: options.focus_pause,
            executor,
            controls,
        },
        pads,
    )
    .map_err(failed)?;
    // After the terminal is restored, so a wrong detection is visible to the user.
    if let Some(note) = &ended.note {
        eprintln!("ninge: {note}");
    }
    Ok(ended)
}

fn failed(error: anyhow::Error) -> StartError {
    StartError::Run(format!("{error:#}"))
}
