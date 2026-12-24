// SPDX-License-Identifier: Apache-2.0
//! Tests of `folders`: each system's folder for settings. The data folder's are in
//! `net::settings`, which uses it.

use super::*;

/// The settings folder on `os` with these variables set.
fn config_on(os: &str, set: &[(&str, &str)]) -> Option<PathBuf> {
    config(os, |name| {
        set.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(value))
    })
}

#[test]
fn given_a_home_when_the_settings_folder_is_asked_for_then_it_is_the_systems_own() {
    let home = [("HOME", "/home/a")];
    assert_eq!(
        [config_on("macos", &home), config_on("linux", &home)],
        [
            Some(PathBuf::from("/home/a/Library/Application Support")),
            Some(PathBuf::from("/home/a/.config"))
        ]
    );
}

#[test]
fn given_a_settings_variable_when_the_folder_is_asked_for_on_linux_then_only_a_full_path_counts() {
    let with = |folder| config_on("linux", &[("HOME", "/home/a"), ("XDG_CONFIG_HOME", folder)]);
    assert_eq!(
        [with("/etc/a"), with("a"), with("")],
        ["/etc/a", "/home/a/.config", "/home/a/.config"].map(|path| Some(PathBuf::from(path)))
    );
}

#[test]
fn given_no_variable_when_the_folder_is_asked_for_then_there_is_none() {
    assert_eq!(
        ["macos", "linux"].map(|os| config_on(os, &[])),
        [None, None]
    );
}
