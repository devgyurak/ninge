// SPDX-License-Identifier: Apache-2.0
//! Tests of `render`.

use super::*;
use crate::app::{Action, App, VOLUME_SHOWN_FRAMES};
use crate::layout::TermSize;
use crate::source::Source;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use std::time::Duration;

fn size() -> TermSize {
    TermSize {
        cols: 120,
        rows: 50,
        cell_w: 10,
        cell_h: 20,
        px_known: true,
    }
}

/// The renderer of a default run: zlib, no reason.
fn direct() -> Renderer<NoShm> {
    Renderer::new(NoShm, Transfer::Direct { reason: None })
}

/// One frame of `app`, as the renderer is given it.
fn snapshot_of(app: &mut App) -> Snapshot {
    app.step();
    let mut snapshot = Snapshot::default();
    app.fill(&mut snapshot);
    snapshot
}

/// The graphics bytes of one more frame of `app`.
fn graphics_of<S: ShmSink>(app: &mut App, renderer: &mut Renderer<S>) -> Vec<u8> {
    renderer.graphics(&snapshot_of(app))
}

/// The text of the screen after one frame of `app`.
fn panel_text<S: ShmSink>(app: &mut App, renderer: &mut Renderer<S>) -> String {
    let snapshot = snapshot_of(app);
    let mut terminal = Terminal::new(TestBackend::new(120, 50)).expect("test backend");
    renderer
        .present(&snapshot, &mut terminal, &mut Vec::new())
        .expect("step");
    format!("{}", terminal.backend())
}

