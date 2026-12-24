// SPDX-License-Identifier: Apache-2.0
//! What the start screen shows, in terminals of several sizes.

use super::super::logo;
use super::*;

/// The screen as text on `width` by `height` cells.
pub(super) fn shown(screen: &StartScreen, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    terminal
        .draw(|frame| super::super::view::draw(screen, frame))
        .expect("drawn");
    terminal.backend().to_string()
}

/// Which of `texts` are on the screen.
fn has<const N: usize>(shown: &str, texts: [&str; N]) -> [bool; N] {
    texts.map(|text| shown.contains(text))
}

#[test]
fn given_terminals_of_several_sizes_when_drawn_then_each_has_the_logo_that_fits() {
    let logos = [logo::LARGE[9], logo::FULL[3], logo::SMALL[2]];
    let sizes = [(140, 50), (120, 45), (100, 30), (80, 24), (60, 14)];
    let seen = sizes.map(|(width, height)| has(&shown(&fresh(), width, height), logos));
    let [large, full, small] = [
        [true, false, false],
        [false, true, false],
        [false, false, true],
    ];
    assert_eq!(seen, [large, full, full, small, [false; 3]]);
}

#[test]
fn given_each_row_when_one_is_on_it_then_it_is_on_the_screen_of_a_small_terminal() {
    let mut screen = with_two();
    let missing: Vec<Field> = screen
        .fields()
        .into_iter()
        .filter(|field| {
            screen.focus = *field;
            let text = shown(&screen, 60, 12);
            !text.contains('›') || (*field == Field::Start && !text.contains("Start"))
        })
        .collect();
    assert_eq!(missing, []);
}

#[test]
fn given_a_terminal_too_small_when_drawn_then_it_says_so() {
    assert!(shown(&fresh(), 20, 10).contains("terminal too small"));
    assert!(shown(&fresh(), 60, 3).contains("terminal too small"));
}

#[test]
fn given_a_fresh_screen_when_drawn_then_every_setting_shows_what_ninge_does_by_itself() {
    let text = shown(&fresh(), 120, 45);
    let expected = [
        "drop a file on this window",
        "beside the ROM",
        "‹ auto ›",
        "programs you start show up here",
        "100%",
        "○ off",
        "the system's",
        "your own",
        "press Enter to type its path",
    ];
    assert_eq!(has(&text, expected), [true; 9]);
}

#[test]
fn given_chosen_settings_when_drawn_then_they_are_shown() {
    let mut screen = with_two();
    screen.pick(0);
    screen.options.network = true;
    screen.options.dns = Some(Ipv4Addr::new(192, 0, 2, 53));
    screen.options.volume = Volume::new(0);
    screen.options.record = path("/home/a/run.log");
    let expected = [
        "/roms/one.nds  2 KiB",
        "/roms/other.sav  2 KiB",
        "● on",
        "192.0.2.53",
        "muted",
        "~/run.log",
        "two.nds  /roms",
    ];
    assert_eq!(has(&shown(&screen, 120, 45), expected), [true; 7]);
}

#[test]
fn given_files_that_are_not_there_when_drawn_then_the_rom_is_missing_and_the_save_is_new() {
    let mut screen = with(&Remembered {
        recent: vec![recent("/gone/a.nds", None)],
        ..Remembered::default()
    });
    screen.pick(0);
    let expected = ["/gone/a.nds  not there", "a.sav  new"];
    assert_eq!(has(&shown(&screen, 120, 45), expected), [true; 2]);
}

#[test]
fn given_sizes_and_a_folder_for_a_save_when_drawn_then_each_is_said() {
    let mut screen = with_two();
    screen.pick(0);
    screen.rom_found = Found::File(3 << 20);
    screen.save_found = Found::Folder;
    let large = has(
        &shown(&screen, 120, 45),
        ["one.nds  3 MiB", "other.sav  a folder"],
    );
    screen.rom_found = Found::File(12);
    assert_eq!(large, [true; 2]);
    assert!(shown(&screen, 120, 45).contains("one.nds  12 B"));
}

#[test]
fn given_a_run_without_sound_when_drawn_then_the_volume_says_why() {
    let options = Options {
        no_audio: true,
        ..Options::default()
    };
    let screen = StartScreen::new(options, &Remembered::default(), None, disk);
    assert!(shown(&screen, 120, 45).contains("off, by --no-audio"));
}

