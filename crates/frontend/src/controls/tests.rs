// SPDX-License-Identifier: Apache-2.0
//! Tests of `controls`: the default mapping, giving a key to another control, the names, and the file.

use super::*;
use std::collections::BTreeSet;

fn letter(c: char) -> KeyCode {
    KeyCode::Char(c)
}

/// Keys that are not the default ones: `A` and `B` swapped, `Up` on `W`, no key for the lid.
fn own() -> Controls {
    let mut own = Controls::default();
    own.keys.set(Control::A, Some(letter('z')));
    own.keys.set(Control::Up, Some(letter('i')));
    own.keys.set(Control::Lid, None);
    own.pad.set(Control::Mic, Some(Button::LeftTrigger2));
    own.pad.set(Control::X, None);
    own
}

/// The controls whose place in [`Control::ALL`] is not their index.
fn misplaced() -> Vec<Control> {
    let placed = Control::ALL.into_iter().enumerate();
    placed
        .filter(|(place, control)| control.index() != *place)
        .map(|(_, control)| control)
        .collect()
}

#[test]
fn given_the_list_of_controls_when_each_place_is_read_then_it_is_the_controls_index() {
    assert_eq!(misplaced(), []);
}

#[test]
fn given_a_key_of_another_control_when_it_is_set_then_the_two_swap() {
    let mut keys = Bindings::<KeyCode>::default();
    let swapped = keys.set(Control::A, Some(letter('z')));
    assert_eq!(swapped, Some(Control::B));
    assert_eq!(
        (keys.of(Control::A), keys.of(Control::B)),
        (Some(letter('z')), Some(letter('x')))
    );
}

#[test]
fn given_a_free_key_when_it_is_set_then_the_old_one_stands_for_nothing() {
    let mut keys = Bindings::<KeyCode>::default();
    assert_eq!(keys.set(Control::A, Some(letter('p'))), None);
    assert_eq!(
        (keys.control(letter('p')), keys.control(letter('x'))),
        (Some(Control::A), None)
    );
}

#[test]
fn given_a_controls_own_key_when_it_is_set_again_then_nothing_changes() {
    let mut keys = Bindings::<KeyCode>::default();
    assert_eq!(keys.set(Control::A, Some(letter('x'))), None);
    assert_eq!(keys, Bindings::default());
}

#[test]
fn given_a_control_without_a_button_when_it_takes_anothers_then_that_one_has_none() {
    let mut pad = Bindings::<Button>::default();
    pad.set(Control::Lid, Some(Button::East));
    assert_eq!(
        (pad.of(Control::Lid), pad.of(Control::A)),
        (Some(Button::East), None)
    );
}

#[test]
fn given_controls_when_written_and_read_again_then_they_are_the_same() {
    assert_eq!(Controls::parse(&own().to_text()), own());
    let default = Controls::default();
    assert_eq!(Controls::parse(&default.to_text()), default);
}

#[test]
fn given_a_file_by_hand_when_read_then_it_takes_what_it_understands_and_skips_the_rest() {
    let text = "# mine\nkey.A=space\n KEY.a = p\nkey.b = F5\nkey.x = f\nkey.y = rabbit\n\
                key.jump = j\npad.lid = l3\npad.a = none\nmouse.a = x\npad.b = 7\nkey.l = f99";
    let mut expected = Controls::default();
    expected.keys.set(Control::A, Some(letter(' ')));
    expected.keys.set(Control::B, Some(KeyCode::F(5)));
    expected.pad.set(Control::Lid, Some(Button::LeftThumb));
    expected.pad.set(Control::A, None);
    assert_eq!(Controls::parse(text), expected);
}

/// The keys of `codes` that can stand for a control but whose name is not read as the same key.
fn lost_names(codes: impl Iterator<Item = KeyCode>) -> Vec<KeyCode> {
    codes
        .filter(|code| refusal(*code).is_none())
        .filter(|code| key_name(*code).and_then(|name| key_from_name(&name)) != Some(*code))
        .collect()
}

#[test]
fn given_every_key_that_can_be_used_when_named_then_the_name_is_read_as_that_key() {
    let characters = (' '..='~').chain(['é', 'ñ', 'ß', 'ς', 'ı', 'µ', '\u{3131}']);
    let codes = characters.map(KeyCode::Char).map(plain);
    let functions = (1..=FUNCTION_KEYS).map(KeyCode::F);
    let named = NAMED_KEYS.into_iter().map(|(code, _)| code);
    assert_eq!(lost_names(codes.chain(functions).chain(named)), []);
}

#[test]
fn given_keys_ninge_has_a_use_for_when_asked_then_each_is_refused() {
    let taken = [
        letter('-'),
        letter('+'),
        letter('F'),
        letter('v'),
        KeyCode::PageUp,
        KeyCode::Home,
        KeyCode::Tab,
        KeyCode::Esc,
        KeyCode::F(0),
        KeyCode::Null,
        letter('\u{7}'),
    ];
    let free: Vec<KeyCode> = taken
        .into_iter()
        .filter(|code| refusal(*code).is_none())
        .collect();
    assert_eq!(free, []);
}

#[test]
fn given_the_default_controls_when_checked_then_none_is_refused_and_each_name_is_its_own() {
    let controls = Controls::default();
    let keys = Control::ALL.map(|control| controls.keys.of(control).expect("a key"));
    assert_eq!(keys.map(refusal), [None; COUNT]);
    let names: BTreeSet<&str> = PAD_BUTTONS.iter().map(|(_, name)| *name).collect();
    assert_eq!(names.len(), PAD_BUTTONS.len());
    assert_eq!(pad_name(Button::Unknown), None);
}

#[test]
fn given_a_folder_that_is_not_there_when_stored_then_loading_gives_the_same_controls() {
    let folder = std::env::temp_dir().join(format!("ninge-controls-{}", std::process::id()));
    let path = folder.join("deeper/controls.conf");
    let before = Controls::load(&path).expect("no file is no error");
    own().store(&path).expect("stored");
    let after = Controls::load(&path).expect("loaded");
    std::fs::remove_dir_all(&folder).expect("removed");
    assert_eq!((before, after), (Controls::default(), own()));
}

#[test]
fn given_a_settings_folder_when_the_default_path_is_asked_for_then_the_file_is_in_ninges_own() {
    let path = default_path(|_| Some(OsString::from("/base"))).expect("a folder");
    assert!(path.starts_with("/base") && path.ends_with("ninge/controls.conf"));
    assert_eq!(default_path(|_| None), None);
}

#[test]
fn given_a_file_that_gives_away_a_key_when_read_then_a_control_it_does_not_name_has_none() {
    let controls = Controls::parse("key.a = z\npad.lid = East");
    assert_eq!(controls.keys.of(Control::A), Some(letter('z')));
    assert_eq!(controls.keys.of(Control::B), None);
    assert_eq!(controls.keys.control(letter('x')), None);
    assert_eq!(controls.pad.of(Control::A), None);
}

#[test]
fn given_a_file_with_one_key_on_two_controls_when_read_then_the_later_line_has_it() {
    let controls = Controls::parse("key.a = p\nkey.b = p");
    let keys = [Control::A, Control::B].map(|control| controls.keys.of(control));
    assert_eq!(keys, [None, Some(letter('p'))]);
}

#[test]
fn given_a_file_with_two_lines_for_one_control_when_read_then_no_other_control_gets_the_first_key()
{
    let controls = Controls::parse("key.a = p\nkey.a = z");
    let keys = [Control::A, Control::B].map(|control| controls.keys.of(control));
    assert_eq!(keys, [Some(letter('z')), None]);
}
