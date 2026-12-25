// SPDX-License-Identifier: Apache-2.0
//! What the start screen remembers from one run to the next: its settings and the programs that ran
//! last. A run started with a ROM on the command line neither reads nor writes it, so that such a
//! run does only what its options say. When the user leaves that run for the start screen, only what
//! is changed there is written.
//!
//! It is a text file of `key = value` lines that a person can edit. A line it does not understand is
//! skipped, so a typo costs one setting and not all of them.

use crate::audio::volume::Volume;
use crate::cli::{MAX_3D_THREADS, Options};
use crate::folders;
use crate::savefile::{read_optional, write_atomic};
use ninge_core::cart::SaveType;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

/// The most programs remembered.
pub const MAX_RECENT: usize = 8;

/// A program that ran, and the save that was chosen for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    /// The ROM.
    pub rom: PathBuf,
    /// The save file, unless it is the one beside the ROM.
    pub save: Option<PathBuf>,
    /// The save chip, unless it is found out.
    pub save_type: Option<SaveType>,
}

/// The settings and the programs, the last one first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remembered {
    /// How loud runs start.
    pub volume: Volume,
    /// Whether the network is on.
    pub network: bool,
    /// Who answers name queries instead of the system.
    pub dns: Option<Ipv4Addr>,
    /// The file of the console's network settings, unless it is the user's own.
    pub network_settings: Option<PathBuf>,
    /// Whether a run pauses while the terminal is not focused.
    pub focus_pause: bool,
    /// The threads that draw 3D, unless the count is picked.
    pub threads_3d: Option<usize>,
    /// The programs that ran.
    pub recent: Vec<Recent>,
}

impl Remembered {
    /// Reads the text form.
    pub fn parse(text: &str) -> Self {
        let mut all = Self::default();
        for line in text.lines() {
            if let Some((key, value)) = line.split_once(" = ") {
                all.take(key.trim(), value);
            }
        }
        all.recent.truncate(MAX_RECENT);
        all
    }

    /// Takes one line. A save belongs to the program above it.
    fn take(&mut self, key: &str, value: &str) {
        let on = value.trim() == "on";
        let word = value.trim();
        match key {
            "volume" => {
                let volume = word.parse().ok().and_then(Volume::new);
                self.volume = volume.unwrap_or(self.volume);
            }
            "network" => self.network = on,
            "dns" => self.dns = word.parse().ok(),
            "network-settings" => self.network_settings = Some(PathBuf::from(value)),
            "focus-pause" => self.focus_pause = on,
            "3d-threads" => {
                self.threads_3d = word
                    .parse()
                    .ok()
                    .filter(|threads| (1..=MAX_3D_THREADS).contains(threads));
            }
            "recent" => self.recent.push(Recent {
                rom: PathBuf::from(value),
                save: None,
                save_type: None,
            }),
            "recent-save" => {
                if let Some(last) = self.recent.last_mut() {
                    last.save = Some(PathBuf::from(value));
                }
            }
            "recent-save-type" => {
                if let Some(last) = self.recent.last_mut() {
                    last.save_type = SaveType::from_name(word);
                }
            }
            _ => {}
        }
    }

    /// The text form. A path that is no text, or has a line break in it, is left out.
    pub fn to_text(&self) -> String {
        let mut text = "# What ninge's start screen remembers.\n".to_string();
        let mut line = |key: &str, value: Option<&str>| {
            if let Some(value) = value.filter(|value| !value.contains(['\n', '\r'])) {
                // Writing to a string does not fail.
                let _ = writeln!(text, "{key} = {value}");
            }
        };
        let on = |on: bool| Some(if on { "on" } else { "off" });
        let path =
            |path: &'_ Option<PathBuf>| path.as_deref().and_then(Path::to_str).map(String::from);
        line("volume", Some(&self.volume.percent().to_string()));
        line("network", on(self.network));
        line("dns", self.dns.map(|dns| dns.to_string()).as_deref());
        line("network-settings", path(&self.network_settings).as_deref());
        line("focus-pause", on(self.focus_pause));
        let threads = self.threads_3d.map(|threads| threads.to_string());
        line("3d-threads", threads.as_deref());
        for recent in &self.recent {
            // Without its ROM's line, a save's would go to the program above.
            let rom = recent
                .rom
                .to_str()
                .filter(|rom| !rom.contains(['\n', '\r']));
            if rom.is_some() {
                line("recent", rom);
                line("recent-save", path(&recent.save).as_deref());
                line("recent-save-type", recent.save_type.map(SaveType::name));
            }
        }
        text
    }

    /// Takes the settings of `options`, and leaves the programs.
    pub fn set(&mut self, options: &Options) {
        self.volume = options.volume.unwrap_or_default();
        self.network = options.network;
        self.dns = options.dns;
        self.network_settings.clone_from(&options.network_settings);
        self.focus_pause = options.focus_pause;
        self.threads_3d = options.threads_3d;
    }

    /// Puts the program of `options` first.
    pub fn ran(&mut self, options: &Options) {
        let Some(rom) = &options.rom else {
            return;
        };
        self.recent.retain(|recent| recent.rom != *rom);
        self.recent.insert(
            0,
            Recent {
                rom: rom.clone(),
                save: options.save.clone(),
                save_type: options.save_type,
            },
        );
        self.recent.truncate(MAX_RECENT);
    }

    /// Reads the file at `path`; one that is not there remembers nothing.
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = read_optional(path)?.unwrap_or_default();
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Writes the file at `path`, and its folder when it is not there.
    pub fn store(&self, path: &Path) -> io::Result<()> {
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        write_atomic(path, self.to_text().as_bytes())
    }
}

/// The file as one ninge writes it: only when it has something new to say, so that it does not undo
/// what another one wrote in the meantime.
#[derive(Debug)]
pub struct Keeper {
    /// `None` when there is no place for it, or it could not be read and is left alone.
    file: Option<PathBuf>,
    /// What this ninge read or wrote last.
    last: Remembered,
}

impl Keeper {
    /// A keeper of `file`, which `last` was read from.
    pub fn new(file: Option<PathBuf>, last: Remembered) -> Self {
        Self { file, last }
    }

    /// What this ninge read or wrote last.
    pub fn last(&self) -> &Remembered {
        &self.last
    }

    /// Writes `now` when it is not what was read or written last. After a failure the next call tries
    /// again.
    ///
    /// # Errors
    /// Why it was not written, for the user.
    pub fn store(&mut self, now: &Remembered) -> Result<(), String> {
        if let Some(file) = self.file.as_ref().filter(|_| *now != self.last) {
            now.store(file).map_err(|why| not_kept(file, &why))?;
            self.last = now.clone();
        }
        Ok(())
    }

    /// Writes `volume` alone, into what the file holds now: another ninge may have written it during a
    /// run.
    ///
    /// # Errors
    /// Why it was not written, for the user.
    pub fn store_volume(&mut self, volume: Volume) -> Result<(), String> {
        if let Some(file) = &self.file {
            Remembered::load(file)
                .and_then(|stored| Remembered { volume, ..stored }.store(file))
                .map_err(|why| not_kept(file, &why))?;
            self.last.volume = volume;
        }
        Ok(())
    }
}

fn not_kept(file: &Path, why: &io::Error) -> String {
    format!("the settings were not kept in {}: {why}", file.display())
}

/// Where the file is: `ninge/start.conf` in the folder the system has for a user's settings, `None`
/// when it names none.
pub fn default_path(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    folders::config(std::env::consts::OS, variable).map(|folder| folder.join("ninge/start.conf"))
}

#[cfg(test)]
mod tests;
