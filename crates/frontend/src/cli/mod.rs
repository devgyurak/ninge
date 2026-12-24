// SPDX-License-Identifier: Apache-2.0
//! Command-line arguments: an optional ROM path, and the options of the save chip, the network and the run. Pure, so it is tested
//! without a process.

use crate::audio::volume::Volume;
use ninge_core::cart::SaveType;
use std::ffi::OsString;
use std::fmt;
use std::net::Ipv4Addr;
use std::path::PathBuf;

/// The usage line shown with every [`UsageError`].
pub const USAGE: &str = "usage: ninge [--no-audio] [--volume PERCENT] [--focus-pause] [--3d-threads N] [<rom> [--save PATH] [--save-type TYPE] [--record PATH] [--network [--dns ADDRESS] [--network-settings PATH]]]";

/// Arguments the frontend does not accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\n{USAGE}", self.0)
    }
}

impl std::error::Error for UsageError {}

/// What the command line asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The ROM to run; none shows the start screen.
    pub rom: Option<PathBuf>,
    /// The save file; the default is the ROM's path with the extension `.sav`.
    pub save: Option<PathBuf>,
    /// The save chip, which `auto` (or leaving it out) leaves to the file's size and detection.
    pub save_type: Option<SaveType>,
    /// `--record PATH`: write the input of every frame to a new input log at `PATH`.
    pub record: Option<PathBuf>,
    /// `--no-audio`: open no sound device and keep time by the frame period.
    pub no_audio: bool,
    /// `--volume PERCENT`: how loud the run plays, from 0 to 100; full unless asked.
    pub volume: Option<Volume>,
    /// `--focus-pause`: pause the run, sound included, while the terminal is not focused.
    pub focus_pause: bool,
    /// `--3d-threads N`: draw the 3D scanlines on N threads; 1 draws them on the emu thread, and
    /// leaving it out takes the count that is best on the host now (`executor::recommend`).
    pub threads_3d: Option<usize>,
    /// `--network`: put the Internet behind the machine's virtual access point. Off unless asked
    /// for.
    pub network: bool,
    /// `--dns ADDRESS`: pass the program's name queries to this server instead of the host's own
    /// resolver.
    pub dns: Option<Ipv4Addr>,
    /// `--network-settings PATH`: the file of the console's network settings, instead of the user's own.
    pub network_settings: Option<PathBuf>,
}

/// Parses the arguments after the program name: none shows the start screen, one path is the ROM,
/// `--save PATH` and `--save-type TYPE` (which need a ROM) name the save file and chip,
/// `--record PATH` (which needs a ROM) records the input log,
/// `--no-audio` (with or without a ROM) opens no sound device, `--volume PERCENT` (likewise) sets how loud the run
/// plays, `--focus-pause` (likewise)
/// pauses the run while the terminal is not focused, and `--3d-threads N` (likewise) sets how many
/// threads draw the 3D scanlines, a whole number of at least 1. `--network` (which needs a ROM) turns
/// the network on, and `--dns ADDRESS` and `--network-settings PATH` (which need `--network`) say who
/// answers name queries and where the settings are kept. More than one path, or any other
/// option, is a usage error.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Options, UsageError> {
    let mut args = args.into_iter();
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        match text.as_ref() {
            "--no-audio" if !options.no_audio => options.no_audio = true,
            "--focus-pause" if !options.focus_pause => options.focus_pause = true,
            "--volume" if options.volume.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--volume needs a number".to_string()))?;
                options.volume = Some(volume(&value.to_string_lossy())?);
            }
            "--3d-threads" if options.threads_3d.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--3d-threads needs a number".to_string()))?;
                options.threads_3d = Some(threads_3d(&value.to_string_lossy())?);
            }
            "--save" if options.save.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--save needs a path".to_string()))?;
                options.save = Some(PathBuf::from(value));
            }
            "--network" if !options.network => options.network = true,
            "--dns" if options.dns.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--dns needs an address".to_string()))?;
                options.dns = Some(dns(&value.to_string_lossy())?);
            }
            "--network-settings" if options.network_settings.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--network-settings needs a path".to_string()))?;
                options.network_settings = Some(PathBuf::from(value));
            }
            "--record" if options.record.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--record needs a path".to_string()))?;
                options.record = Some(PathBuf::from(value));
            }
            "--save-type" if options.save_type.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| UsageError("--save-type needs a name".to_string()))?;
                options.save_type = Some(
                    value
                        .to_str()
                        .and_then(SaveType::from_name)
                        .ok_or_else(|| unknown_save_type(&value.to_string_lossy()))?,
                );
            }
            _ if text.starts_with('-') => {
                return Err(UsageError(format!("unknown option {text}")));
            }
            _ if options.rom.is_some() => {
                return Err(UsageError("expected at most one ROM path".to_string()));
            }
            _ => options.rom = Some(PathBuf::from(&arg)),
        }
    }
    if options.rom.is_none() && (options.save.is_some() || options.save_type.is_some()) {
        return Err(UsageError("--save and --save-type need a ROM".to_string()));
    }
    if options.rom.is_none() && options.record.is_some() {
        return Err(UsageError("--record needs a ROM".to_string()));
    }
    if options.rom.is_none() && options.network {
        return Err(UsageError("--network needs a ROM".to_string()));
    }
    if !options.network && (options.dns.is_some() || options.network_settings.is_some()) {
        return Err(UsageError(
            "--dns and --network-settings need --network".to_string(),
        ));
    }
    Ok(options)
}

/// The most threads `--3d-threads` accepts: a scanline pass has 192 lines, so more threads than
/// this only cost memory, and a typo like `100000` would otherwise try to start that many.
pub const MAX_3D_THREADS: usize = 64;

/// The thread count of `--3d-threads`: a whole number from 1 (the sequential draw) to
/// [`MAX_3D_THREADS`].
fn threads_3d(text: &str) -> Result<usize, UsageError> {
    text.parse::<usize>()
        .ok()
        .filter(|threads| (1..=MAX_3D_THREADS).contains(threads))
        .ok_or_else(|| {
            UsageError(format!(
                "--3d-threads needs a whole number from 1 to {MAX_3D_THREADS}, not {text}"
            ))
        })
}

/// The volume of `--volume`: a whole number from 0 (silent) to 100.
fn volume(text: &str) -> Result<Volume, UsageError> {
    text.parse().ok().and_then(Volume::new).ok_or_else(|| {
        UsageError(format!(
            "--volume needs a whole number from 0 to 100, not {text}"
        ))
    })
}

/// The name server of `--dns`: an IPv4 address, the only kind the console's network has.
fn dns(text: &str) -> Result<Ipv4Addr, UsageError> {
    text.parse()
        .map_err(|_| UsageError(format!("--dns needs an IPv4 address, not {text}")))
}

fn unknown_save_type(name: &str) -> UsageError {
    UsageError(format!(
        "unknown save type {name}; one of {}",
        SaveType::names().collect::<Vec<_>>().join(", ")
    ))
}

#[cfg(test)]
mod tests;
