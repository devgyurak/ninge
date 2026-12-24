// SPDX-License-Identifier: Apache-2.0
//! Typing in a line.

use super::super::edit::Line;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// `text` after `keys`, with `|` where the cursor is.
fn typed(text: &str, keys: &[KeyEvent]) -> String {
    let mut line = Line::new(text);
    keys.iter().for_each(|key| line.handle(key));
    let (before, after) = line.parts();
    format!("{before}|{after}")
}

fn plain(codes: &[KeyCode]) -> Vec<KeyEvent> {
    codes.iter().map(|code| KeyEvent::from(*code)).collect()
}

fn ctrl(c: char) -> [KeyEvent; 1] {
    [KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)]
}

#[test]
fn given_a_line_when_moving_and_typing_then_letters_go_in_at_the_cursor() {
    use KeyCode::{Char, End, Home, Left, Right};
    assert_eq!(typed("ab", &plain(&[Left, Char('x')])), "ax|b");
    assert_eq!(
        typed("ab", &plain(&[Home, Left, Char('\u{AC00}')])),
        "\u{AC00}|ab"
    );
    assert_eq!(typed("ab", &plain(&[Home, Right, End, Right])), "ab|");
}

#[test]
fn given_a_line_when_deleting_then_it_stops_at_the_ends() {
    use KeyCode::{Backspace, Delete, Home, Left};
    assert_eq!(typed("abc", &plain(&[Left, Backspace])), "a|c");
    assert_eq!(typed("abc", &plain(&[Left, Delete, Delete])), "ab|");
    assert_eq!(typed("abc", &plain(&[Home, Backspace])), "|abc");
}

#[test]
fn given_control_keys_when_pressed_then_they_move_or_empty_and_type_nothing() {
    assert_eq!(typed("ab", &ctrl('a')), "|ab");
    assert_eq!(typed("ab", &ctrl('e')), "ab|");
    assert_eq!(typed("ab", &ctrl('u')), "|");
    assert_eq!(typed("ab", &ctrl('x')), "ab|");
}

#[test]
fn given_text_with_control_characters_when_put_in_then_they_are_left_out() {
    let mut line = Line::new("");
    line.insert("a\n\u{1b}b");
    assert_eq!(line.text(), "ab");
}
