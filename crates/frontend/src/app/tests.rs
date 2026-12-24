// SPDX-License-Identifier: Apache-2.0
//! Tests of `app`.

use super::*;
use crate::net::settings::SettingsFile;
use crate::render::{Renderer, Snapshot};
use crate::transfer::{NoShm, Transfer};
use crossterm::event::{KeyEventState, MouseButton, MouseEvent, MouseEventKind};

fn size() -> TermSize {
    TermSize {
        cols: 120,
        rows: 50,
        cell_w: 10,
        cell_h: 20,
        px_known: true,
    }
}

fn key(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Event {
    Event::Key(KeyEvent {
        code,
        modifiers,
        kind,
        state: KeyEventState::NONE,
    })
}

fn press(code: KeyCode) -> Action {
    map_event(&key(code, KeyModifiers::NONE, KeyEventKind::Press))
}

#[test]
fn given_ctrl_c_or_ctrl_q_when_mapping_then_quit() {
    let ctrl = |c| key(KeyCode::Char(c), KeyModifiers::CONTROL, KeyEventKind::Press);
    assert_eq!(
        (map_event(&ctrl('c')), map_event(&ctrl('q'))),
        (Action::Quit, Action::Quit)
    );
}

#[test]
fn given_a_shifted_ctrl_q_when_mapping_then_quit() {
    let e = key(
        KeyCode::Char('Q'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        KeyEventKind::Press,
    );
    assert_eq!(map_event(&e), Action::Quit);
}

#[test]
fn given_q_or_esc_when_mapping_then_neither_quits() {
    let (q, esc) = (
        key(KeyCode::Char('q'), KeyModifiers::NONE, KeyEventKind::Press),
        key(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Press),
    );
    assert_eq!(
        (map_event(&q), map_event(&esc)),
        (
            Action::Key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            Action::Leave
        )
    );
}

#[test]
fn given_a_plain_c_or_a_ctrl_release_when_mapping_then_it_does_not_quit() {
    let release = key(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
        KeyEventKind::Release,
    );
    assert_eq!(
        (
            matches!(press(KeyCode::Char('c')), Action::Key(_)),
            matches!(map_event(&release), Action::Key(_))
        ),
        (true, true)
    );
}

#[test]
fn given_a_key_release_when_mapping_then_it_goes_to_the_keys() {
    let release = KeyEvent::new_with_kind(
        KeyCode::Char('x'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    );
    assert_eq!(map_event(&Event::Key(release)), Action::Key(release));
}

#[test]
fn given_focus_lost_or_gained_when_mapping_then_each_has_its_own_action() {
    assert_eq!(
        (map_event(&Event::FocusLost), map_event(&Event::FocusGained)),
        (Action::FocusLost, Action::FocusGained)
    );
}

/// An app that was asked to pause while the terminal is not focused (`--focus-pause`).
fn pausing_app() -> App {
    App::new(size()).with_focus_pause(true)
}

#[test]
fn given_a_new_app_when_asked_then_it_is_not_paused() {
    assert!(!pausing_app().paused());
}

#[test]
fn given_focus_lost_then_gained_when_applied_then_the_app_pauses_and_goes_on() {
    let mut app = pausing_app();
    app.apply(Action::FocusLost);
    let after_loss = app.paused();
    app.apply(Action::FocusGained);
    assert_eq!((after_loss, app.paused()), (true, false));
}

#[test]
fn given_focus_regained_when_it_is_lost_again_then_the_app_pauses_again() {
    let mut app = pausing_app();
    app.apply(Action::FocusLost);
    app.apply(Action::FocusGained);
    app.apply(Action::FocusLost);
    assert!(app.paused());
}

#[test]
fn given_a_paused_app_when_focus_is_lost_again_then_it_stays_paused() {
    let mut app = pausing_app();
    app.apply(Action::FocusLost);
    app.apply(Action::FocusLost);
    assert!(app.paused());
}

#[test]
fn given_a_focused_app_when_focus_is_gained_then_it_is_still_not_paused() {
    let mut app = pausing_app();
    app.apply(Action::FocusGained);
    assert!(!app.paused());
}

#[test]
fn given_a_focus_change_when_a_snapshot_is_filled_then_it_says_whether_the_run_is_paused() {
    let mut app = pausing_app();
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    let before = snapshot.paused;
    app.apply(Action::FocusLost);
    app.fill(&mut snapshot);
    let during = snapshot.paused;
    app.apply(Action::FocusGained);
    app.fill(&mut snapshot);
    assert_eq!((before, during, snapshot.paused), (false, true, false));
}

#[test]
fn given_an_app_not_asked_to_pause_when_focus_is_lost_then_it_is_not_paused() {
    let mut app = App::new(size());
    app.apply(Action::FocusLost);
    assert!(!app.paused());
}

#[test]
fn given_an_app_not_asked_to_pause_when_focus_is_lost_then_frames_still_run() {
    let mut app = App::new(size());
    app.apply(Action::FocusLost);
    app.step();
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    assert_eq!((app.paused(), snapshot.paused), (false, false));
}

#[test]
fn given_resize_event_when_mapping_then_resized() {
    assert_eq!(map_event(&Event::Resize(10, 10)), Action::Resized);
}

#[test]
fn given_mouse_event_when_mapping_then_it_goes_to_the_pen() {
    let e = MouseEvent {
        kind: MouseEventKind::Moved,
        column: 3,
        row: 4,
        modifiers: KeyModifiers::NONE,
    };
    assert_eq!(map_event(&Event::Mouse(e)), Action::Mouse(e));
}

#[test]
fn given_quit_action_when_applied_then_app_should_quit() {
    let mut app = App::new(size());
    app.apply(Action::Quit);
    assert!(app.should_quit());
}

#[test]
fn given_resized_action_when_applied_then_app_keeps_running() {
    let mut app = App::new(size());
    app.apply(Action::Resized);
    assert!(!app.should_quit());
}

// ------------------------------------------------------------------------------- save file

fn app_with_saved_machine(name: &str) -> (App, std::path::PathBuf) {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/smoke.nds"),
    )
    .expect("smoke ROM is built");
    let mut machine = crate::source::boot(rom).expect("valid header");
    machine
        .insert_save(ninge_core::cart::SaveType::Eeprom512, vec![0x21; 512])
        .expect("512 bytes fit");
    let path = std::env::temp_dir().join(format!("ninge-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let save = SaveFile::new(path.clone(), &machine);
    let app = App::new(size())
        .with_source(Source::Machine(Box::new(machine)))
        .with_save(Some(save));
    (app, path)
}

/// `n` frames of the app.
fn run_frames(app: &mut App, n: u32) {
    (0..n).for_each(|_| app.step());
}

#[test]
fn given_the_dummy_pattern_when_the_app_finishes_then_it_has_nothing_to_write() {
    assert!(App::new(size()).finish().is_ok());
}

#[test]
fn given_a_machine_whose_save_did_not_change_when_frames_run_and_the_app_finishes_then_no_file_is_written()
 {
    let (mut app, path) = app_with_saved_machine("unchanged.bin");
    run_frames(&mut app, crate::savefile::QUIET_FRAMES + 5);
    assert_eq!((app.finish().is_ok(), path.exists()), (true, false));
}

#[test]
fn given_a_machine_with_a_save_when_the_note_is_asked_then_it_names_the_chip() {
    let (app, path) = app_with_saved_machine("note.bin");
    assert_eq!(
        app.save_note(),
        Some(format!("save chip eeprom-512, file {}", path.display()))
    );
}

#[test]
fn given_the_dummy_pattern_when_the_note_is_asked_then_there_is_none() {
    assert_eq!(App::new(size()).save_note(), None);
}

#[test]
fn given_a_machine_and_a_clock_when_a_frame_runs_then_the_machine_got_the_clock_s_time() {
    let (app, path) = app_with_saved_machine("clock.bin");
    let mut app = app.with_clock(|| 123_456);
    run_frames(&mut app, 1);
    let latched = app.machine().map(|m| m.inspect().input().wall_time);
    let _ = std::fs::remove_file(path);
    assert_eq!(latched, Some(123_456));
}

// ------------------------------------------------------------- shutdown and unlit screens

/// An app running the poweroff ROM: its ARM7 shuts the console down (backlights off, bit 6).
fn poweroff_app() -> App {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testroms/build/poweroff.nds"),
    )
    .expect("poweroff ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    App::new(size()).with_source(Source::Machine(Box::new(machine)))
}

#[test]
fn given_an_app_with_a_thread_pool_when_frames_run_then_the_machine_state_equals_the_sequential_app()
 {
    let pool = crate::executor::FrameExecutor::with_threads(2).expect("a pool of two threads");
    // A fixed clock: the machine's clock chip reads the host's time, and two apps would otherwise
    // see different seconds.
    let mut pooled = poweroff_app().with_executor(pool).with_clock(|| 0);
    let mut plain = poweroff_app().with_clock(|| 0);
    run_frames(&mut pooled, 3);
    run_frames(&mut plain, 3);
    assert_eq!(
        pooled.machine().map(ninge_core::Machine::save_state),
        plain.machine().map(ninge_core::Machine::save_state)
    );
}

#[test]
fn given_a_lit_screen_when_choosing_the_pixels_then_they_are_unchanged() {
    let mut shown = Vec::new();
    show_pixels(&mut shown, &[1, 2, 0x00FF_FFFF], true);
    assert_eq!(shown, vec![1, 2, 0x00FF_FFFF]);
}

#[test]
fn given_an_unlit_screen_when_choosing_the_pixels_then_every_pixel_is_black_and_the_size_is_kept() {
    let mut shown = vec![9; 7];
    show_pixels(&mut shown, &[1, 2, 0x00FF_FFFF], false);
    assert_eq!(shown, vec![0, 0, 0]);
}

#[test]
fn given_the_dummy_pattern_when_frames_run_then_the_app_does_not_quit_by_itself() {
    let mut app = App::new(size());
    run_frames(&mut app, 3);
    assert!(!app.should_quit());
}

#[test]
fn given_a_program_that_has_not_shut_down_when_a_frame_runs_then_the_app_does_not_quit() {
    let (mut app, path) = app_with_saved_machine("running.bin");
    run_frames(&mut app, 2);
    let _ = std::fs::remove_file(path);
    assert!(!app.should_quit());
}

#[test]
fn given_a_program_that_shuts_the_console_down_when_a_frame_runs_then_the_app_quits() {
    let mut app = poweroff_app();
    run_frames(&mut app, 1);
    assert!(app.should_quit());
}

/// An app running the poweroff ROM with a save file, whose save memory counts as changed (a
/// savestate load raises the generation), so a `finish` has something to write.
fn poweroff_app_with_changed_save(name: &str) -> (App, std::path::PathBuf) {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testroms/build/poweroff.nds"),
    )
    .expect("poweroff ROM is built");
    let mut machine = crate::source::boot(rom).expect("valid header");
    machine
        .insert_save(ninge_core::cart::SaveType::Eeprom512, vec![0x21; 512])
        .expect("512 bytes fit");
    let path = std::env::temp_dir().join(format!("ninge-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let save = SaveFile::new(path.clone(), &machine);
    let state = machine.save_state();
    machine.load_state(&state).expect("own state loads");
    let app = App::new(size())
        .with_source(Source::Machine(Box::new(machine)))
        .with_save(Some(save));
    (app, path)
}

#[test]
fn given_a_shut_down_machine_with_changed_save_memory_when_the_app_finishes_then_the_save_file_holds_it()
 {
    let (mut app, path) = poweroff_app_with_changed_save("poweroff.sav");
    run_frames(&mut app, 1);
    let quit = app.should_quit();
    let finished = app.finish();
    let written = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        (quit, finished.is_ok(), written),
        (true, true, Some(vec![0x21; 512]))
    );
}

#[test]
fn given_a_shut_down_machine_with_unlit_screens_when_graphics_are_taken_then_both_images_are_still_placed()
 {
    let mut app = poweroff_app();
    run_frames(&mut app, 1);
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    let mut renderer = Renderer::new(NoShm, Transfer::Direct { reason: None });
    let out = String::from_utf8_lossy(&renderer.graphics(&snapshot)).into_owned();
    assert_eq!((out.contains("i=1"), out.contains("i=2")), (true, true));
}

/// How many pixels of each screen the app would send that are not black.
fn lit_pixel_counts(app: &App) -> (usize, usize) {
    let mut shown = Snapshot::default();
    app.fill(&mut shown);
    (
        shown.top.iter().filter(|&&p| p != 0).count(),
        shown.bottom.iter().filter(|&&p| p != 0).count(),
    )
}

#[test]
fn given_a_machine_with_both_backlights_off_when_the_screens_are_taken_then_no_pixel_is_lit() {
    let mut app = poweroff_app();
    run_frames(&mut app, 1);
    assert_eq!(lit_pixel_counts(&app), (0, 0));
}

// ----------------------------------------------------------------------------------- keys

/// An app running the smoke ROM, on a terminal that reports key release or not.
fn smoke_app(release_reported: bool) -> App {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/smoke.nds"),
    )
    .expect("smoke ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    App::new(size())
        .with_key_release(release_reported)
        .with_source(Source::Machine(Box::new(machine)))
}

fn key_action(code: KeyCode, kind: KeyEventKind) -> Action {
    map_event(&key(code, KeyModifiers::NONE, kind))
}

#[test]
fn given_a_held_key_when_a_frame_runs_then_the_machine_gets_its_button() {
    let mut app = smoke_app(true);
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Press));
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(input.buttons, ninge_core::Buttons::A);
}

#[test]
fn given_a_released_key_when_a_frame_runs_then_the_machine_gets_no_button() {
    let mut app = smoke_app(true);
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Press));
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Release));
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(input.buttons, ninge_core::Buttons::empty());
}

