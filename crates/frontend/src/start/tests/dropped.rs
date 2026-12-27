// SPDX-License-Identifier: Apache-2.0
//! The ways a terminal writes the paths of dropped files.

use super::super::dropped::paths;
use std::path::{Path, PathBuf};

/// The paths in `text` on a disk that has only `/a b's.nds`.
fn read(text: &str) -> Vec<PathBuf> {
    paths(text, |path| path == Path::new("/a b's.nds"))
}

#[test]
fn given_one_file_written_in_each_way_when_read_then_it_is_the_same_path() {
    let ways = [
        "/a b's.nds",
        "/a b's.nds\n",
        r"/a\ b\'s.nds",
        r"/a\ b\'s.nds ",
        r"'/a b'\''s.nds'",
        "\"/a b's.nds\"",
        "file:///a%20b%27s.nds",
        "file://localhost/a%20b's.nds",
    ];
    assert_eq!(
        ways.map(read),
        ways.map(|_| vec![PathBuf::from("/a b's.nds")])
    );
}

#[test]
fn given_several_files_when_read_then_spaces_and_line_breaks_part_them() {
    let two = ["/a.nds", "/b c.sav"].map(PathBuf::from);
    assert_eq!(read(r"/a.nds /b\ c.sav"), two);
    assert_eq!(read("/a.nds\r'/b c.sav'\n"), two);
}

#[test]
fn given_letters_outside_ascii_when_read_then_they_are_kept() {
    assert_eq!(read("/\u{AC00}.nds"), [PathBuf::from("/\u{AC00}.nds")]);
    assert_eq!(
        read("file:///%EA%B0%80.nds"),
        [PathBuf::from("/\u{AC00}.nds")]
    );
}

#[test]
fn given_broken_text_when_read_then_it_is_taken_as_it_is() {
    assert_eq!(read(" \n"), Vec::<PathBuf>::new());
    assert_eq!(read("'/a"), [PathBuf::from("/a")]);
    assert_eq!(read(r"/a\"), [PathBuf::from("/a")]);
    assert_eq!(read("file:///100%/%zz"), [PathBuf::from("/100%/%zz")]);
    assert_eq!(read("file:///%+1"), [PathBuf::from("/%+1")]);
    assert_eq!(read("file:///%FF"), [PathBuf::from("file:///%FF")]);
}
