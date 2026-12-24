// SPDX-License-Identifier: Apache-2.0
//! The `ninge` binary.

use ninge::executor::FrameExecutor;
use ninge::source::{StartError, open_network, open_recording, start as start_source};
use ninge::term::Run;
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

/// Reads and checks the ROM before the terminal changes mode, so a refusal prints on the
/// normal screen.
fn start() -> Result<(), StartError> {
    let options = ninge::cli::parse_args(std::env::args_os().skip(1)).map_err(StartError::Usage)?;
    let (mut source, save) = start_source(&options)?;
    // Before the recording: the log's header has the network settings.
    let network = open_network(&options, &mut source)?;
    let recorder = open_recording(&options, &source)?;
    let executor = FrameExecutor::from_option(options.threads_3d)
        .map_err(|e| StartError::Run(format!("starting the 3D thread pool: {e}")))?;
    let note = ninge::term::run(Run {
        source,
        save,
        network,
        recorder,
        audio: !options.no_audio,
        volume: options.volume.unwrap_or_default(),
        focus_pause: options.focus_pause,
        executor,
    })
    .map_err(|e| StartError::Run(format!("{e:#}")))?;
    // After the terminal is restored, so a wrong detection is visible to the user.
    if let Some(note) = note {
        eprintln!("ninge: {note}");
    }
    Ok(())
}