#[test]
fn given_focus_lost_when_a_frame_runs_then_the_machine_gets_no_button() {
    let mut app = smoke_app(true);
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Press));
    app.apply(Action::FocusLost);
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(input.buttons, ninge_core::Buttons::empty());
}

#[test]
fn given_the_microphone_and_lid_keys_when_a_frame_runs_then_the_machine_gets_them() {
    let mut app = smoke_app(true);
    app.apply(key_action(KeyCode::Char('m'), KeyEventKind::Press));
    app.apply(key_action(KeyCode::Char('`'), KeyEventKind::Press));
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!((input.mic, input.hinge_closed), (true, true));
}

#[test]
fn given_a_press_without_release_reports_when_frames_run_then_the_button_lasts_the_fixed_count() {
    let mut app = smoke_app(false);
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Press));
    let held: Vec<bool> = (0..=crate::input::FALLBACK_HOLD_FRAMES)
        .map(|_| {
            app.step();
            app.machine().expect("a machine").inspect().input().buttons == ninge_core::Buttons::A
        })
        .collect();
    let mut expected = vec![true; usize::from(crate::input::FALLBACK_HOLD_FRAMES)];
    expected.push(false);
    assert_eq!(held, expected);
}

// ---------------------------------------------------------------------------------- mouse

