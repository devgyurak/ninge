// SPDX-License-Identifier: Apache-2.0
//! Files dropped on the terminal's window. The terminal pastes their paths as text, each in its own
//! way: as they are, quoted or escaped as for a shell, or as `file://` addresses, with spaces or line
//! breaks between them.

use std::path::{Path, PathBuf};

/// What the address of a file begins with.
const SCHEME: &str = "file://";

/// The paths in the pasted `text`. A line that `exists` as it stands is one path, whatever is in it;
/// any other is read as a shell would.
pub fn paths(text: &str, exists: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    // A terminal may send a line break as a carriage return.
    text.split(['\n', '\r'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .flat_map(|line| {
            if exists(Path::new(line)) {
                vec![PathBuf::from(line)]
            } else if line.starts_with(SCHEME) {
                // An address has no quotes and escapes: a quote in it is the name's.
                line.split_whitespace().map(from_address).collect()
            } else {
                words(line).iter().map(|word| from_address(word)).collect()
            }
        })
        .collect()
}

/// The words of a shell's `line`, without their quotes and escapes.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            (c, Some(open)) if c == open => quote = None,
            ('\'' | '"', None) => quote = Some(c),
            ('\\', None | Some('"')) => word.extend(chars.next()),
            (c, None) if c.is_whitespace() => words.push(std::mem::take(&mut word)),
            (c, _) => word.push(c),
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    words
}

/// The path of a `file://` address; any other word is the path itself.
fn from_address(word: &str) -> PathBuf {
    // After the scheme comes the host's name, mostly empty, and then the path.
    let path = word
        .strip_prefix(SCHEME)
        .and_then(|rest| rest.find('/').map(|slash| &rest[slash..]))
        .and_then(decoded);
    PathBuf::from(path.unwrap_or_else(|| word.to_string()))
}

/// `text` with each `%41` as its byte, `None` when that is no text.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = (first == b'%')
            .then(|| after.get(..2))
            .flatten()
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(code.unwrap_or(first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(bytes).ok()
}
