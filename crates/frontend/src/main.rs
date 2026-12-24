// SPDX-License-Identifier: Apache-2.0
//! The `ninge` binary.

use ninge::audio::volume::Volume;
use ninge::cli::Options;
use ninge::controls::{self, Controls};
use ninge::executor::FrameExecutor;
use ninge::executor::recommend::Measuring;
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
        return from_start_screen(options, None);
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
    let ended = run(opened, &options, controls, threads)?;
    if ended.to_start_screen {
        return from_start_screen(options, Some(ended.volume));
    }
    Ok(())
}

/// Where the user's keys and gamepad buttons are kept.
fn controls_file() -> Option<PathBuf> {
    controls::default_path(|name| std::env::var_os(name))
}

/// Shows the start screen, runs what is chosen there, and remembers it, until the user leaves ninge.
/// `back` is the volume that a run of `options` ended with, if one did.
fn from_start_screen(options: Options, back: Option<Volume>) -> Result<(), StartError> {
    let file = default_path(|name| std::env::var_os(name));
    let (mut before, message) = match file.as_deref().map(Remembered::load) {
        Some(Ok(before)) => (before, None),
        Some(Err(why)) => {
            let why =
                format!("the last settings could not be read, so changes will not be kept: {why}");
            (Remembered::default(), Some(Message::Error(why)))
        }
        None => (Remembered::default(), None),
    };
    // A file that could not be read is left alone.
    let file = file.filter(|_| message.is_none());
    let (mut keys, keys_file, message) = match controls_file() {
        Some(file) => match Controls::load(&file) {
            Ok(keys) => (keys, Some(file), message),
            Err(why) => {
                let why =
                    format!("your keys could not be read, so changes will not be kept: {why}");
                let why = match message {
                    Some(Message::Error(other)) => format!("{other}; {why}"),
                    _ => why,
                };
                let message = Some(Message::Error(why));
                (Controls::default(), None, message)
            }
        },
        None => (Controls::default(), None, message),
    };
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let mut screen = StartScreen::new(options, &before, home.map(PathBuf::from), look);
    if let Some(volume) = back {
        screen.back(volume);
    }
    let mut screen = screen.with_message(message).with_controls(keys);
    let mut measured = None;
    loop {
        let mut measuring = measured.take().unwrap_or_else(Measuring::start);
        let opened =
            ninge::term::start_screen(&mut screen, &mut measuring, open).map_err(failed)?;
        if let Some(file) = keys_file.as_ref().filter(|_| screen.controls() != keys)
            && let Err(why) = screen.controls().store(file)
        {
            eprintln!(
                "ninge: your keys were not kept in {}: {why}",
                file.display()
            );
        }
        keys = screen.controls();
        let mut remembered = screen.remember();
        let Some(opened) = opened else {
            store(&remembered, &before, file.as_ref());
            return Ok(());
        };
        remembered.ran(screen.options());
        // Before the run, which may not end well.
        store(&remembered, &before, file.as_ref());
        let threads = screen.options().threads_3d;
        let threads = threads.unwrap_or_else(|| measuring.wait());
        // One that is not done ends here, so that it takes nothing from the run.
        measured = measuring.poll().is_some().then_some(measuring);
        let ended = run(opened, screen.options(), keys, threads)?;
        if let Some(file) = file.as_ref().filter(|_| ended.volume != remembered.volume) {
            keep_volume(ended.volume, file);
        }
        if !ended.to_start_screen {
            return Ok(());
        }
        remembered.volume = ended.volume;
        before = remembered;
        screen.back(ended.volume);
    }
}

/// Writes the volume a run ended with to `file`.
fn keep_volume(volume: Volume, file: &PathBuf) {
    // Read again: another ninge may have written it during the run.
    match Remembered::load(file) {
        Ok(stored) => {
            let louder = Remembered {
                volume,
                ..stored.clone()
            };
            store(&louder, &stored, Some(file));
        }
        Err(why) => eprintln!(
            "ninge: the volume was not kept in {}: {why}",
            file.display()
        ),
    }
}

/// Writes what is remembered when it is not what the file has. A failure is told, and stops nothing.
fn store(remembered: &Remembered, stored: &Remembered, file: Option<&PathBuf>) {
    if let Some(file) = file.filter(|_| remembered != stored)
        && let Err(why) = remembered.store(file)
    {
        eprintln!(
            "ninge: the settings were not kept in {}: {why}",
            file.display()
        );
    }
}

/// Runs `opened`, with `threads` for 3D.
fn run(
    opened: Opened,
    options: &Options,
    controls: Controls,
    threads: usize,
) -> Result<Ended, StartError> {
    let executor = FrameExecutor::with_threads(threads)
        .map_err(|e| StartError::Run(format!("starting the 3D thread pool: {e}")))?;
    let ended = ninge::term::run(Run {
        source: opened.source,
        save: opened.save,
        network: opened.network,
        recorder: opened.recorder,
        audio: !options.no_audio,
        volume: options.volume.unwrap_or_default(),
        focus_pause: options.focus_pause,
        executor,
        controls,
    })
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