fn mouse_at(kind: MouseEventKind, column: u16, row: u16) -> Action {
    Action::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

/// The cell at the middle of the bottom screen of `app`.
fn bottom_centre(app: &App) -> (u16, u16) {
    let b = app.areas().expect("fits").bottom;
    (b.x + b.width / 2, b.y + b.height / 2)
}

/// The panel point the machine was given on the last frame.
fn machine_touch(app: &App) -> Option<ninge_core::Touch> {
    app.machine().expect("a machine").inspect().input().touch
}

#[test]
fn given_a_left_press_on_the_bottom_screen_when_a_frame_runs_then_the_machine_is_touched() {
    let mut app = smoke_app(true);
    let (c, r) = bottom_centre(&app);
    app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), c, r));
    app.step();
    assert!(machine_touch(&app).is_some());
}

#[test]
fn given_a_left_press_on_the_top_screen_when_a_frame_runs_then_the_machine_is_not_touched() {
    let mut app = smoke_app(true);
    let top = app.areas().expect("fits").top;
    app.apply(mouse_at(
        MouseEventKind::Down(MouseButton::Left),
        top.x,
        top.y,
    ));
    app.step();
    assert_eq!(machine_touch(&app), None);
}

#[test]
fn given_a_release_when_a_frame_runs_then_the_machine_is_not_touched() {
    let mut app = smoke_app(true);
    let (c, r) = bottom_centre(&app);
    app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), c, r));
    app.apply(mouse_at(MouseEventKind::Up(MouseButton::Left), c, r));
    app.step();
    assert_eq!(machine_touch(&app), None);
}

#[test]
fn given_focus_lost_or_a_resize_when_a_frame_runs_then_the_pen_is_up() {
    let touched_after = |action: fn(&mut App)| {
        let mut app = smoke_app(true);
        let (c, r) = bottom_centre(&app);
        app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), c, r));
        action(&mut app);
        app.step();
        machine_touch(&app)
    };
    assert_eq!(
        (
            touched_after(|app| app.apply(Action::FocusLost)),
            touched_after(|app| app.resize(size()))
        ),
        (None, None)
    );
}

