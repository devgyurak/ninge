// SPDX-License-Identifier: Apache-2.0
//! The `ninge` binary.

use ninge::cli::Options;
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

/// Runs the ROM of the command line, or shows the start screen when there is none.
fn start() -> Result<(), StartError> {
    let options = ninge::cli::parse_args(std::env::args_os().skip(1)).map_err(StartError::Usage)?;
    if options.rom.is_none() {
        return from_start_screen(options);
    }
    // Read and checked before the terminal changes mode, so a refusal prints on the normal screen.
    let opened = open(&options)?;
    run(opened, &options, Measuring::start).map(|_| ())
}

/// Shows the start screen, runs what is chosen there, and remembers it.
fn from_start_screen(options: Options) -> Result<(), StartError> {
    let file = default_path(|name| std::env::var_os(name));
    let (before, message) = match file.as_deref().map(Remembered::load) {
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
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let mut screen =
        StartScreen::new(options, &before, home.map(PathBuf::from), look).with_message(message);
    let mut measuring = Measuring::start();
    let opened = ninge::term::start_screen(&mut screen, &mut measuring, open).map_err(failed)?;
    let mut remembered = screen.remember();
    let Some(opened) = opened else {
        store(&remembered, &before, file.as_ref());
        return Ok(());
    };
    remembered.ran(screen.options());
    // Before the run, which may not end well.
    store(&remembered, &before, file.as_ref());
    let ended = run(opened, screen.options(), || measuring)?;
    if let Some(file) = file.filter(|_| ended.volume != remembered.volume) {
        // Read again: another ninge may have written it during the run.
        match Remembered::load(&file) {
            Ok(stored) => {
                let louder = Remembered {
                    volume: ended.volume,
                    ..stored.clone()
                };
                store(&louder, &stored, Some(&file));
            }
            Err(why) => eprintln!(
                "ninge: the volume was not kept in {}: {why}",
                file.display()
            ),
        }
    }
    Ok(())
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

/// Runs `opened`. `measuring` gives the count of 3D threads if `options` have none.
fn run(
    opened: Opened,
    options: &Options,
    measuring: impl FnOnce() -> Measuring,
) -> Result<Ended, StartError> {
    let threads = options.threads_3d.unwrap_or_else(|| measuring().wait());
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
