// SPDX-License-Identifier: Apache-2.0
//! The folders the system has for a user's files. Pure: `variable` reads the environment.

use std::ffi::OsString;
use std::path::PathBuf;

/// The folder an environment variable names. An empty variable is as good as none, and a relative
/// one would depend on where ninge starts.
fn named(variable: impl Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    variable(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The folder for a user's data on `os`, a name of [`std::env::consts::OS`].
pub fn data(os: &str, variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        "macos" => named(variable, "HOME").map(|home| home.join("Library/Application Support")),
        "windows" => named(variable, "APPDATA"),
        _ => named(&variable, "XDG_DATA_HOME")
            .or_else(|| named(&variable, "HOME").map(|home| home.join(".local/share"))),
    }
}

/// The folder for a user's settings on `os`: the data folder where the system does not tell the two
/// apart.
pub fn config(os: &str, variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        "macos" | "windows" => data(os, variable),
        _ => named(&variable, "XDG_CONFIG_HOME")
            .or_else(|| named(&variable, "HOME").map(|home| home.join(".config"))),
    }
}

#[cfg(test)]
mod tests;