/// Runs `count` frames of `app` without drawing them.
fn run_frames(app: &mut App, count: u32) {
    (0..count).for_each(|_| app.step());
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn given_frames_when_taking_graphics_then_every_frame_places_both_images_in_order() {
    let mut app = App::new(size());
    let mut renderer = direct();
    let areas = app.areas().expect("fits");
    let place = |id: u32, a: ratatui::layout::Rect| {
        format!(
            "a=T,U=1,c={},r={},f=24,s=256,v=192,i={id},t=d",
            a.width, a.height
        )
    };
    let frames: Vec<String> = (0..3)
        .map(|_| text(graphics_of(&mut app, &mut renderer)))
        .collect();
    let bad: Vec<usize> = frames
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            let top = f.find(&place(TOP_IMAGE_ID, areas.top));
            let bottom = f.find(&place(BOTTOM_IMAGE_ID, areas.bottom));
            !top.zip(bottom).is_some_and(|(t, b)| t < b)
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(bad, Vec::<usize>::new());
}

#[test]
fn given_resize_when_taking_graphics_then_placement_uses_the_new_size() {
    let mut app = App::new(size());
    app.resize(TermSize {
        cols: 100,
        rows: 40,
        ..size()
    });
    let a = app.areas().expect("fits");
    let out = text(graphics_of(&mut app, &mut direct()));
    assert!(out.contains(&format!("a=T,U=1,c={},r={},", a.top.width, a.top.height)));
}

#[test]
fn given_too_small_terminal_when_taking_graphics_then_nothing_is_sent() {
    let mut app = App::new(TermSize {
        cols: 2,
        rows: 1,
        ..size()
    });
    assert_eq!(graphics_of(&mut app, &mut direct()), Vec::<u8>::new());
}

#[test]
fn given_a_too_small_terminal_when_a_snapshot_is_filled_then_it_holds_no_pixels() {
    let mut app = App::new(TermSize {
        cols: 2,
        rows: 1,
        ..size()
    });
    let snapshot = snapshot_of(&mut app);
    assert_eq!(
        (snapshot.areas, snapshot.top.len(), snapshot.bottom.len()),
        (None, 0, 0)
    );
}

#[test]
fn given_present_when_run_then_graphics_reach_the_writer_and_cells_are_drawn() {
    let mut app = App::new(size());
    let mut terminal = Terminal::new(TestBackend::new(120, 50)).expect("test backend");
    let mut gfx = Vec::new();
    let snapshot = snapshot_of(&mut app);
    direct()
        .present(&snapshot, &mut terminal, &mut gfx)
        .expect("step");
    let a = app.areas().expect("fits");
    let cell = terminal.backend().buffer()[(a.top.x, a.top.y)]
        .symbol()
        .to_string();
    assert_eq!(
        (gfx.starts_with(b"\x1b_Ga=T,U=1"), cell),
        (true, "\u{10EEEE}\u{305}\u{305}".to_string())
    );
}

#[test]
fn given_too_small_terminal_when_drawing_then_it_says_so() {
    let mut app = App::new(TermSize {
        cols: 20,
        rows: 1,
        ..size()
    });
    let snapshot = snapshot_of(&mut app);
    let mut terminal = Terminal::new(TestBackend::new(20, 1)).expect("test backend");
    direct()
        .present(&snapshot, &mut terminal, &mut Vec::new())
        .expect("step");
    let row: String = (0..18)
        .map(|x| terminal.backend().buffer()[(x, 0)].symbol().to_string())
        .collect();
    assert_eq!(row, "terminal too small");
}

#[test]
fn given_unknown_cell_size_when_drawing_then_registers_panel_warns() {
    let mut app = App::new(TermSize {
        px_known: false,
        ..size()
    });
    assert!(panel_text(&mut app, &mut direct()).contains("cell size unknown"));
}

/// Hands out `/fake-<n>` names, or fails every put.
struct FakeSink {
    puts: Vec<Vec<u8>>,
    fail: bool,
}

impl ShmSink for FakeSink {
    fn put(&mut self, data: &[u8]) -> std::io::Result<String> {
        self.puts.push(data.to_vec());
        if self.fail {
            Err(std::io::Error::other("no space left"))
        } else {
            Ok(format!("/fake-{}", self.puts.len()))
        }
    }
}

fn shm_renderer(fail: bool) -> Renderer<FakeSink> {
    let sink = FakeSink {
        puts: Vec::new(),
        fail,
    };
    Renderer::new(sink, Transfer::Shm)
}

#[test]
fn given_shm_transfer_when_taking_graphics_then_both_screens_go_as_object_names() {
    let mut renderer = shm_renderer(false);
    let out = text(graphics_of(&mut App::new(size()), &mut renderer));
    assert_eq!(
        (
            out.matches("t=s,S=147456,q=2").count(),
            out.contains("t=d"),
            renderer.sink.puts.iter().map(Vec::len).collect::<Vec<_>>()
        ),
        (2, false, vec![256 * 192 * 3, 256 * 192 * 3])
    );
}

#[test]
fn given_shm_transfer_when_taking_graphics_then_payloads_encode_the_names_in_screen_order() {
    let out = text(graphics_of(&mut App::new(size()), &mut shm_renderer(false)));
    let b64 = |name: &str| base64::Engine::encode(&base64::engine::general_purpose::STANDARD, name);
    let top = out.find(&format!(";{}\x1b\\", b64("/fake-1")));
    let bottom = out.find(&format!(";{}\x1b\\", b64("/fake-2")));
    assert!(top.zip(bottom).is_some_and(|(t, b)| t < b));
}

#[test]
fn given_failing_shm_write_when_taking_graphics_then_the_frame_falls_back_to_zlib() {
    let out = text(graphics_of(&mut App::new(size()), &mut shm_renderer(true)));
    assert_eq!(
        (out.contains("t=s"), out.matches("t=d,o=z").count()),
        (false, 2)
    );
}

#[test]
fn given_failing_shm_write_when_taking_more_frames_then_shm_is_not_tried_again() {
    let mut app = App::new(size());
    let mut renderer = shm_renderer(true);
    let _ = graphics_of(&mut app, &mut renderer);
    let _ = graphics_of(&mut app, &mut renderer);
    assert_eq!(renderer.sink.puts.len(), 1);
}

#[test]
fn given_failing_shm_write_when_drawing_then_the_panel_states_the_fallback_reason() {
    let text = panel_text(&mut App::new(size()), &mut shm_renderer(true));
    assert!(text.contains("transfer: zlib (t=d)") && text.contains("shm write failed:"));
}

#[test]
fn given_working_shm_when_drawing_then_the_panel_says_shm() {
    let text = panel_text(&mut App::new(size()), &mut shm_renderer(false));
    assert!(text.contains("transfer: shm (t=s)"));
}

#[test]
fn given_default_renderer_when_asking_for_transfer_then_it_is_direct_with_no_reason() {
    assert_eq!(*direct().transfer(), Transfer::Direct { reason: None });
}

// ------------------------------------------------------------------------------------ panels

fn panel_of(mut app: App) -> String {
    panel_text(&mut app, &mut direct())
}

#[test]
fn given_a_terminal_without_key_release_when_drawing_then_the_panel_says_so() {
    let text = panel_of(App::new(size()).with_key_release(false));
    assert!(text.contains("key release not reported"));
}

#[test]
fn given_a_terminal_with_key_release_when_drawing_then_the_panel_does_not_warn() {
    let text = panel_of(App::new(size()).with_key_release(true));
    assert!(!text.contains("key release not reported"));
}

#[test]
fn given_cursor_mode_when_drawing_then_the_panel_shows_the_position() {
    let mut app = App::new(size());
    app.apply(Action::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
    assert!(panel_of(app).contains("cursor mode: 128,96"));
}

#[test]
fn given_the_gamepad_library_failed_when_drawing_then_the_panel_says_it_is_unavailable() {
    let app = App::new(size()).with_gamepads(false, 0);
    assert!(panel_of(app).contains("gamepad unavailable"));
}

#[test]
fn given_no_pad_plugged_in_when_drawing_then_the_panel_says_none_is_connected() {
    let app = App::new(size()).with_gamepads(true, 0);
    assert!(panel_of(app).contains("no gamepad connected"));
}

#[test]
fn given_a_pad_plugged_in_when_drawing_then_the_panel_says_it_is_connected() {
    let app = App::new(size()).with_gamepads(true, 1);
    assert!(panel_of(app).contains("gamepad connected"));
}

#[test]
fn given_a_pad_plugged_in_later_when_the_count_is_updated_then_the_panel_says_it_is_connected() {
    let mut app = App::new(size()).with_gamepads(true, 0);
    app.set_pads_connected(1);
    assert!(panel_of(app).contains("gamepad connected"));
}

#[test]
fn given_a_machine_when_a_snapshot_is_filled_again_then_its_buffers_are_reused() {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/smoke.nds"),
    )
    .expect("smoke ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    let mut app = App::new(size()).with_source(Source::Machine(Box::new(machine)));
    let mut snapshot = snapshot_of(&mut app);
    let before = snapshot.top.as_ptr();
    app.step();
    app.fill(&mut snapshot);
    assert_eq!(snapshot.top.as_ptr(), before);
}

#[test]
fn given_a_paused_run_when_drawing_then_the_panel_says_the_terminal_is_not_focused() {
    let mut app = App::new(size()).with_focus_pause(true);
    app.apply(Action::FocusLost);
    // The note is short enough for one line of the Registers panel, 24 cells wide at this size.
    assert!(panel_of(app).contains("paused: not focused"));
}

#[test]
fn given_a_run_not_asked_to_pause_when_focus_is_lost_then_the_panel_does_not_say_paused() {
    let mut app = App::new(size());
    app.apply(Action::FocusLost);
    assert!(!panel_of(app).contains("paused:"));
}

#[test]
fn given_a_focused_run_when_drawing_then_the_panel_does_not_say_paused() {
    let mut app = App::new(size()).with_focus_pause(true);
    app.apply(Action::FocusLost);
    app.apply(Action::FocusGained);
    assert!(!panel_of(app).contains("paused:"));
}

// ------------------------------------------------------------------------- debugger panels

/// An app running the smoke ROM.
fn machine_app() -> App {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/smoke.nds"),
    )
    .expect("smoke ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    App::new(size()).with_source(Source::Machine(Box::new(machine)))
}

#[test]
fn given_a_machine_when_drawing_then_the_registers_panel_lists_both_cpus() {
    let text = panel_of(machine_app());
    assert_eq!(
        (text.contains("ARM9"), text.contains("ARM7 pc")),
        (true, true)
    );
}

#[test]
fn given_the_dummy_pattern_when_drawing_then_the_registers_panel_lists_no_cpu() {
    assert!(!panel_of(App::new(size())).contains("ARM9"));
}

#[test]
fn given_a_machine_when_drawing_then_the_disassembly_marks_the_next_instruction() {
    let app = machine_app();
    let marked = format!(
        ">{:08x}",
        app.machine()
            .expect("a machine")
            .inspect()
            .arm9()
            .next_instruction()
    );
    assert!(panel_of(app).contains(&marked));
}

#[test]
fn given_a_broken_run_when_drawing_then_the_panel_says_break() {
    let mut app = machine_app();
    app.apply(Action::Break);
    assert!(panel_of(app).contains("BREAK"));
}

#[test]
fn given_a_run_that_is_not_broken_when_drawing_then_the_panel_does_not_say_break() {
    assert!(!panel_of(machine_app()).contains("BREAK"));
}

#[test]
fn given_the_registers_focus_when_drawing_then_its_title_is_marked() {
    assert!(panel_of(machine_app()).contains("Registers *"));
}

#[test]
fn given_the_disassembly_focus_when_drawing_then_its_title_is_marked() {
    let mut app = machine_app();
    app.apply(Action::NextPanel);
    assert!(panel_of(app).contains("Disassembly *"));
}

// ------------------------------------------------------------------- the 3D command panel

fn line(id: u8, params: &[u32]) -> GxLine {
    let mut kept = [0; GX_LINE_PARAMS];
    kept.iter_mut().zip(params).for_each(|(slot, &w)| *slot = w);
    GxLine {
        id,
        count: params.len() as u8,
        params: kept,
    }
}

#[test]
fn given_a_command_without_parameters_when_formatted_then_the_line_is_its_name() {
    assert_eq!(gx_line_text(&line(0x11, &[]), 26), "MTX_PUSH");
}

#[test]
fn given_a_command_with_one_parameter_when_formatted_then_the_word_follows_in_hex() {
    assert_eq!(gx_line_text(&line(0x10, &[2]), 26), "MTX_MODE 00000002");
}

#[test]
fn given_a_command_wider_than_the_line_when_formatted_then_it_is_cut_to_the_width_with_a_plus() {
    let text = gx_line_text(&line(0x16, &[0x1000, 0, 0]), 26);
    assert_eq!(
        (text.chars().count(), text),
        (26, "MTX_LOAD_4x4 00001000 000+".to_string())
    );
}

#[test]
fn given_a_command_with_more_words_than_the_view_keeps_when_formatted_wide_then_it_ends_with_a_plus()
 {
    let words = [1u32; 32];
    let mut wide = line(0x34, &words);
    wide.count = 32;
    assert!(gx_line_text(&wide, 200).ends_with(" 00000001 +"));
}

#[test]
fn given_an_id_that_is_not_a_command_when_formatted_then_the_line_shows_it_in_hex() {
    assert_eq!(gx_line_text(&line(0x05, &[]), 26), "?? 05");
}

#[test]
fn given_a_window_of_commands_when_the_title_is_made_then_it_says_which_and_how_many() {
    let mut debug = DebugView::default();
    debug.gx_commands.lines = vec![line(0x11, &[]); 3];
    debug.gx_commands.first = 4;
    debug.gx_commands.total = 20;
    assert_eq!(gx_title(&debug), "3D commands 5-7/20");
}

#[test]
fn given_a_log_that_lost_commands_when_the_title_is_made_then_it_says_how_many() {
    let mut debug = DebugView::default();
    debug.gx_commands.dropped = 9;
    assert_eq!(gx_title(&debug), "3D commands 0 +9 lost");
}

fn gx_app() -> App {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testroms/build/gxpoly.nds"),
    )
    .expect("gxpoly ROM is built");
    let machine = crate::source::boot(rom).expect("valid header");
    let mut app = App::new(size()).with_source(Source::Machine(Box::new(machine)));
    (0..4).for_each(|_| app.step());
    app.apply(Action::CycleLower);
    app
}

#[test]
fn given_the_command_panel_in_the_lower_slot_when_drawing_then_the_commands_and_the_title_show() {
    let text = panel_of(gx_app());
    assert_eq!(
        (
            text.contains("3D commands 1-64/"),
            text.contains("BEGIN_VTXS"),
            text.contains("Disassembly")
        ),
        (true, true, false)
    );
}

#[test]
fn given_the_command_focus_when_drawing_then_its_title_is_marked() {
    let mut app = gx_app();
    app.apply(Action::NextPanel);
    assert!(panel_of(app).contains(" *"));
}

#[test]
fn given_the_command_panel_when_scrolled_down_then_the_title_names_the_later_commands() {
    let mut app = gx_app();
    app.apply(Action::NextPanel);
    app.apply(Action::Scroll(10));
    assert!(panel_of(app).contains("3D commands 11-74/"));
}

#[test]
fn given_the_lower_slot_when_drawing_then_the_help_for_the_keys_is_on_its_border() {
    assert!(panel_of(gx_app()).contains("f focus v view PgUp/Dn"));
}

#[test]
fn given_no_machine_when_drawing_the_command_panel_then_it_is_empty_but_titled() {
    let mut app = App::new(size());
    app.apply(Action::CycleLower);
    assert!(panel_of(app).contains("3D commands 0"));
}

// ------------------------------------------------------------------- the wireframe panel

fn wireframe_app() -> App {
    let mut app = gx_app();
    // The commands, then the wireframe.
    app.apply(Action::CycleLower);
    app
}

fn braille_in(text: &str) -> usize {
    text.chars()
        .filter(|c| ('\u{2801}'..='\u{28FF}').contains(c))
        .count()
}

#[test]
fn given_the_wireframe_in_the_lower_slot_when_drawing_then_its_title_shows_and_the_commands_do_not()
{
    let text = panel_of(wireframe_app());
    assert_eq!(
        (text.contains("Wireframe"), text.contains("3D commands")),
        (true, false)
    );
}

#[test]
fn given_a_3d_frame_when_drawing_the_wireframe_then_braille_dots_are_on_screen() {
    assert!(braille_in(&panel_of(wireframe_app())) > 0);
}

#[test]
fn given_no_machine_when_drawing_the_wireframe_then_the_note_says_there_is_no_frame() {
    let mut app = App::new(size());
    app.apply(Action::CycleLower);
    app.apply(Action::CycleLower);
    let text = panel_of(app);
    assert_eq!((text.contains("no 3D frame"), braille_in(&text)), (true, 0));
}

#[test]
fn given_the_wireframe_focus_when_drawing_then_its_title_is_marked() {
    let mut app = wireframe_app();
    app.apply(Action::NextPanel);
    assert!(panel_of(app).contains("Wireframe *"));
}

#[test]
fn given_a_locked_up_engine_when_the_title_is_made_then_it_says_so() {
    let mut debug = DebugView::default();
    debug.gx_commands.lines = vec![line(0x11, &[]); 2];
    debug.gx_commands.total = 2;
    debug.gx_commands.locked = true;
    assert_eq!(gx_title(&debug), "3D LOCKED 1-2/2");
}

// ----------------------------------------------------------------------------------- network

#[test]
fn given_the_network_off_when_drawing_then_the_panel_does_not_name_it() {
    assert!(!panel_of(App::new(size())).contains("network"));
}

#[test]
fn given_the_network_on_when_a_program_joins_then_the_panel_says_what_is_open() {
    let line = |station, open| network_text(Some(Status { station, open }));
    assert_eq!(line(Station::Unknown, 0), "\nnetwork on, not joined");
    assert_eq!(line(Station::Authenticated, 0), "\nnetwork on, not joined");
    // The most there can be still fits the panel's 24 cells.
    assert_eq!(line(Station::Associated, 96), "\nnetwork joined, 96 open");
}

#[test]
fn given_a_volume_key_when_drawing_then_the_panel_shows_the_volume_for_a_while() {
    let mut app = App::new(size());
    let before = panel_text(&mut app, &mut direct());
    app.apply(Action::Volume(-30));
    let changed = panel_text(&mut app, &mut direct());
    run_frames(&mut app, VOLUME_SHOWN_FRAMES);
    let later = panel_text(&mut app, &mut direct());
    let shown = [before, changed, later].map(|text| text.contains("volume 70%"));
    assert_eq!(shown, [false, true, false]);
}

/// The panel's two lines on the speed, for a run with this much silence.
fn speed_lines(silence: Option<Duration>) -> String {
    let report = Report {
        percent: 87,
        slowest: Duration::from_micros(21_340),
        silence,
    };
    speed_text(Some(report), 3)
}

#[test]
fn given_a_report_when_the_panel_is_written_then_it_says_the_speed_the_slowest_frame_and_the_gaps()
{
    assert_eq!(speed_lines(None), "\nspeed 87%, 21.3ms max\n3D x3");
    assert_eq!(
        speed_lines(Some(Duration::from_millis(120))),
        "\nspeed 87%, 21.3ms max\nsound gaps 120ms, 3D x3"
    );
    assert_eq!(speed_text(None, 3), "");
}

#[test]
fn given_a_snapshot_with_a_report_when_it_is_drawn_then_the_panel_has_the_speed_and_the_threads() {
    let executor = crate::executor::FrameExecutor::with_threads(2).expect("a pool");
    let mut snapshot = snapshot_of(&mut App::new(size()).with_executor(executor));
    snapshot.speed = Some(Report {
        percent: 87,
        slowest: Duration::from_micros(21_340),
        silence: None,
    });
    let mut terminal = Terminal::new(TestBackend::new(120, 50)).expect("test backend");
    direct()
        .present(&snapshot, &mut terminal, &mut Vec::new())
        .expect("drawn");
    let text = terminal.backend().to_string();
    let lines = ["speed 87%, 21.3ms max", "3D x2"];
    assert_eq!(lines.map(|line| text.contains(line)), [true; 2], "{text}");
}

#[test]
fn given_a_speed_other_than_normal_when_drawn_then_the_panel_says_it() {
    let mut app = App::new(size());
    let normal = drawn(&snapshot_of(&mut app));
    app.apply(Action::Key(KeyEvent::from(KeyCode::Char(']'))));
    let faster = drawn(&snapshot_of(&mut app));
    assert!(!normal.contains("running at"), "{normal}");
    assert!(faster.contains("running at 1.5x"), "{faster}");
}

/// What a terminal shows of `snapshot`.
fn drawn(snapshot: &Snapshot) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 50)).expect("test backend");
    direct()
        .present(snapshot, &mut terminal, &mut Vec::new())
        .expect("drawn");
    terminal.backend().to_string()
}

#[test]
fn given_an_esc_when_drawn_then_the_panel_asks_for_another_on_its_first_line() {
    let mut app = App::new(size());
    let before = drawn(&snapshot_of(&mut app));
    app.apply(Action::Leave);
    let after = drawn(&snapshot_of(&mut app));
    let asks = |text: &str| {
        text.lines()
            .position(|line| line.contains("Esc again to leave"))
    };
    assert_eq!((asks(&before), asks(&after)), (None, Some(1)), "{after}");
}
