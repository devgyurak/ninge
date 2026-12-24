// SPDX-License-Identifier: Apache-2.0
//! Tests of the start screen: what the keys and a dropped file do to it, and its loop.

use super::*;
use crate::layout::TermSize;
use ratatui::backend::TestBackend;
use std::collections::VecDeque;
use std::io;

mod controls;
mod dropped;
mod edit;
mod view;

/// A disk with a ROM or save wherever its name says so, and a folder.
fn disk(path: &Path) -> Found {
    let is_folder = path == Path::new("/roms");
    let one_name = !path.to_string_lossy().contains(' ');
    let is_file = path.starts_with("/roms") && path.extension().is_some() && one_name;
    match (is_folder, is_file) {
        (true, _) => Found::Folder,
        (_, true) => Found::File(2048),
        _ => Found::Nothing,
    }
}

fn recent(rom: &str, save: Option<&str>) -> Recent {
    Recent {
        rom: PathBuf::from(rom),
        save: save.map(PathBuf::from),
        save_type: None,
    }
}

/// A screen that remembers nothing.
fn fresh() -> StartScreen {
    with(&Remembered::default())
}

fn with(remembered: &Remembered) -> StartScreen {
    StartScreen::new(
        Options::default(),
        remembered,
        Some(PathBuf::from("/home/a")),
        disk,
    )
}

/// A screen that remembers two programs, the first with a save of its own.
fn with_two() -> StartScreen {
    with(&Remembered {
        recent: vec![
            recent("/roms/one.nds", Some("/roms/other.sav")),
            recent("/roms/two.nds", None),
        ],
        ..Remembered::default()
    })
}

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(c: char) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
}

/// Presses `codes` in turn and returns what the last led to.
fn press(screen: &mut StartScreen, codes: &[KeyCode]) -> Next {
    codes
        .iter()
        .map(|code| screen.handle(&key(*code)))
        .last()
        .expect("a key")
}

/// Types `text` on the row `field` and accepts it.
fn enter(screen: &mut StartScreen, field: Field, text: &str) {
    screen.focus = field;
    screen.handle(&key(KeyCode::Enter));
    screen.handle(&ctrl('u'));
    text.chars().for_each(|c| {
        screen.handle(&key(KeyCode::Char(c)));
    });
    screen.handle(&key(KeyCode::Enter));
}

fn paste(screen: &mut StartScreen, text: &str) {
    screen.handle(&Event::Paste(text.to_string()));
}

fn path(text: &str) -> Option<PathBuf> {
    Some(PathBuf::from(text))
}

fn is_error(screen: &StartScreen) -> bool {
    matches!(screen.message, Some(Message::Error(_)))
}

// ------------------------------------------------------------------------------- dropping files

#[test]
fn given_a_fresh_screen_when_a_rom_is_dropped_then_enter_starts_it() {
    let mut screen = fresh();
    paste(&mut screen, "/roms/one.nds");
    assert_eq!(screen.options().rom, path("/roms/one.nds"));
    assert_eq!(screen.save_path(), path("/roms/one.sav"));
    assert_eq!(press(&mut screen, &[KeyCode::Enter]), Next::Start);
}

#[test]
fn given_a_save_when_it_is_dropped_on_any_row_then_it_is_the_save() {
    let mut screen = fresh();
    screen.focus = Field::Record;
    paste(&mut screen, "/roms/mine.SAV");
    assert_eq!(screen.options().save, path("/roms/mine.SAV"));
    assert_eq!(
        (screen.options().record.clone(), screen.focus),
        (None, Field::Record)
    );
}

#[test]
fn given_a_program_when_another_is_dropped_with_its_save_then_both_are_taken_in_either_order() {
    let options = ["/roms/b.nds /roms/x.sav", "/roms/x.sav /roms/b.nds"].map(|files| {
        let mut screen = fresh();
        paste(&mut screen, "/roms/a.nds");
        paste(&mut screen, files);
        (screen.options().rom.clone(), screen.options().save.clone())
    });
    let both = (path("/roms/b.nds"), path("/roms/x.sav"));
    assert_eq!(options, [both.clone(), both]);
}

#[test]
fn given_a_program_with_a_chosen_save_when_another_is_dropped_then_the_save_does_not_stay() {
    let mut screen = fresh();
    paste(&mut screen, "/roms/a.nds /roms/x.sav");
    screen.options.save_type = Some(SaveType::Flash512K);
    paste(&mut screen, "/roms/b.nds");
    assert_eq!(
        (&screen.options().save, screen.options().save_type),
        (&None, None)
    );
}