#[test]
fn given_the_cell_unit_when_the_first_cell_is_pressed_then_the_point_is_the_cell_centre() {
    let mut app = smoke_app(true).with_mouse_unit(Unit::Cells);
    let b = app.areas().expect("fits").bottom;
    app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), b.x, b.y));
    app.step();
    let want = crate::pen::touch_at(
        b.x,
        b.y,
        &Target {
            unit: Unit::Cells,
            bottom: b,
            cell: (size().cell_w, size().cell_h),
        },
    );
    assert_eq!(machine_touch(&app), want);
}

#[test]
fn given_a_terminal_too_small_when_a_mouse_report_arrives_then_the_pen_stays_up() {
    let mut app = App::new(TermSize {
        cols: 2,
        rows: 1,
        ..size()
    });
    app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), 0, 0));
    assert_eq!(app.pen.touch(), None);
}

// -------------------------------------------------------------------------------- cursor

fn char_key(c: char, kind: KeyEventKind) -> Action {
    key_action(KeyCode::Char(c), kind)
}

fn tab_key() -> Action {
    key_action(KeyCode::Tab, KeyEventKind::Press)
}

#[test]
fn given_cursor_mode_and_space_when_a_frame_runs_then_the_machine_is_touched_at_the_centre() {
    let mut app = smoke_app(true);
    app.apply(tab_key());
    app.apply(char_key(' ', KeyEventKind::Press));
    app.step();
    assert_eq!(
        machine_touch(&app),
        Some(ninge_core::Touch { x: 128, y: 96 })
    );
}

#[test]
fn given_cursor_mode_off_when_space_is_pressed_then_the_machine_is_not_touched() {
    let mut app = smoke_app(true);
    app.apply(char_key(' ', KeyEventKind::Press));
    app.step();
    assert_eq!(machine_touch(&app), None);
}

#[test]
fn given_the_mouse_pen_down_and_the_cursor_touching_when_a_frame_runs_then_the_mouse_wins() {
    let mut app = smoke_app(true);
    app.apply(tab_key());
    app.apply(char_key(' ', KeyEventKind::Press));
    let b = app.areas().expect("fits").bottom;
    app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), b.x, b.y));
    app.step();
    assert_ne!(
        machine_touch(&app),
        Some(ninge_core::Touch { x: 128, y: 96 })
    );
}

#[test]
fn given_the_mouse_pen_up_and_the_cursor_touching_when_a_frame_runs_then_the_cursor_touches() {
    let mut app = smoke_app(true);
    app.apply(tab_key());
    app.apply(char_key(' ', KeyEventKind::Press));
    let b = app.areas().expect("fits").bottom;
    app.apply(mouse_at(MouseEventKind::Down(MouseButton::Left), b.x, b.y));
    app.apply(mouse_at(MouseEventKind::Up(MouseButton::Left), b.x, b.y));
    app.step();
    assert_eq!(
        machine_touch(&app),
        Some(ninge_core::Touch { x: 128, y: 96 })
    );
}

#[test]
fn given_a_game_key_in_cursor_mode_when_a_frame_runs_then_the_button_is_still_held() {
    let mut app = smoke_app(true);
    app.apply(tab_key());
    app.apply(char_key('x', KeyEventKind::Press));
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(input.buttons, ninge_core::Buttons::A);
}

/// The bottom image's pixels of the pattern as the app sends them, with or without the cursor:
/// the number of pixels that differ.
fn crosshair_pixels(app: &mut App) -> usize {
    let plain = dummy_frame(0, 1);
    let mut shown = Snapshot::default();
    app.fill(&mut shown);
    plain
        .iter()
        .zip(&shown.bottom)
        .filter(|(a, b)| a != b)
        .count()
}

#[test]
fn given_cursor_mode_off_when_the_bottom_screen_is_made_then_no_pixel_changes() {
    assert_eq!(crosshair_pixels(&mut App::new(size())), 0);
}

#[test]
fn given_cursor_mode_on_when_the_bottom_screen_is_made_then_the_crosshair_is_drawn() {
    let mut app = App::new(size());
    app.apply(tab_key());
    assert_eq!(crosshair_pixels(&mut app), 13);
}

#[test]
fn given_cursor_mode_on_when_the_top_screen_is_made_then_it_is_unchanged() {
    let mut app = App::new(size());
    app.apply(tab_key());
    let mut shown = Snapshot::default();
    app.fill(&mut shown);
    assert_eq!(shown.top, dummy_frame(0, 0));
}

// -------------------------------------------------------------------------------- gamepad

#[test]
fn given_a_pad_button_and_a_key_when_a_frame_runs_then_the_machine_gets_both_or_ed() {
    let mut app = smoke_app(true).with_gamepads(true, 1);
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Press));
    app.apply_pad(PadEvent::Button(gilrs::Button::South, true));
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(
        input.buttons,
        ninge_core::Buttons::A | ninge_core::Buttons::B
    );
}

#[test]
fn given_the_same_button_on_pad_and_keyboard_when_the_key_is_released_then_the_pad_still_holds_it()
{
    let mut app = smoke_app(true).with_gamepads(true, 1);
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Press));
    app.apply_pad(PadEvent::Button(gilrs::Button::East, true));
    app.apply(key_action(KeyCode::Char('x'), KeyEventKind::Release));
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(input.buttons, ninge_core::Buttons::A);
}

