// SPDX-License-Identifier: Apache-2.0
//! Tests of the page for the keys and gamepad buttons.

use super::super::controls::HEIGHT;
use super::view::shown;
use super::*;
use crate::controls::Control;
use gilrs::Button;

/// The page open, on the control `downs` rows below the first.
fn page(downs: usize) -> StartScreen {
    let mut screen = fresh();
    screen.focus = Field::Controls;
    screen.handle(&key(KeyCode::Enter));
    press_times(&mut screen, KeyCode::Down, downs);
    screen
}

fn press_times(screen: &mut StartScreen, code: KeyCode, times: usize) {
    (0..times).for_each(|_| {
        screen.handle(&key(code));
    });
}

fn button(button: Button) -> PadEvent {
    PadEvent::Button(button, true)
}

fn said(screen: &StartScreen) -> Option<Message> {
    screen
        .page
        .as_ref()
        .and_then(|page| page.message().cloned())
}

const A: usize = Control::A.index();

#[test]
fn given_a_control_when_enter_and_a_key_are_pressed_then_the_key_stands_for_it() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter, KeyCode::Char('P')]);
    let keys = screen.controls().keys;
    assert_eq!(keys.of(Control::A), Some(KeyCode::Char('p')));
    assert_eq!(said(&screen), Some(Message::Note("A: P".to_string())));
}

#[test]
fn given_another_controls_key_when_it_is_chosen_then_the_page_says_what_that_one_has_now() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter, KeyCode::Backspace]);
    let note = "A: Backspace, and so Select: X".to_string();
    assert_eq!(said(&screen), Some(Message::Note(note)));
}

#[test]
fn given_a_wait_for_a_key_when_one_cannot_be_used_then_it_says_why_and_waits_on() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter, KeyCode::Tab]);
    let tab = said(&screen);
    screen.handle(&Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::ALT,
    )));
    let chord = said(&screen);
    press(&mut screen, &[KeyCode::Char('p')]);
    assert!(matches!(tab, Some(Message::Error(_))));
    assert!(matches!(chord, Some(Message::Error(_))));
    let keys = screen.controls().keys;
    assert_eq!(keys.of(Control::A), Some(KeyCode::Char('p')));
}

#[test]
fn given_a_wait_for_a_key_when_esc_is_pressed_then_nothing_changes_and_the_page_stays() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter, KeyCode::Esc]);
    assert_eq!(screen.controls(), Controls::default());
    assert!(screen.wants_pad());
    press(&mut screen, &[KeyCode::Esc]);
    assert!(!screen.wants_pad());
}

#[test]
fn given_a_wait_for_a_button_when_one_goes_down_then_it_stands_for_the_control() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Right, KeyCode::Enter]);
    // A key is not what is waited for, nor is a button that goes up or has no name.
    press(&mut screen, &[KeyCode::Char('p')]);
    screen.handle_pad(PadEvent::Button(Button::West, false));
    screen.handle_pad(button(Button::Unknown));
    let unknown = said(&screen);
    screen.handle_pad(button(Button::South));
    // Nothing is waited for any more.
    screen.handle_pad(button(Button::North));
    let pad = screen.controls().pad;
    assert!(matches!(unknown, Some(Message::Error(_))));
    assert_eq!(
        (pad.of(Control::A), pad.of(Control::B)),
        (Some(Button::South), Some(Button::East))
    );
    assert_eq!(screen.controls().keys, Controls::default().keys);
    let note = "A: South, and so B: East".to_string();
    assert_eq!(said(&screen), Some(Message::Note(note)));
}

#[test]
fn given_a_wait_for_a_key_when_a_button_goes_down_then_nothing_changes() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter]);
    screen.handle_pad(button(Button::South));
    assert_eq!(screen.controls(), Controls::default());
}

#[test]
fn given_a_control_when_delete_and_backspace_are_pressed_then_it_has_none_and_the_default_again() {
    let mut screen = page(A);
    press(
        &mut screen,
        &[KeyCode::Delete, KeyCode::Right, KeyCode::Delete],
    );
    let none = screen.controls();
    press(
        &mut screen,
        &[KeyCode::Backspace, KeyCode::Left, KeyCode::Backspace],
    );
    assert_eq!(
        (none.keys.of(Control::A), none.pad.of(Control::A)),
        (None, None)
    );
    assert_eq!(screen.controls(), Controls::default());
}