#[test]
fn given_a_program_that_ran_before_when_it_is_dropped_then_it_has_its_save_again() {
    let mut screen = with_two();
    paste(&mut screen, "/roms/one.nds");
    assert_eq!(screen.options().save, path("/roms/other.sav"));
}

#[test]
fn given_a_file_of_another_kind_when_it_is_dropped_then_the_row_one_is_on_takes_it() {
    let taken = [Field::Save, Field::NetworkSettings, Field::Volume].map(|field| {
        let mut screen = fresh();
        screen.focus = field;
        paste(&mut screen, "/roms/a.bin");
        let options = screen.options().clone();
        (options.save, options.network_settings, options.rom)
    });
    let file = path("/roms/a.bin");
    assert_eq!(
        taken,
        [
            (file.clone(), None, None),
            (None, file.clone(), None),
            (None, None, file)
        ]
    );
}

#[test]
fn given_a_folder_or_no_file_when_it_is_dropped_then_the_screen_says_so_and_keeps_the_program() {
    let kept = ["/roms", "/nowhere/a.nds"].map(|dropped| {
        let mut screen = fresh();
        paste(&mut screen, "/roms/a.nds");
        paste(&mut screen, dropped);
        (is_error(&screen), screen.options().rom.clone())
    });
    let expected = (true, path("/roms/a.nds"));
    assert_eq!(kept, [expected.clone(), expected]);
}

#[test]
fn given_a_program_with_its_save_when_its_row_is_emptied_then_the_next_program_does_not_get_it() {
    let saves = ["/roms/b.nds", "/roms/two.nds"].map(|next| {
        let mut screen = with_two();
        paste(&mut screen, "/roms/one.nds");
        screen.options.save_type = Some(SaveType::Flash512K);
        enter(&mut screen, Field::Rom, "");
        paste(&mut screen, next);
        (screen.options().save.clone(), screen.options().save_type)
    });
    assert_eq!(saves, [(None, None), (None, None)]);
}

#[test]
fn given_a_save_dropped_first_when_a_program_that_ran_is_chosen_then_it_runs_on_the_dropped_save() {
    let mut started = with_two();
    paste(&mut started, "/roms/mine.sav");
    assert_eq!(press(&mut started, &[KeyCode::Enter]), Next::Start);
    let mut dropped = with_two();
    paste(&mut dropped, "/roms/mine.sav");
    paste(&mut dropped, "/roms/one.nds");
    let saves = [started, dropped].map(|screen| screen.options().save.clone());
    assert_eq!(saves, [path("/roms/mine.sav"), path("/roms/mine.sav")]);
}

#[test]
fn given_a_new_save_for_a_program_when_the_same_program_is_chosen_again_then_the_save_stays() {
    let mut screen = with_two();
    paste(&mut screen, "/roms/one.nds");
    paste(&mut screen, "/roms/mine.sav");
    enter(&mut screen, Field::Rom, "/roms/one.nds");
    screen.pick(0);
    assert_eq!(screen.options().save, path("/roms/mine.sav"));
    screen.pick(1);
    assert_eq!(screen.options().save, None);
}

#[test]
fn given_a_program_when_a_missing_one_is_dropped_with_a_save_then_the_save_is_not_taken() {
    let mut screen = fresh();
    paste(&mut screen, "/roms/a.nds");
    paste(&mut screen, "/nowhere/b.nds /roms/b.sav");
    assert_eq!(
        (is_error(&screen), screen.options().save.clone()),
        (true, None)
    );
    assert_eq!(screen.options().rom, path("/roms/a.nds"));
}

#[test]
fn given_a_save_and_no_program_when_the_empty_row_is_emptied_then_the_save_waits_on() {
    let mut screen = fresh();
    paste(&mut screen, "/roms/mine.sav");
    enter(&mut screen, Field::Rom, "");
    paste(&mut screen, "/roms/a.nds");
    assert_eq!(screen.options().save, path("/roms/mine.sav"));
}

#[test]
fn given_a_path_being_typed_when_a_folder_is_pasted_then_it_goes_into_the_line() {
    let mut screen = fresh();
    screen.focus = Field::Record;
    press(&mut screen, &[KeyCode::Enter]);
    paste(&mut screen, "/roms");
    assert_eq!(
        (screen.options().record.clone(), screen.typing.is_some()),
        (None, true)
    );
}

