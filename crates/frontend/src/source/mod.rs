// SPDX-License-Identifier: Apache-2.0
//! Where the frames come from, and the errors that stop the program before the terminal
//! is touched.

use crate::cli::{Options, UsageError};
use crate::net::os::OsHost;
use crate::net::settings::{SettingsFile, default_path as default_settings_path};
use crate::net::{Nat, Online};
use crate::record::{Recorder, create_new};
use crate::savefile::{SaveFile, default_path, read_optional};
use ninge_core::cart::{SaveError, resolve_save};
use ninge_core::spi::NetworkSettingsError;
use ninge_core::{Machine, RomError};
use std::fmt;
use std::path::PathBuf;

/// What produces each frame.
pub enum Source {
    /// The moving dummy pattern, which exercises the output path without a ROM.
    Pattern,
    /// A machine that has loaded a ROM; every tick runs one frame of it.
    Machine(Box<Machine>),
}

/// Builds a machine from ROM bytes, or returns why the header was refused.
pub fn boot(rom: Vec<u8>) -> Result<Machine, RomError> {
    let mut machine = Machine::new();
    machine.load_rom(rom)?;
    Ok(machine)
}

/// Why the program stops before the main loop.
#[derive(Debug)]
pub enum StartError {
    /// Bad arguments (exit 2).
    Usage(UsageError),
    /// The ROM was read but refused (exit 3).
    Rom(RomError),
    /// The ROM file could not be read (exit 1).
    Io {
        /// The path that was asked for.
        path: PathBuf,
        /// The underlying failure.
        source: std::io::Error,
    },
    /// The save file does not fit the save type, or no type has its size (exit 4).
    Save(SaveError),
    /// The input log could not be created or its header written (exit 1).
    Record {
        /// The path asked for with `--record`.
        path: PathBuf,
        /// The underlying failure; an existing file is refused.
        source: std::io::Error,
    },
    /// There is no place for the network settings: the host names no folder for a user's data, and
    /// no `--network-settings` was given (exit 1).
    NoSettingsPath,
    /// The network settings could not be written the first time (exit 1).
    WriteSettings {
        /// The file they are kept in.
        path: PathBuf,
        /// The underlying failure.
        source: std::io::Error,
    },
    /// The file of the network settings holds something else (exit 5).
    Settings {
        /// The file.
        path: PathBuf,
        /// Why the machine refused them.
        source: NetworkSettingsError,
    },
    /// The terminal loop failed (exit 1).
    Run(String),
}

impl StartError {
    /// The process exit code, the same as `ninge-runner`'s.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Rom(_) => 3,
            Self::Save(_) => 4,
            Self::Settings { .. } => 5,
            Self::Io { .. }
            | Self::Record { .. }
            | Self::NoSettingsPath
            | Self::WriteSettings { .. }
            | Self::Run(_) => 1,
        }
    }
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(e) => write!(f, "{e}"),
            Self::Rom(e) => write!(f, "ROM refused: {e}"),
            Self::Io { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::Save(e) => write!(f, "the save was refused: {e}"),
            Self::Record { path, source } => {
                write!(f, "cannot record to {}: {source}", path.display())
            }
            Self::NoSettingsPath => write!(
                f,
                "no folder for the network settings; choose a file for them (--network-settings)"
            ),
            Self::WriteSettings { path, source } => write!(
                f,
                "cannot write the network settings to {}: {source}",
                path.display()
            ),
            Self::Settings { path, source } => write!(
                f,
                "the network settings in {} were refused: {source}",
                path.display()
            ),
            Self::Run(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StartError {}

/// Reads and boots the ROM at `path`, and fits the save chip from `options`: the save file when it
/// exists, as [`resolve_save`] reads it. These are the frontend's file reads.
pub fn load(path: PathBuf, options: &Options) -> Result<(Source, SaveFile), StartError> {
    let rom = std::fs::read(&path).map_err(|source| StartError::Io {
        path: path.clone(),
        source,
    })?;
    let mut machine = boot(rom).map_err(StartError::Rom)?;
    let save_path = options.save.clone().unwrap_or_else(|| default_path(&path));
    let file = read_optional(&save_path).map_err(|source| StartError::Io {
        path: save_path.clone(),
        source,
    })?;
    let (kind, data) = resolve_save(options.save_type, file).map_err(StartError::Save)?;
    machine.insert_save(kind, data).map_err(StartError::Save)?;
    let save = SaveFile::new(save_path, &machine);
    Ok((Source::Machine(Box::new(machine)), save))
}

/// What the command line asks to run: the ROM's machine with its save file, or the dummy pattern.
pub fn start(options: &Options) -> Result<(Source, Option<SaveFile>), StartError> {
    match &options.rom {
        Some(path) => load(path.clone(), options).map(|(source, save)| (source, Some(save))),
        None => Ok((Source::Pattern, None)),
    }
}

/// Turns the network on when `--network` asks for it: puts the user's network settings into the machine
/// ([`SettingsFile::open`]), turns its access point on, and makes the router behind it. `None` without
/// the option.
pub fn open_network(options: &Options, source: &mut Source) -> Result<Option<Online>, StartError> {
    let Source::Machine(machine) = source else {
        return Ok(None);
    };
    if !options.network {
        return Ok(None);
    }
    let path = options
        .network_settings
        .clone()
        .or_else(|| default_settings_path(|name| std::env::var_os(name)))
        .ok_or(StartError::NoSettingsPath)?;
    let settings = SettingsFile::open(path, machine)?;
    machine.set_access_point(true);
    Ok(Some(Online {
        network: Box::new(Nat::new(OsHost::default(), options.dns)),
        settings: Some(settings),
    }))
}

/// Opens the input log `--record` asks for, with its header for the machine as `start` and
/// [`open_network`] made it (before the first frame). The file is new: an existing path is refused.
pub fn open_recording(options: &Options, source: &Source) -> Result<Option<Recorder>, StartError> {
    match (&options.record, source) {
        (Some(path), Source::Machine(machine)) => {
            let failed = |source| StartError::Record {
                path: path.clone(),
                source,
            };
            let file = create_new(path).map_err(failed)?;
            Recorder::begin(Box::new(file), path.clone(), machine)
                .map(Some)
                .map_err(failed)
        }
        _ => Ok(None),
    }
}

/// A program ready to run, with everything its options ask for.
pub struct Opened {
    /// Where the frames come from.
    pub source: Source,
    /// The file of the machine's save chip.
    pub save: Option<SaveFile>,
    /// What is behind the machine's access point.
    pub network: Option<Online>,
    /// The input log being written.
    pub recorder: Option<Recorder>,
}

/// Opens what `options` ask to run. Nothing here touches the terminal's mode.
///
/// # Errors
/// The first file that could not be used.
pub fn open(options: &Options) -> Result<Opened, StartError> {
    let (mut source, save) = start(options)?;
    // Before the recording: the log's header has the network settings.
    let network = open_network(options, &mut source)?;
    let recorder = open_recording(options, &source)?;
    Ok(Opened {
        source,
        save,
        network,
        recorder,
    })
}

#[cfg(test)]
mod tests;