#[test]
fn given_a_long_path_of_wide_letters_when_drawn_then_its_end_is_kept_inside_the_panel() {
    let mut screen = fresh();
    let long = format!("/roms/{}/end.nds", "\u{AC00}".repeat(60));
    paste(&mut screen, &long);
    let text = shown(&screen, 100, 30);
    let row = text
        .lines()
        .find(|line| line.contains("ROM  "))
        .expect("the ROM's row");
    assert!(row.contains("…") && row.contains("end.nds  2 KiB"), "{row}");
    assert_eq!(row.matches('│').count(), 4, "{row}");
}

#[test]
fn given_text_being_typed_when_drawn_then_the_end_before_the_cursor_and_the_typing_keys_show() {
    let mut screen = fresh();
    screen.handle(&key(KeyCode::Enter));
    paste_typed(&mut screen, &format!("/{}/last", "x".repeat(80)));
    let text = shown(&screen, 100, 30);
    assert_eq!(has(&text, ["xx/last", "Esc", "Ctrl-U"]), [true; 3]);
    press(&mut screen, &[KeyCode::Home]);
    assert!(shown(&screen, 100, 30).contains(" /xxx"));
}

/// Types `text` letter by letter.
fn paste_typed(screen: &mut StartScreen, text: &str) {
    text.chars().for_each(|c| {
        screen.handle(&key(KeyCode::Char(c)));
    });
}

#[test]
fn given_a_message_when_drawn_then_it_takes_the_hints_place() {
    let mut screen = fresh();
    screen.refuse("this is no program".to_string());
    let text = shown(&screen, 100, 30);
    assert_eq!(
        has(&text, ["this is no program", "press Enter to type"]),
        [true, false]
    );
}

#[test]
fn given_a_long_reason_when_drawn_then_its_end_is_on_the_screen() {
    let mut screen = fresh();
    let path = "/a folder/of many/words and names".repeat(4);
    screen.refuse(format!(
        "the network settings in {path} were refused: the reason"
    ));
    let seen = [(80, 24), (60, 20)].map(|(width, height)| {
        has(
            &shown(&screen, width, height),
            ["the reason", "Ctrl", "quit"],
        )
    });
    assert_eq!(seen, [[true, false, true]; 2]);
}

#[test]
fn given_a_wide_logo_when_the_terminal_leaves_its_sides_no_room_then_a_smaller_one_is_drawn() {
    let logos = [logo::LARGE[9], logo::FULL[3], logo::SMALL[2]];
    let seen = [128, 127, 92, 73].map(|width| has(&shown(&fresh(), width, 60), logos));
    let [large, full, small] = [
        [true, false, false],
        [false, true, false],
        [false, false, true],
    ];
    assert_eq!(seen, [large, full, small, [false; 3]]);
}

/// The characters of the largest logo as they are drawn that not every font has, by the logo's size.
fn rare_characters(width: u16) -> Vec<char> {
    shown(&fresh(), width, 60)
        .lines()
        .take_while(|line| !line.contains('\u{256D}'))
        .flat_map(str::chars)
        .filter(|shape| !matches!(shape, ' ' | '"' | '\u{2580}'..='\u{259F}'))
        .collect()
}

#[test]
fn given_each_logo_when_it_is_drawn_then_it_has_only_block_characters_that_every_font_has() {
    assert_eq!(
        [140, 110, 80].map(rare_characters),
        [const { Vec::new() }; 3]
    );
}

#[test]
fn given_a_shape_the_blocks_lack_when_it_is_drawn_then_it_is_the_rest_of_the_cell_in_reverse() {
    use ratatui::style::Modifier;
    let line = super::super::view::logo_line("\u{1FB82}\u{2584}\u{1FB85}");
    let drawn = line
        .spans
        .iter()
        .map(|span| (span.content.as_ref(), span.style.add_modifier))
        .collect::<Vec<_>>();
    let reversed = Modifier::REVERSED;
    let expected = [
        ("\u{2586}", reversed),
        ("\u{2584}", Modifier::empty()),
        ("\u{2582}", reversed),
    ];
    assert_eq!(drawn, expected);
}

/// The heights and counts of programs at which the button is not on the screen though every panel is.
fn without_button() -> Vec<(u16, usize)> {
    let sizes = (26..50).flat_map(|height| (0..=8).map(move |count| (height, count)));
    sizes
        .filter(|(height, count)| {
            let mut screen = with(&Remembered {
                recent: vec![recent("/roms/a.nds", None); *count],
                ..Remembered::default()
            });
            screen.focus = Field::Rom;
            let text = shown(&screen, 110, *height);
            text.contains("3D threads") && !text.contains("Start  ")
        })
        .collect()
}

#[test]
fn given_any_height_with_room_for_the_panels_when_drawn_then_the_button_is_there_too() {
    assert_eq!(without_button(), []);
}