// ------------------------------------------------------------------------------------ the keys

#[test]
fn given_the_first_row_when_moving_up_then_it_is_the_last_and_down_comes_back() {
    let mut screen = fresh();
    press(&mut screen, &[KeyCode::Up]);
    let up = screen.focus;
    press(&mut screen, &[KeyCode::Down]);
    assert_eq!((up, screen.focus), (Field::Start, Field::Rom));
}

#[test]
fn given_programs_that_ran_when_enter_is_pressed_then_the_last_starts_with_its_save() {
    let mut screen = with_two();
    assert_eq!(press(&mut screen, &[KeyCode::Enter]), Next::Start);
    let options = screen.options();
    assert_eq!(
        (options.rom.clone(), options.save.clone()),
        (path("/roms/one.nds"), path("/roms/other.sav"))
    );
}

#[test]
fn given_programs_that_ran_when_they_are_taken_off_then_the_list_empties_and_the_rom_row_is_next() {
    let mut screen = with_two();
    press(&mut screen, &[KeyCode::Down, KeyCode::Backspace]);
    let one_left = (screen.recent.len(), screen.focus);
    press(&mut screen, &[KeyCode::Delete]);
    assert_eq!(one_left, (1, Field::Recent(0)));
    assert_eq!((screen.recent.len(), screen.focus), (0, Field::Rom));
    assert_eq!(screen.remember().recent, []);
}

#[test]
fn given_no_program_when_start_is_pressed_then_the_screen_asks_for_one() {
    let mut screen = fresh();
    screen.focus = Field::Start;
    assert_eq!(press(&mut screen, &[KeyCode::Enter]), Next::Stay);
    assert_eq!((is_error(&screen), screen.focus), (true, Field::Rom));
}

/// The options after `codes` on the row `field`.
fn changed(field: Field, codes: &[KeyCode]) -> Options {
    let mut screen = fresh();
    screen.focus = field;
    press(&mut screen, codes);
    screen.options().clone()
}

#[test]
fn given_the_rows_of_choices_when_left_and_right_are_pressed_then_the_values_change() {
    use KeyCode::{Left, Right};
    let volume = |codes| changed(Field::Volume, codes).volume.map(Volume::percent);
    let threads = |codes| changed(Field::Threads, codes).threads_3d;
    let chip = |codes| {
        changed(Field::SaveType, codes)
            .save_type
            .map(SaveType::name)
    };
    assert_eq!(
        [
            volume(&[Left, Left]),
            volume(&[Left, Right]),
            volume(&[Right])
        ],
        [Some(90), Some(100), Some(100)]
    );
    assert_eq!(
        [
            threads(&[Right, Right]),
            threads(&[Right, Left]),
            threads(&[Left])
        ],
        [None; 3]
    );
    assert_eq!(
        [chip(&[Right]), chip(&[Right, Left]), chip(&[Left])],
        [Some("none"), None, Some("fram-32k")]
    );
}

/// The 3D threads chosen after `codes` when 3 are recommended, and what the row says of them.
fn threads_after(codes: &[KeyCode]) -> (Option<usize>, String) {
    let mut screen = fresh();
    screen.recommend(3);
    screen.focus = Field::Threads;
    codes.iter().for_each(|code| {
        press(&mut screen, &[*code]);
    });
    let row = view::shown(&screen, 120, 45)
        .lines()
        .find_map(|line| line.split_once("3D threads"))
        .map(|(_, value)| value.trim_matches([' ', '"', '\u{2502}']).to_string());
    (screen.options().threads_3d, row.expect("the row"))
}

#[test]
fn given_3_recommended_threads_when_they_are_changed_then_the_row_shows_both_counts() {
    use KeyCode::{Backspace, Left, Right};
    let rows = [
        threads_after(&[]),
        threads_after(&[Right]),
        threads_after(&[Left, Left, Left]),
        threads_after(&[Right, Left]),
        threads_after(&[Right, Right, Backspace]),
    ];
    let row = |chosen, text: &str| (chosen, text.to_string());
    let own = row(None, "\u{2039} 3 \u{203a}  recommended");
    assert_eq!(
        rows,
        [
            own.clone(),
            row(Some(4), "\u{2039} 4 \u{203a}  3 recommended"),
            row(Some(1), "\u{2039} 1 \u{203a}  3 recommended"),
            own.clone(),
            own,
        ]
    );
}