#[test]
fn given_the_users_own_controls_when_pressed_then_the_machine_gets_what_they_stand_for() {
    let mut own = Controls::default();
    own.keys.set(Control::Y, Some(KeyCode::Char('p')));
    own.pad.set(Control::Lid, Some(gilrs::Button::East));
    own.pad.set(Control::Mic, Some(gilrs::Button::South));
    // The keys keep them however the terminal reports a release.
    let mut app = smoke_app(true).with_controls(own).with_key_release(true);
    app.apply(key_action(KeyCode::Char('p'), KeyEventKind::Press));
    app.apply_pad(PadEvent::Button(gilrs::Button::East, true));
    app.apply_pad(PadEvent::Button(gilrs::Button::South, true));
    app.step();
    let first = app.machine().expect("a machine").inspect().input();
    app.apply_pad(PadEvent::Button(gilrs::Button::East, false));
    app.apply_pad(PadEvent::Button(gilrs::Button::East, true));
    app.step();
    let second = app.machine().expect("a machine").inspect().input();
    assert_eq!(first.buttons, ninge_core::Buttons::Y);
    assert_eq!((first.mic, first.hinge_closed), (true, true));
    assert!(!second.hinge_closed);
}

#[test]
fn given_a_held_pad_button_when_focus_is_lost_then_the_machine_gets_no_button() {
    let mut app = smoke_app(true).with_gamepads(true, 1);
    app.apply_pad(PadEvent::Button(gilrs::Button::East, true));
    app.apply(Action::FocusLost);
    app.step();
    let input = app.machine().expect("a machine").inspect().input();
    assert_eq!(input.buttons, ninge_core::Buttons::empty());
}

#[test]
fn given_a_rom_when_a_frame_runs_then_the_frame_took_263_lines_of_machine_time() {
    let mut app = smoke_app(true);
    app.step();
    assert_eq!(app.frame_cycles().map(|cycles| cycles / 4_260), Some(263));
}

#[test]
fn given_no_rom_when_a_frame_runs_then_no_machine_time_passed() {
    let mut app = App::new(size());
    app.step();
    assert_eq!(app.frame_cycles(), None);
}

#[test]
fn given_no_rom_when_a_frame_runs_then_there_is_no_audio() {
    let mut app = App::new(size());
    app.step();
    assert_eq!(app.audio(), &[] as &[i16]);
}

#[test]
fn given_a_machine_when_a_frame_runs_then_the_audio_is_that_frames_samples() {
    let mut app = smoke_app(true);
    app.step();
    // One pair per 2048 master cycles of a 1,120,380-cycle frame: 547 or 548 pairs.
    let pairs = app.audio().len() / 2;
    assert_eq!(
        (
            (547..=548).contains(&pairs),
            Some(app.audio()) == app.machine().map(ninge_core::Machine::audio)
        ),
        (true, true)
    );
}

// ------------------------------------------------------------- recording

