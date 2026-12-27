// SPDX-License-Identifier: Apache-2.0
//! The settings file: made once, kept, and written back.

use super::*;
use crate::savefile::QUIET_FRAMES;
use ninge_core::spi::NETWORK_SETTINGS_LEN;

/// A folder of its own for a test, empty, and removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ninge-net-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("the temp dir is writable");
        Self(path)
    }

    /// The settings file: in a folder that is not there yet.
    fn file(&self) -> PathBuf {
        self.0.join("ninge/network.bin")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Settings a program may have left: an address, and bytes in the access points' slots.
fn left(byte: u8) -> Vec<u8> {
    let mut settings = vec![byte; NETWORK_SETTINGS_LEN];
    settings[..MAC_LEN].copy_from_slice(&[2, 1, 2, 3, 4, 5]);
    settings
}

/// A file whose machine has settings it does not hold, another address included.
fn changed(folder: &Folder) -> (SettingsFile, Machine) {
    let mut machine = Machine::new();
    let mut file = SettingsFile::open(folder.file(), &mut machine).expect("a new file");
    machine
        .insert_network_settings(&left(7))
        .expect("the settings are valid");
    // The counter counts what a program writes; this stands for one write.
    file.flusher = SaveFlusher::new(machine.firmware_generation().wrapping_sub(1));
    (file, machine)
}

/// The address and the slots the file in `folder` holds.
fn held(folder: &Folder) -> (Vec<u8>, Vec<u8>) {
    let kept = std::fs::read(folder.file()).expect("it was made");
    (kept[..MAC_LEN].to_vec(), kept[MAC_LEN..].to_vec())
}

#[test]
fn given_no_file_when_it_is_opened_then_it_is_made_with_the_address_the_machine_has() {
    let folder = Folder::new("new");
    let mut machine = Machine::new();
    let built = machine.network_settings();
    SettingsFile::open(folder.file(), &mut machine).expect("a new file");
    let kept = std::fs::read(folder.file()).expect("it was made");
    assert_eq!(kept, machine.network_settings());
    assert_eq!(kept[MAC_LEN..], built[MAC_LEN..]);
    assert_ne!(kept[..MAC_LEN], built[..MAC_LEN]);
}

#[test]
fn given_a_file_when_it_is_opened_then_the_machine_has_its_settings() {
    let folder = Folder::new("kept");
    SettingsFile::open(folder.file(), &mut Machine::new()).expect("a new file");
    std::fs::write(folder.file(), left(9)).expect("the folder is there");
    let mut machine = Machine::new();
    SettingsFile::open(folder.file(), &mut machine).expect("a valid file");
    assert_eq!(machine.network_settings(), left(9));
}

#[test]
fn given_a_file_of_something_else_when_it_is_opened_then_it_is_refused_and_kept() {
    let folder = Folder::new("other");
    let path = folder.0.join("other.bin");
    std::fs::write(&path, "keep me").expect("the folder is there");
    let error = SettingsFile::open(path.clone(), &mut Machine::new()).expect_err("7 bytes");
    let kept = std::fs::read(&path).expect("still there");
    assert_eq!((error.exit_code(), kept), (5, b"keep me".to_vec()));
    assert!(error.to_string().contains("other.bin were refused: "));
}

#[test]
fn given_a_place_that_cannot_be_written_when_it_is_opened_then_the_error_names_it() {
    let folder = Folder::new("blocked");
    // A file where the folder should be.
    std::fs::write(folder.0.join("ninge"), "a file").expect("the folder is there");
    let error = SettingsFile::open(folder.file(), &mut Machine::new()).expect_err("no folder");
    assert_eq!(error.exit_code(), 1);
    assert!(error.to_string().contains("network.bin: "));
}

/// Tells `file` that `frames` frames went by.
fn wait(file: &mut SettingsFile, machine: &Machine, frames: u32) {
    (0..frames).for_each(|_| file.after_frame(machine));
}

#[test]
fn given_changed_settings_when_the_firmware_is_still_for_a_second_then_the_file_has_them() {
    let folder = Folder::new("change");
    let (mut file, machine) = changed(&folder);
    wait(&mut file, &machine, QUIET_FRAMES - 1);
    assert_ne!(held(&folder).1, left(7)[MAC_LEN..]);
    wait(&mut file, &machine, 2);
    assert_eq!(held(&folder).1, left(7)[MAC_LEN..]);
}

#[test]
fn given_changed_settings_when_the_run_ends_then_the_file_has_them() {
    let folder = Folder::new("end");
    let (mut file, machine) = changed(&folder);
    assert!(file.finish(&machine).is_ok());
    assert_eq!(held(&folder).1, left(7)[MAC_LEN..]);
}

#[test]
fn given_an_address_a_program_wrote_over_when_the_file_is_written_then_it_keeps_its_own() {
    let folder = Folder::new("address");
    let (mut file, machine) = changed(&folder);
    let own = held(&folder).0;
    assert!(file.finish(&machine).is_ok());
    assert_eq!(held(&folder).0, own);
    assert_ne!(own, left(7)[..MAC_LEN]);
}

#[test]
fn given_nothing_changed_when_the_run_ends_then_the_file_is_left_alone() {
    let folder = Folder::new("same");
    let mut machine = Machine::new();
    let mut file = SettingsFile::open(folder.file(), &mut machine).expect("a new file");
    std::fs::remove_file(folder.file()).expect("it was made");
    assert!(file.finish(&machine).is_ok());
    assert!(!folder.file().exists());
}

#[test]
fn given_a_write_that_fails_when_the_run_ends_then_the_failure_is_reported() {
    let folder = Folder::new("lost");
    let (mut file, machine) = changed(&folder);
    std::fs::remove_dir_all(&folder.0).expect("it is there");
    wait(&mut file, &machine, QUIET_FRAMES + 1);
    let error = file.finish(&machine).expect_err("no folder");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn given_any_number_when_an_address_is_made_then_it_is_one_device_and_nobody_assigned_it() {
    assert_eq!(new_address(u64::MAX), [0xFE, 255, 255, 255, 255, 255]);
    assert_eq!(new_address(0), [2, 0, 0, 0, 0, 0]);
    assert_ne!(random(), random());
}

/// The data folder on `os` with these variables set.
fn folder_of(os: &str, set: &[(&str, &str)]) -> Option<String> {
    let variable = |name: &str| {
        let found = set.iter().find(|(set, _)| *set == name);
        found.map(|(_, value)| OsString::from(value))
    };
    folders::data(os, variable).map(|path| path.display().to_string())
}

#[cfg(unix)]
#[test]
fn given_each_system_when_the_data_folder_is_asked_for_then_it_is_the_systems_own() {
    let home = ("HOME", "/home/me");
    let folders = [
        folder_of("macos", &[home]),
        folder_of("linux", &[home]),
        folder_of("linux", &[home, ("XDG_DATA_HOME", "/data")]),
        folder_of("linux", &[home, ("XDG_DATA_HOME", "")]),
        folder_of("windows", &[home, ("APPDATA", "/roaming")]),
        folder_of("linux", &[("HOME", "relative")]),
        folder_of("macos", &[]),
    ];
    let expected = [
        Some("/home/me/Library/Application Support"),
        Some("/home/me/.local/share"),
        Some("/data"),
        Some("/home/me/.local/share"),
        Some("/roaming"),
        None,
        None,
    ];
    assert_eq!(folders, expected.map(|folder| folder.map(String::from)));
}

#[cfg(unix)]
#[test]
fn given_a_data_folder_when_the_default_path_is_asked_for_then_the_file_is_in_ninges_own() {
    let path = default_path(|_| Some(OsString::from("/base"))).expect("a folder");
    assert!(path.starts_with("/base"));
    assert!(path.ends_with("ninge/network.bin"));
    assert_eq!(default_path(|_| None), None);
}