#[test]
fn given_a_measurement_that_is_done_when_the_loop_runs_then_the_screen_has_its_count() {
    let mut screen = fresh();
    let before = view::shown(&screen, 120, 45).contains("measuring");
    run_over(&mut screen, vec![ctrl('q')]).expect("left");
    assert_eq!((before, screen.recommended), (true, Some(3)));
}

#[test]
fn given_the_switches_when_enter_or_space_is_pressed_then_they_turn() {
    let space = KeyCode::Char(' ');
    assert!(changed(Field::Network, &[KeyCode::Enter]).network);
    assert!(!changed(Field::Network, &[space, space]).network);
    assert!(changed(Field::FocusPause, &[space]).focus_pause);
}

#[test]
fn given_chosen_values_when_backspace_is_pressed_then_ninge_chooses_again() {
    use KeyCode::{Backspace, Right};
    assert_eq!(
        changed(Field::Threads, &[Right, Backspace]).threads_3d,
        None
    );
    assert_eq!(
        changed(Field::SaveType, &[Right, Backspace]).save_type,
        None
    );
    let mut screen = with_two();
    screen.pick(0);
    screen.focus = Field::Save;
    press(&mut screen, &[Backspace]);
    assert_eq!(screen.save_path(), path("/roms/one.sav"));
}

#[test]
fn given_the_quit_keys_when_pressed_then_the_screen_ends_but_q_is_a_letter_while_typing() {
    let mut screen = fresh();
    let quits = [key(KeyCode::Char('q')), ctrl('q'), ctrl('c')].map(|event| screen.handle(&event));
    press(&mut screen, &[KeyCode::Enter]);
    let typed = press(&mut screen, &[KeyCode::Char('q')]);
    assert_eq!((quits, typed), ([Next::Quit; 3], Next::Stay));
    assert_eq!(screen.handle(&ctrl('q')), Next::Quit);
}

#[test]
fn given_a_key_release_or_a_resize_when_it_comes_then_nothing_moves() {
    let mut screen = fresh();
    let mut release = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    screen.handle(&Event::Key(release));
    screen.handle(&Event::Resize(80, 24));
    assert_eq!(screen.focus, Field::Rom);
}

// -------------------------------------------------------------------------------------- typing

#[test]
fn given_paths_when_they_are_typed_then_the_tilde_is_the_users_folder() {
    let mut screen = fresh();
    enter(&mut screen, Field::Save, "~/a b.sav");
    enter(&mut screen, Field::Record, "/logs/~x");
    enter(&mut screen, Field::NetworkSettings, "~");
    let options = screen.options();
    assert_eq!(
        [&options.save, &options.record, &options.network_settings],
        [
            &path("/home/a/a b.sav"),
            &path("/logs/~x"),
            &path("/home/a")
        ]
    );
}

#[test]
fn given_a_relative_path_when_it_is_typed_then_it_is_made_a_full_one() {
    let mut screen = fresh();
    enter(&mut screen, Field::Save, "a.sav");
    let save = screen.options().save.clone().expect("it was typed");
    assert!(save.is_absolute() && save.ends_with("a.sav"), "{save:?}");
}

#[test]
fn given_a_name_server_when_it_is_typed_or_pasted_then_only_an_address_is_taken() {
    let mut screen = fresh();
    enter(&mut screen, Field::Dns, "192.0.2");
    assert_eq!((is_error(&screen), screen.typing.is_some()), (true, true));
    screen.handle(&ctrl('u'));
    paste(&mut screen, " 192.0.2.53\n");
    press(&mut screen, &[KeyCode::Enter]);
    assert_eq!(screen.options().dns, Some(Ipv4Addr::new(192, 0, 2, 53)));
    enter(&mut screen, Field::Dns, "");
    assert_eq!(screen.options().dns, None);
}

#[test]
fn given_text_being_typed_when_esc_is_pressed_then_the_old_value_stays() {
    let mut screen = fresh();
    paste(&mut screen, "/roms/a.nds");
    screen.focus = Field::Rom;
    press(
        &mut screen,
        &[KeyCode::Enter, KeyCode::Char('x'), KeyCode::Esc],
    );
    assert_eq!(
        (screen.options().rom.clone(), screen.typing),
        (path("/roms/a.nds"), None)
    );
}