/// A writer whose bytes the test can read after the recorder owns it.
#[derive(Clone, Default)]
struct SharedBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for SharedBuf {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .expect("not poisoned")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An app on the smoke ROM that records to the returned buffer, with a fixed clock.
fn recording_app() -> (App, SharedBuf) {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/smoke.nds"),
    )
    .expect("smoke ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    let buffer = SharedBuf::default();
    let recorder = Recorder::begin(
        Box::new(buffer.clone()),
        std::path::PathBuf::from("run.ninput"),
        &machine,
    )
    .expect("header");
    let app = App::new(size())
        .with_clock(|| 789_012_345)
        .with_source(Source::Machine(Box::new(machine)))
        .with_recorder(Some(recorder));
    (app, buffer)
}

/// Runs `n` frames and returns the input the machine latched for each.
fn latched_inputs(app: &mut App, n: u32) -> Vec<Input> {
    (0..n)
        .map(|_| {
            app.step();
            app.machine().expect("a machine").inspect().input()
        })
        .collect()
}

#[test]
fn given_keys_held_and_a_clock_when_frames_run_then_the_log_holds_what_run_frame_received() {
    let (mut app, buffer) = recording_app();
    app.apply(press(KeyCode::Enter));
    app.apply(press(KeyCode::Right));
    let latched = latched_inputs(&mut app, 8);
    let text = String::from_utf8(buffer.0.lock().expect("not poisoned").clone()).expect("utf-8");
    assert_eq!(
        ninge_core::input_log::parse(&text)
            .expect("a valid log")
            .frames,
        latched
    );
}

#[test]
fn given_keys_held_for_a_while_when_frames_run_then_the_recorded_buttons_change_when_the_hold_ends()
{
    let (mut app, buffer) = recording_app();
    app.apply(press(KeyCode::Enter));
    let latched = latched_inputs(&mut app, crate::input::FALLBACK_HOLD_FRAMES as u32 + 2);
    let text = String::from_utf8(buffer.0.lock().expect("not poisoned").clone()).expect("utf-8");
    let recorded = ninge_core::input_log::parse(&text).expect("valid").frames;
    assert_eq!(
        (
            recorded.first().map(|i| i.buttons),
            recorded.last().map(|i| i.buttons)
        ),
        (
            Some(ninge_core::Buttons::START),
            Some(ninge_core::Buttons::empty())
        )
    );
    assert_eq!(recorded, latched);
}

#[test]
fn given_a_recording_app_when_a_frame_runs_then_the_clock_s_time_is_in_the_log() {
    let (mut app, buffer) = recording_app();
    run_frames(&mut app, 1);
    let text = String::from_utf8(buffer.0.lock().expect("not poisoned").clone()).expect("utf-8");
    assert!(text.ends_with("f=1 wall=789012345\n"));
}

#[test]
fn given_a_recording_app_when_asked_for_the_note_then_it_says_how_many_frames_were_recorded() {
    let (mut app, _) = recording_app();
    run_frames(&mut app, 3);
    assert_eq!(
        app.recording_note(),
        Some("recorded 3 frames to run.ninput".to_string())
    );
}

#[test]
fn given_an_app_that_is_not_recording_when_asked_for_the_note_then_there_is_none() {
    assert_eq!(App::new(size()).recording_note(), None);
}

#[test]
fn given_the_dummy_pattern_with_a_recorder_when_frames_run_then_no_frame_is_recorded() {
    let (machine_app, _) = recording_app();
    let recorder = machine_app.recorder;
    let mut app = App::new(size()).with_recorder(recorder);
    run_frames(&mut app, 2);
    assert_eq!(
        app.recording_note(),
        Some("recorded 0 frames to run.ninput".to_string())
    );
}

// -------------------------------------------------------------------------- the debugger

#[test]
fn given_a_break_action_when_applied_then_the_run_is_stopped_and_not_paused() {
    let mut app = App::new(size());
    app.apply(Action::Break);
    assert_eq!(
        (app.broken(), app.stopped(), app.paused()),
        (true, true, false)
    );
}

#[test]
fn given_a_broken_run_when_resumed_then_it_is_no_longer_stopped() {
    let mut app = App::new(size());
    app.apply(Action::Break);
    app.apply(Action::Resume);
    assert_eq!((app.broken(), app.stopped()), (false, false));
}

#[test]
fn given_a_focus_pause_when_the_focus_is_lost_then_the_run_is_stopped_but_not_broken() {
    let mut app = App::new(size()).with_focus_pause(true);
    app.apply(Action::FocusLost);
    assert_eq!((app.broken(), app.stopped()), (false, true));
}

#[test]
fn given_a_next_panel_action_when_applied_then_the_disassembly_has_the_focus() {
    let mut app = App::new(size());
    app.apply(Action::NextPanel);
    assert_eq!(app.panel().panel, crate::debugger::Panel::Disassembly);
}

#[test]
fn given_the_disassembly_focus_when_scrolled_and_recentered_then_the_scroll_follows_the_actions() {
    let mut app = App::new(size());
    app.apply(Action::NextPanel);
    app.apply(Action::Scroll(5));
    let scrolled = app.panel().scroll;
    app.apply(Action::Recenter);
    assert_eq!((scrolled, app.panel().scroll), (5, 0));
}

#[test]
fn given_a_machine_and_a_break_when_filled_then_the_snapshot_carries_the_debug_view() {
    let mut app = smoke_app(true);
    app.apply(Action::Break);
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    assert_eq!(
        (
            snapshot.debug.broken,
            snapshot.debug.present,
            snapshot.debug.disasm.lines.is_empty()
        ),
        (true, true, false)
    );
}

#[test]
fn given_a_terminal_with_no_room_when_filled_then_the_debug_view_is_not_filled() {
    let mut app = smoke_app(true);
    app.resize(TermSize {
        cols: 1,
        rows: 1,
        cell_w: 10,
        cell_h: 20,
        px_known: true,
    });
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    assert_eq!(
        (
            app.areas().is_none(),
            snapshot.debug.present,
            snapshot.debug.disasm.lines.len()
        ),
        (true, true, 0)
    );
}

fn ctrl_key(code: KeyCode) -> Action {
    map_event(&key(code, KeyModifiers::CONTROL, KeyEventKind::Press))
}

fn released(code: KeyCode) -> Action {
    map_event(&key(code, KeyModifiers::NONE, KeyEventKind::Release))
}

#[test]
fn given_the_debugger_keys_when_pressed_then_each_is_its_action() {
    assert_eq!(
        [
            press(KeyCode::Char('f')),
            press(KeyCode::Char('v')),
            press(KeyCode::PageUp),
            press(KeyCode::PageDown),
            press(KeyCode::Home)
        ],
        [
            Action::NextPanel,
            Action::CycleLower,
            Action::Scroll(-PAGE_LINES),
            Action::Scroll(PAGE_LINES),
            Action::Recenter
        ]
    );
}

#[test]
fn given_a_held_page_key_when_it_repeats_then_it_scrolls_again() {
    let repeat = map_event(&key(
        KeyCode::PageDown,
        KeyModifiers::NONE,
        KeyEventKind::Repeat,
    ));
    assert_eq!(repeat, Action::Scroll(PAGE_LINES));
}

#[test]
fn given_the_release_of_a_debugger_key_when_mapped_then_it_is_not_an_action() {
    assert_eq!(
        (
            matches!(released(KeyCode::Char('v')), Action::Key(_)),
            matches!(released(KeyCode::PageUp), Action::Key(_))
        ),
        (true, true)
    );
}

#[test]
fn given_a_debugger_key_with_alt_or_super_when_pressed_then_it_is_a_plain_key() {
    let with = |code, modifiers| map_event(&key(code, modifiers, KeyEventKind::Press));
    assert_eq!(
        [
            with(KeyCode::Char('f'), KeyModifiers::ALT),
            with(KeyCode::Char('v'), KeyModifiers::SUPER),
            with(KeyCode::PageUp, KeyModifiers::ALT)
        ]
        .map(|action| matches!(action, Action::Key(_))),
        [true, true, true]
    );
}

#[test]
fn given_a_debugger_letter_with_control_when_pressed_then_it_is_a_plain_key() {
    assert_eq!(
        (
            matches!(ctrl_key(KeyCode::Char('f')), Action::Key(_)),
            matches!(ctrl_key(KeyCode::Char('v')), Action::Key(_))
        ),
        (true, true)
    );
}

#[test]
fn given_a_console_key_when_pressed_then_it_is_still_a_console_key() {
    assert_eq!(
        (
            matches!(press(KeyCode::Char('x')), Action::Key(_)),
            matches!(press(KeyCode::Tab), Action::Key(_))
        ),
        (true, true)
    );
}

#[test]
fn given_the_cycle_lower_action_when_applied_then_the_lower_slot_shows_the_commands() {
    let mut app = App::new(size());
    app.apply(Action::CycleLower);
    assert_eq!(app.panel().lower, crate::debugger::Panel::GxCommands);
}

#[test]
fn given_the_command_panel_when_filled_then_only_its_view_is_filled_and_not_the_disassembly() {
    let mut app = App::new(size());
    app.apply(Action::CycleLower);
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    assert_eq!(snapshot.debug.disasm.lines.len(), 0);
}

#[test]
fn given_the_cycle_lower_action_applied_three_times_when_filled_then_the_disassembly_is_back() {
    let mut app = App::new(size());
    app.apply(Action::CycleLower);
    app.apply(Action::CycleLower);
    app.apply(Action::CycleLower);
    assert_eq!(app.panel().lower, crate::debugger::Panel::Disassembly);
}

#[test]
fn given_the_wireframe_when_filled_then_the_disassembly_and_the_commands_are_not() {
    let mut app = App::new(size());
    app.apply(Action::CycleLower);
    app.apply(Action::CycleLower);
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    assert_eq!(
        (
            snapshot.debug.disasm.lines.len(),
            snapshot.debug.gx_commands.lines.len()
        ),
        (0, 0)
    );
}

/// An app on the `gxpoly` ROM after 4 frames, with the focus on the command list.
fn gx_list_app() -> App {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testroms/build/gxpoly.nds"),
    )
    .expect("gxpoly ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    let mut app = App::new(size()).with_source(Source::Machine(Box::new(machine)));
    (0..4).for_each(|_| app.step());
    app.apply(Action::CycleLower);
    app.apply(Action::NextPanel);
    app
}

fn scrolled_gx_app(rows: &[i32]) -> i32 {
    let mut app = gx_list_app();
    rows.iter().for_each(|&r| app.apply(Action::Scroll(r)));
    app.panel().gx_scroll
}

#[test]
fn given_a_scroll_far_past_the_end_when_scrolled_back_up_then_the_list_moves_at_once() {
    let end = scrolled_gx_app(&[1_000_000]);
    let back = scrolled_gx_app(&[1_000_000, -PAGE_LINES]);
    assert_eq!(back, end - PAGE_LINES);
}

#[test]
fn given_a_scroll_far_past_the_end_when_applied_then_it_stops_at_the_last_command() {
    let end = scrolled_gx_app(&[1_000_000]);
    let once_more = scrolled_gx_app(&[1_000_000, 1_000_000]);
    assert_eq!((end > 100, once_more), (true, end));
}

#[test]
fn given_a_scroll_left_above_a_shrunk_list_when_scrolled_up_then_the_list_moves_from_the_last_command()
 {
    let mut app = gx_list_app();
    // As if the last frame had a longer list: the scroll is far past this frame's last command.
    app.panel.gx_scroll = 1_000_000;
    app.apply(Action::Scroll(-PAGE_LINES));
    let last = scrolled_gx_app(&[1_000_000]);
    assert_eq!(app.panel().gx_scroll, last - PAGE_LINES);
}

// ----------------------------------------------------------------------------------- network

/// A network that sends one short frame each time, and has one connection and two ports open.
struct Chatty;

impl crate::net::Network for Chatty {
    fn exchange(&mut self, _: &[Vec<u8>]) -> Vec<Vec<u8>> {
        vec![vec![0xAB; 14]]
    }

