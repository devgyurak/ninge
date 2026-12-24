// SPDX-License-Identifier: Apache-2.0
//! The file of the console's network settings (`docs/hw/firmware.md`, "Network settings"): its
//! hardware address and the access points a program saved.
//!
//! There is one for each user, not for each ROM: on the hardware they are in the console, and a
//! program that signs in somewhere remembers the console by them. The first run with a network makes
//! the file, with a hardware address of its own, so two users are two consoles. The file is used only
//! with the network on; without it a machine keeps the settings it is built with, the same for
//! everyone.

use crate::savefile::{SaveFlusher, read_optional, write_atomic};
use crate::source::StartError;
use ninge_core::Machine;
use std::ffi::OsString;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::PathBuf;

/// The bytes of a hardware address, which the settings begin with.
const MAC_LEN: usize = 6;

/// The settings file of a running machine, written as a save file is: once the firmware has been
/// still for a second, and at the end.
#[derive(Debug)]
pub struct SettingsFile {
    path: PathBuf,
    /// The console's address, which stays what it was: a program can write over the one in the
    /// firmware, and a machine refuses one that is not of the right kind.
    address: [u8; MAC_LEN],
    flusher: SaveFlusher,
}

impl SettingsFile {
    /// Puts the settings in the file at `path` into `machine`. A file that is not there is made, with
    /// the settings the machine has and a new hardware address.
    ///
    /// # Errors
    /// The file could not be read or made, or holds something else, which is left as it is.
    pub fn open(path: PathBuf, machine: &mut Machine) -> Result<Self, StartError> {
        let kept = read_optional(&path).map_err(|source| StartError::Io {
            path: path.clone(),
            source,
        })?;
        let settings = match kept {
            Some(settings) => settings,
            None => {
                let mut settings = machine.network_settings();
                settings[..MAC_LEN].copy_from_slice(&new_address(random()));
                // Now, not at the first change: the address must be the same in the next run.
                path.parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| write_atomic(&path, &settings))
                    .map_err(|source| StartError::WriteSettings {
                        path: path.clone(),
                        source,
                    })?;
                settings
            }
        };
        machine
            .insert_network_settings(&settings)
            .map_err(|source| StartError::Settings {
                path: path.clone(),
                source,
            })?;
        Ok(Self {
            path,
            address: address_in(machine),
            flusher: SaveFlusher::new(machine.firmware_generation()),
        })
    }

    /// A file at `path` that does not have what `machine` has, as after a program's write.
    #[cfg(test)]
    pub(crate) fn behind(path: PathBuf, machine: &Machine) -> Self {
        Self {
            path,
            address: address_in(machine),
            flusher: SaveFlusher::new(machine.firmware_generation().wrapping_sub(1)),
        }
    }

    /// Called after each frame: writes the file once the firmware has been still for a while. A
    /// failed write is tried again later; [`SettingsFile::finish`] reports it.
    pub fn after_frame(&mut self, machine: &Machine) {
        if self.flusher.tick(machine.firmware_generation()) {
            // Not lost: the settings stay pending.
            let _ = self.write(machine);
        }
    }

    /// Called at the end: writes whatever is not in the file yet.
    pub fn finish(&mut self, machine: &Machine) -> io::Result<()> {
        if self.flusher.pending(machine.firmware_generation()) {
            self.write(machine)?;
        }
        Ok(())
    }

    fn write(&mut self, machine: &Machine) -> io::Result<()> {
        let mut settings = machine.network_settings();
        settings[..MAC_LEN].copy_from_slice(&self.address);
        match write_atomic(&self.path, &settings) {
            Ok(()) => {
                self.flusher.wrote(machine.firmware_generation());
                Ok(())
            }
            Err(error) => {
                self.flusher.failed();
                Err(error)
            }
        }
    }
}

/// The hardware address in the machine's firmware.
fn address_in(machine: &Machine) -> [u8; MAC_LEN] {
    let settings = machine.network_settings();
    std::array::from_fn(|i| settings[i])
}

/// A number that differs from run to run. The standard library seeds its hash maps with one, which
/// is all the chance an address needs.
fn random() -> u64 {
    RandomState::new().hash_one(0)
}

/// A hardware address from `random`: one for a single device (bit 0 clear) that nobody assigned
/// (bit 1 set), as the firmware asks for.
fn new_address(random: u64) -> [u8; MAC_LEN] {
    let [first, b, c, d, e, f, ..] = random.to_le_bytes();
    [first & 0xFC | 2, b, c, d, e, f]
}

/// Where the settings are when no option says: `ninge/network.bin` in the folder the system has for a
/// user's data. `variable` reads the environment; `None` when it names no folder.
pub fn default_path(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    data_folder(std::env::consts::OS, variable).map(|folder| folder.join("ninge/network.bin"))
}

/// The folder for a user's data on `os`, a name of [`std::env::consts::OS`].
fn data_folder(os: &str, variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    // An empty variable is as good as none, and a relative one would depend on where ninge starts.
    let folder = |name: &str| {
        variable(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    match os {
        "macos" => folder("HOME").map(|home| home.join("Library/Application Support")),
        "windows" => folder("APPDATA"),
        _ => {
            folder("XDG_DATA_HOME").or_else(|| folder("HOME").map(|home| home.join(".local/share")))
        }
    }
}

#[cfg(test)]
mod tests;