#[test]
fn given_a_program_when_its_path_is_emptied_then_there_is_none() {
    let mut screen = fresh();
    paste(&mut screen, "/roms/a.nds");
    enter(&mut screen, Field::Rom, "");
    assert_eq!(
        (screen.options().rom.clone(), screen.save_path()),
        (None, None)
    );
}

#[test]
fn given_a_path_being_typed_when_text_is_pasted_then_it_goes_in_and_a_dropped_file_replaces_it() {
    let mut screen = fresh();
    screen.focus = Field::Save;
    press(&mut screen, &[KeyCode::Enter]);
    paste(&mut screen, "/new/My Saves/");
    paste(&mut screen, "a.sav\n");
    press(&mut screen, &[KeyCode::Enter]);
    assert_eq!(screen.options().save, path("/new/My Saves/a.sav"));
    press(&mut screen, &[KeyCode::Enter]);
    paste(&mut screen, "/roms/b.sav");
    assert_eq!(
        (screen.options().save.clone(), screen.typing),
        (path("/roms/b.sav"), None)
    );
}

#[test]
fn given_the_name_servers_row_when_an_address_is_pasted_then_it_is_taken_without_enter() {
    let mut screen = fresh();
    screen.focus = Field::Dns;
    paste(&mut screen, "192.0.2.53\n");
    assert_eq!(screen.options().dns, Some(Ipv4Addr::new(192, 0, 2, 53)));
}

#[test]
fn given_a_space_when_pressed_on_a_program_or_the_button_then_nothing_starts() {
    let mut screen = with_two();
    let space = [KeyCode::Char(' ')];
    let recent = press(&mut screen, &space);
    screen.pick(0);
    screen.focus = Field::Start;
    assert_eq!([recent, press(&mut screen, &space)], [Next::Stay; 2]);
}

// --------------------------------------------------------------------------- what is remembered

#[test]
fn given_tildes_in_the_file_when_the_screen_opens_then_they_are_the_users_folder() {
    let screen = with(&Remembered {
        network_settings: path("~/n.bin"),
        recent: vec![recent("~/a.nds", Some("~/a.sav"))],
        ..Remembered::default()
    });
    assert_eq!(screen.options().network_settings, path("/home/a/n.bin"));
    assert_eq!(
        screen.recent,
        [recent("/home/a/a.nds", Some("/home/a/a.sav"))]
    );
}

#[test]
fn given_remembered_settings_when_the_screen_opens_then_the_command_line_goes_over_them() {
    let remembered = Remembered {
        volume: Volume::new(40).expect("in range"),
        network: true,
        dns: Some(Ipv4Addr::new(192, 0, 2, 53)),
        network_settings: path("/n.bin"),
        focus_pause: true,
        threads_3d: Some(3),
        recent: vec![recent("/roms/one.nds", None)],
    };
    assert_eq!(with(&remembered).remember(), remembered);
    let options = Options {
        volume: Volume::new(70),
        threads_3d: Some(1),
        ..Options::default()
    };
    let over = StartScreen::new(options, &remembered, None, disk).remember();
    assert_eq!(
        over,
        Remembered {
            volume: Volume::new(70).expect("in range"),
            threads_3d: Some(1),
            ..remembered
        }
    );
}

// ------------------------------------------------------------------------------------- the loop

/// A terminal that has events, and is gone after them. It notes each time it is asked to report all
/// keys, or no longer to.
struct Script<'a>(VecDeque<Event>, &'a mut Vec<bool>);

impl TerminalInput for Script<'_> {
    fn gone(&mut self, _wait: Duration) -> bool {
        self.0.is_empty()
    }

    fn next_event(&mut self) -> io::Result<Option<Event>> {
        Ok(self.0.pop_front())
    }

    fn report_all_keys(&mut self, on: bool) -> io::Result<()> {
        self.1.push(on);
        Ok(())
    }

    fn size(&self) -> io::Result<TermSize> {
        Err(io::Error::other("nobody asks"))
    }
}

/// Runs the loop over `events` with an `open` that refuses `/roms/bad.nds`.
fn run_over(screen: &mut StartScreen, events: Vec<Event>) -> anyhow::Result<Option<PathBuf>> {
    run_script(screen, Script(events.into(), &mut Vec::new()), Vec::new())
}