    fn open(&self) -> (usize, usize) {
        (1, 2)
    }
}

/// An app on the smoke ROM with a network, and the snapshot after a frame.
fn chatty_app(access_point: bool) -> (App, Snapshot) {
    let (mut app, _) = recording_app();
    if let Source::Machine(machine) = &mut app.source {
        machine.set_access_point(access_point);
    }
    let mut app = app.with_network(Some(Online {
        network: Box::new(Chatty),
        settings: None,
    }));
    let mut snapshot = Snapshot::default();
    app.step();
    app.fill(&mut snapshot);
    (app, snapshot)
}

#[test]
fn given_a_network_when_a_frame_is_filled_then_the_snapshot_has_its_status() {
    let expected = Status {
        station: ninge_core::Station::Unknown,
        open: 3,
    };
    assert_eq!(chatty_app(true).1.network, Some(expected));
    assert_eq!(chatty_app(false).1.network, None);
}

/// An app whose machine has network settings that the returned file does not have.
fn app_with_changed_settings(name: &str) -> (App, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!("ninge-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let (app, _) = recording_app();
    let settings = SettingsFile::behind(path.clone(), app.machine().expect("a ROM runs"));
    let app = app.with_network(Some(Online {
        network: Box::new(Chatty),
        settings: Some(settings),
    }));
    (app, path)
}

/// The length of the file at `path`, which it removes; `None` without one.
fn take_length(path: &std::path::Path) -> Option<usize> {
    let kept = std::fs::read(path).ok()?;
    let _ = std::fs::remove_file(path);
    Some(kept.len())
}

#[test]
fn given_changed_network_settings_when_the_app_finishes_then_their_file_has_them() {
    let (mut app, path) = app_with_changed_settings("net-end.bin");
    assert!(app.finish().is_ok());
    assert_eq!(take_length(&path), Some(1030));
}

#[test]
fn given_changed_network_settings_when_frames_run_for_a_second_then_their_file_has_them() {
    let (mut app, path) = app_with_changed_settings("net-quiet.bin");
    run_frames(&mut app, crate::savefile::QUIET_FRAMES + 2);
    assert_eq!(take_length(&path), Some(1030));
}

#[test]
fn given_the_volumes_keys_when_mapping_then_a_press_or_a_repeat_changes_it_and_a_chord_does_not() {
    let map = |c, modifiers, kind| map_event(&key(KeyCode::Char(c), modifiers, kind));
    let (none, shift) = (KeyModifiers::NONE, KeyModifiers::SHIFT);
    let changes = [
        map('-', none, KeyEventKind::Press),
        map('=', none, KeyEventKind::Repeat),
        map('+', shift, KeyEventKind::Press),
    ];
    let others = [
        map('-', none, KeyEventKind::Release),
        map('-', KeyModifiers::CONTROL, KeyEventKind::Press),
    ];
    assert_eq!(changes, [-5, 5, 5].map(Action::Volume));
    assert!(others.iter().all(|action| matches!(action, Action::Key(_))));
}

// -------------------------------------------------------------------------------- speed

/// The speeds in percent after each of `keys` is pressed and let go.
fn speeds_after(app: &mut App, keys: &str) -> Vec<u32> {
    keys.chars()
        .map(|c| {
            app.apply(key_action(KeyCode::Char(c), KeyEventKind::Press));
            app.apply(key_action(KeyCode::Char(c), KeyEventKind::Release));
            app.speed().percent()
        })
        .collect()
}

#[test]
fn given_the_speed_keys_when_pressed_then_the_speed_steps_and_fast_forward_goes_back_and_forth() {
    let mut app = App::new(size()).with_key_release(true);
    assert_eq!(speeds_after(&mut app, "\\\\]"), [200, 100, 150]);
    assert_eq!(speeds_after(&mut app, "\\\\["), [100, 150, 100]);
    // Slow motion is a speed to come back to as well.
    assert_eq!(speeds_after(&mut app, "[\\\\"), [50, 100, 50]);
}

#[test]
fn given_a_button_for_fast_forward_when_it_goes_down_then_the_snapshot_has_the_speed() {
    let mut own = Controls::default();
    own.pad
        .set(Control::FastForward, Some(gilrs::Button::RightTrigger2));
    let mut app = App::new(size()).with_controls(own);
    app.apply_pad(PadEvent::Button(gilrs::Button::RightTrigger2, true));
    app.apply_pad(PadEvent::Button(gilrs::Button::RightTrigger2, false));
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    assert_eq!(snapshot.game_speed, GameSpeed::DOUBLE);
}

/// How many frames the panel says the volume for after a change once `keys` were pressed.
fn frames_volume_is_shown(keys: &str) -> usize {
    let mut app = App::new(size()).with_key_release(true);
    speeds_after(&mut app, keys);
    app.apply(press(KeyCode::Char('-')));
    let mut snapshot = Snapshot::default();
    (0..1_000)
        .take_while(|_| {
            app.fill(&mut snapshot);
            app.step();
            snapshot.volume.is_some()
        })
        .count()
}

#[test]
fn given_a_speed_when_the_volume_changes_then_the_panel_says_it_for_as_long_as_at_the_normal_one() {
    let frames = ["", "\\", "["].map(frames_volume_is_shown);
    assert_eq!(frames, [120, 240, 60]);
}

// -------------------------------------------------------------------------------- leaving

/// Whether an app has ended, and whether for the start screen, after `actions`.
fn ended_after(actions: &[Action]) -> (bool, bool) {
    let mut app = App::new(size());
    actions.iter().for_each(|action| app.apply(*action));
    (app.should_quit(), app.to_start_screen())
}

#[test]
fn given_a_run_when_esc_is_pressed_once_or_twice_then_only_the_second_leaves_for_the_start_screen()
{
    let once = ended_after(&[Action::Leave]);
    let twice = ended_after(&[Action::Leave, Action::Leave]);
    assert_eq!((once, twice), ((false, false), (true, true)));
}

#[test]
fn given_a_quit_key_when_esc_came_before_it_then_ninge_ends_and_does_not_go_to_the_start_screen() {
    let asked = ended_after(&[Action::Leave, Action::Quit]);
    let left = ended_after(&[Action::Leave, Action::Leave, Action::Quit]);
    assert_eq!((asked, left), ((true, false), (true, false)));
}

#[test]
fn given_esc_held_or_let_go_or_in_a_chord_when_mapping_then_it_does_not_leave() {
    let events = [
        key(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Repeat),
        key(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Release),
        key(KeyCode::Esc, KeyModifiers::ALT, KeyEventKind::Press),
    ];
    let leaves = events.map(|event| map_event(&event) == Action::Leave);
    assert_eq!(leaves, [false; 3]);
}

/// How many frames an app goes on asking for the second Esc once `keys` were pressed.
fn frames_leaving_is_asked(keys: &str) -> usize {
    let mut app = App::new(size()).with_key_release(true);
    speeds_after(&mut app, keys);
    app.apply(Action::Leave);
    let mut snapshot = Snapshot::default();
    (0..1_000)
        .take_while(|_| {
            app.fill(&mut snapshot);
            app.step();
            snapshot.leave_asked
        })
        .count()
}

#[test]
fn given_a_speed_when_esc_is_pressed_then_the_second_is_asked_for_as_long_as_at_the_normal_one() {
    // Three seconds of frames of 16.7 ms, half of that and twice that.
    let frames = ["", "\\", "["].map(frames_leaving_is_asked);
    assert_eq!(frames, [180, 359, 90]);
}

#[test]
fn given_an_esc_long_ago_when_it_is_pressed_again_then_it_only_asks_again() {
    let mut app = App::new(size());
    app.apply(Action::Leave);
    run_frames(&mut app, 180);
    app.apply(Action::Leave);
    assert!(!app.should_quit());
}

#[test]
fn given_a_stopped_run_when_three_seconds_pass_after_an_esc_then_the_panel_changes_and_it_is_over()
{
    let mut app = App::new(size());
    app.apply(Action::Leave);
    let changed = [2_900, 100, 100].map(|ms| app.wait(Duration::from_millis(ms)));
    app.apply(Action::Leave);
    assert_eq!((changed, app.should_quit()), ([false, true, false], false));
}