#[test]
fn given_changed_keys_when_the_last_row_is_pressed_then_all_are_the_default_ones() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter, KeyCode::Char('p')]);
    // Up from the first row is the last.
    press_times(&mut screen, KeyCode::Up, A + 1);
    press(&mut screen, &[KeyCode::Delete, KeyCode::Enter]);
    assert_eq!(screen.controls(), Controls::default());
}

#[test]
fn given_changed_keys_when_backspace_is_pressed_on_their_row_then_they_are_the_default_ones() {
    let mut own = Controls::default();
    own.keys.set(Control::A, None);
    let mut screen = fresh().with_controls(own);
    screen.focus = Field::Controls;
    press(&mut screen, &[KeyCode::Backspace]);
    assert_eq!(screen.controls(), Controls::default());
}

#[test]
fn given_the_open_page_when_ctrl_c_is_pressed_or_a_rom_dropped_then_it_quits_or_takes_the_rom() {
    let mut screen = page(A);
    assert_eq!(screen.handle(&ctrl('c')), Next::Quit);
    paste(&mut screen, "/roms/one.nds");
    assert_eq!(screen.options().rom, path("/roms/one.nds"));
    assert!(!screen.wants_pad());
}

#[test]
fn given_the_page_when_drawn_then_each_control_has_its_key_and_button() {
    let text = shown(&page(A), 100, 40);
    assert!(
        text.contains("› A             [X]                East"),
        "{text}"
    );
    assert!(
        text.contains("  Microphone     M                 none"),
        "{text}"
    );
    let mut waiting = page(A);
    press(&mut waiting, &[KeyCode::Right, KeyCode::Enter]);
    let text = shown(&waiting, 100, 40);
    assert!(text.contains("X                [press …]"), "{text}");
    assert!(text.contains("Press the button on the gamepad."), "{text}");
}

#[test]
fn given_a_terminal_lower_than_the_page_when_drawn_then_the_row_one_is_on_is_shown() {
    let text = shown(&page(Control::Lid.index()), 60, HEIGHT - 6);
    assert!(text.contains("› Lid"), "{text}");
    let first = shown(&page(0), 60, HEIGHT - 6);
    assert!(first.contains("› Up"), "{first}");
}

#[test]
fn given_the_loop_with_the_page_open_when_a_button_goes_down_then_it_is_taken() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Right, KeyCode::Enter]);
    let ended = run_script(
        &mut screen,
        Script([ctrl('c')].into(), &mut Vec::new()),
        vec![button(Button::South)],
    );
    assert_eq!(ended.expect("no failure"), None);
    let pad = screen.controls().pad;
    assert_eq!(pad.of(Control::A), Some(Button::South));
}

#[test]
fn given_a_default_key_another_control_has_when_it_is_put_back_then_the_page_says_that_one_has_none()
 {
    let mut screen = page(A);
    press(
        &mut screen,
        &[
            KeyCode::Delete,
            KeyCode::Down,
            KeyCode::Enter,
            KeyCode::Char('x'),
        ],
    );
    press(&mut screen, &[KeyCode::Up, KeyCode::Backspace]);
    let note = "A: X, and so B: none".to_string();
    assert_eq!(said(&screen), Some(Message::Note(note)));
}

#[test]
fn given_a_wait_for_a_key_when_enter_still_repeats_then_it_is_not_taken() {
    let mut screen = page(A);
    press(&mut screen, &[KeyCode::Enter]);
    let mut repeat = KeyEvent::from(KeyCode::Enter);
    repeat.kind = KeyEventKind::Repeat;
    screen.handle(&Event::Key(repeat));
    assert_eq!(screen.controls(), Controls::default());
    assert!(screen.waits_for_key());
}

#[test]
fn given_the_loop_when_a_key_is_waited_for_then_the_terminal_reports_all_keys_until_it_came() {
    let mut screen = page(A);
    let mut asked = Vec::new();
    let codes = [KeyCode::Enter, KeyCode::Tab, KeyCode::Char('p')];
    let events = codes.map(key).into_iter().chain([ctrl('c')]).collect();
    run_script(&mut screen, Script(events, &mut asked), Vec::new()).expect("no failure");
    assert_eq!(asked, [true, false]);
}