/// The same with the terminal `script`, and gamepads that report `pads` when they are first asked.
fn run_script(
    screen: &mut StartScreen,
    mut script: Script,
    mut pads: Vec<PadEvent>,
) -> anyhow::Result<Option<PathBuf>> {
    let mut terminal = Terminal::new(TestBackend::new(100, 40)).expect("test backend");
    run(
        screen,
        &mut terminal,
        &mut script,
        || Some(3),
        || std::mem::take(&mut pads),
        |options| {
            let rom = options.rom.clone().expect("a start has a program");
            if rom.ends_with("bad.nds") {
                Err("this is no program")
            } else {
                Ok(rom)
            }
        },
    )
}

#[test]
fn given_a_program_that_is_refused_when_started_then_the_screen_says_why_and_another_can_start() {
    let mut screen = fresh();
    let bad = vec![
        Event::Paste("/roms/bad.nds".to_string()),
        key(KeyCode::Enter),
    ];
    let gone = run_over(&mut screen, bad).map_err(|error| error.to_string());
    let why = Some(Message::Error("this is no program".to_string()));
    assert_eq!(
        (gone, &screen.message),
        (Err("the terminal is gone".to_string()), &why)
    );
    let good = vec![Event::Paste("/roms/a.nds".to_string()), key(KeyCode::Enter)];
    let opened = run_over(&mut screen, good).expect("the script has a start");
    assert_eq!(opened, path("/roms/a.nds"));
}

#[test]
fn given_a_quit_when_the_loop_runs_then_nothing_is_opened() {
    let opened = run_over(&mut fresh(), vec![ctrl('q')]).expect("the script has a quit");
    assert_eq!(opened, None);
}

#[test]
fn given_paths_on_the_disk_when_looked_at_then_a_file_a_folder_and_nothing_differ() {
    let folder = std::env::temp_dir();
    let file = folder.join(format!("ninge-look-{}", std::process::id()));
    std::fs::write(&file, b"abc").expect("the temp dir is writable");
    let seen = [&file, &folder].map(|path| look(path));
    let _ = std::fs::remove_file(&file);
    assert_eq!(seen, [Found::File(3), Found::Folder]);
    assert_eq!(look(&file), Found::Nothing);
}

// ------------------------------------------------------------------------------- after a run

#[test]
fn given_a_run_that_was_left_when_the_screen_is_back_then_enter_starts_the_same_program_again() {
    let mut screen = with_two();
    press(&mut screen, &[KeyCode::Down, KeyCode::Enter]);
    screen.options.record = path("/roms/run.log");
    screen.back(Volume::new(30).expect("a volume"));
    let options = screen.options().clone();
    assert_eq!(options.rom, path("/roms/two.nds"));
    // The log exists now, and a run refuses to write over one.
    assert_eq!(options.record, None);
    assert_eq!(options.volume, Volume::new(30));
    assert_eq!(press(&mut screen, &[KeyCode::Enter]), Next::Start);
}

#[test]
fn given_a_run_that_was_left_when_the_screen_is_back_then_its_program_is_the_first_that_ran() {
    let mut screen = with_two();
    press(&mut screen, &[KeyCode::Down, KeyCode::Enter]);
    screen.back(Volume::FULL);
    let two_then_one = vec![
        recent("/roms/two.nds", None),
        recent("/roms/one.nds", Some("/roms/other.sav")),
    ];
    assert_eq!(screen.remember().recent, two_then_one);
}

/// What was remembered before a run of the command line: nothing in it is a default.
fn remembered_before() -> Remembered {
    Remembered {
        volume: Volume::new(30).expect("a volume"),
        network: true,
        dns: Some(Ipv4Addr::new(192, 0, 2, 53)),
        network_settings: path("/roms/net.bin"),
        focus_pause: true,
        threads_3d: Some(2),
        recent: vec![recent("/roms/one.nds", Some("/roms/slot-b.sav"))],
    }
}

/// The screen after a run of `options` that ended at full volume.
fn after(options: &Options) -> StartScreen {
    StartScreen::after(options, Volume::FULL, &remembered_before(), None, disk)
}

fn only(rom: &str) -> Options {
    Options {
        rom: path(rom),
        ..Options::default()
    }
}

#[test]
fn given_a_run_of_the_command_line_when_it_was_left_then_enter_starts_it_with_the_same_options() {
    let options = Options {
        network: true,
        dns: Some(Ipv4Addr::new(192, 0, 2, 1)),
        network_settings: path("/roms/other.bin"),
        threads_3d: Some(4),
        save: path("/roms/mine.sav"),
        ..only("/roms/one.nds")
    };
    let mut screen = after(&options);
    let again = Options {
        volume: Some(Volume::FULL),
        ..options
    };
    assert_eq!(press(&mut screen, &[KeyCode::Enter]), Next::Start);
    assert_eq!(screen.options(), &again);
}

#[test]
fn given_a_run_without_the_network_when_it_was_left_then_the_remembered_network_is_not_turned_on() {
    let screen = after(&only("/roms/one.nds"));
    assert!(!screen.options().network);
}

#[test]
fn given_a_run_of_the_command_line_when_nothing_is_changed_then_what_was_remembered_stays() {
    let options = Options {
        volume: Volume::new(70),
        save: path("/roms/mine.sav"),
        ..only("/roms/one.nds")
    };
    let mut screen = after(&options);
    let left = screen.remember();
    // Started again from here, at the same volume.
    let started = screen.remember_started();
    screen.back(Volume::FULL);
    let all = [left, started, screen.remember()];
    assert_eq!(all, [(); 3].map(|()| remembered_before()));
}

#[test]
fn given_a_run_of_the_command_line_when_rows_are_changed_then_only_those_are_remembered() {
    let mut screen = after(&only("/roms/one.nds"));
    screen.focus = Field::Volume;
    press(&mut screen, &[KeyCode::Left]);
    screen.focus = Field::Network;
    press(&mut screen, &[KeyCode::Right, KeyCode::Right]);
    let expected = Remembered {
        volume: Volume::FULL.changed(-Volume::STEP),
        network: false,
        ..remembered_before()
    };
    assert_eq!(screen.remember(), expected);
}

/// What is remembered after `codes` on `field`, once the command line's program was left.
fn remembered_after(field: Field, codes: &[KeyCode]) -> Remembered {
    let mut screen = after(&only("/roms/one.nds"));
    screen.focus = field;
    press(&mut screen, codes);
    screen.remember_started()
}

#[test]
fn given_a_run_of_the_command_line_when_a_key_leaves_a_row_as_it_is_then_what_was_remembered_stays()
{
    let look = [KeyCode::Enter, KeyCode::Enter];
    let all = [
        remembered_after(Field::Volume, &[KeyCode::Right]),
        remembered_after(Field::Volume, &[KeyCode::Backspace]),
        remembered_after(Field::Network, &[KeyCode::Backspace]),
        remembered_after(Field::Threads, &[KeyCode::Right]),
        remembered_after(Field::Dns, &look),
        remembered_after(Field::NetworkSettings, &look),
        remembered_after(Field::Save, &look),
    ];
    assert_eq!(all, [(); 7].map(|()| remembered_before()));
}

#[test]
fn given_a_run_of_the_command_line_when_the_next_one_changes_the_volume_then_that_is_remembered() {
    let mut screen = after(&only("/roms/one.nds"));
    let volume = Volume::new(55).expect("a volume");
    screen.back(volume);
    assert_eq!(screen.remember().volume, volume);
}

#[test]
fn given_a_save_chosen_on_the_screen_when_its_program_starts_then_that_save_is_remembered() {
    let mut screen = after(&only("/roms/one.nds"));
    paste(&mut screen, "/roms/new.sav");
    let first = screen.remember_started().recent.remove(0);
    assert_eq!(first, recent("/roms/one.nds", Some("/roms/new.sav")));
}

#[test]
fn given_a_message_when_there_is_nothing_new_to_say_then_it_stays() {
    let mut screen = fresh();
    screen.refuse("no".to_string());
    screen.say(None);
    let kept = is_error(&screen);
    screen.say(Some(Message::Note("saved".to_string())));
    assert_eq!((kept, is_error(&screen)), (true, false));
}

#[test]
fn given_a_program_of_the_command_line_when_it_was_left_then_its_paths_are_whole_and_its_save_its_own()
 {
    let options = Options {
        save: path("mine.sav"),
        ..only("one.nds")
    };
    let mut screen = after(&options);
    let left = screen.options().clone();
    let whole = [&left.rom, &left.save].map(|path| path.as_ref().is_some_and(|p| p.is_absolute()));
    paste(&mut screen, "/roms/two.nds");
    assert_eq!((whole, screen.options().save.clone()), ([true; 2], None));
}
