// SPDX-License-Identifier: Apache-2.0
//! The debugger's view models: what the emu thread fills from `Inspect`, and the panel state.

use super::*;

fn smoke_machine() -> Machine {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/build/smoke.nds"),
    )
    .expect("smoke ROM is built");
    crate::source::boot(rom).expect("valid header")
}

fn disassembly_focus() -> PanelState {
    PanelState {
        panel: Panel::Disassembly,
        ..PanelState::default()
    }
}

#[test]
fn given_the_registers_panel_when_the_next_panel_is_asked_then_the_disassembly_has_the_focus() {
    let mut state = PanelState::default();
    state.next_panel();
    assert_eq!(state.panel, Panel::Disassembly);
}

#[test]
fn given_the_disassembly_panel_when_the_next_panel_is_asked_then_the_registers_have_the_focus() {
    let mut state = disassembly_focus();
    state.next_panel();
    assert_eq!(state.panel, Panel::Registers);
}

#[test]
fn given_the_disassembly_focus_when_scrolled_down_and_up_then_the_scroll_follows() {
    let mut state = disassembly_focus();
    state.scroll_by(10);
    state.scroll_by(-3);
    assert_eq!(state.scroll, 7);
}

#[test]
fn given_the_registers_focus_when_scrolled_then_nothing_moves() {
    let mut state = PanelState::default();
    state.scroll_by(10);
    assert_eq!(state.scroll, 0);
}

#[test]
fn given_a_scroll_at_the_limit_when_scrolled_further_then_it_saturates_without_wrapping() {
    let mut state = PanelState {
        panel: Panel::Disassembly,
        scroll: i32::MAX,
        ..PanelState::default()
    };
    state.scroll_by(1);
    assert_eq!(state.scroll, i32::MAX);
}

#[test]
fn given_a_scrolled_disassembly_when_recentered_then_the_scroll_is_zero() {
    let mut state = PanelState {
        panel: Panel::Disassembly,
        scroll: 40,
        ..PanelState::default()
    };
    state.recenter();
    assert_eq!(state.scroll, 0);
}

#[test]
fn given_no_machine_when_filled_then_the_view_is_empty_and_not_present() {
    let mut view = DebugView::default();
    view.fill(None, PanelState::default(), false, Shown::ALL);
    assert_eq!(view, DebugView::default());
}

#[test]
fn given_a_machine_when_filled_then_the_registers_are_what_inspect_says() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), PanelState::default(), false, Shown::ALL);
    let inspect = machine.inspect();
    assert_eq!(
        (
            view.registers.arm9.next_pc,
            view.registers.arm7.next_pc,
            view.present
        ),
        (
            inspect.arm9().next_instruction(),
            inspect.arm7().next_instruction(),
            true
        )
    );
}

#[test]
fn given_a_machine_when_filled_then_the_disassembly_starts_at_the_next_instruction() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), PanelState::default(), false, Shown::ALL);
    assert_eq!(
        (view.disasm.lines.len(), view.disasm.lines[0].addr),
        (DISASM_LINES, machine.inspect().arm9().next_instruction())
    );
}

#[test]
fn given_a_scroll_of_three_when_filled_in_arm_state_then_the_first_line_is_twelve_bytes_on() {
    let machine = smoke_machine();
    let mut state = disassembly_focus();
    state.scroll_by(3);
    let mut view = DebugView::default();
    view.fill(Some(&machine), state, false, Shown::ALL);
    assert_eq!(
        view.disasm.lines[0].addr,
        machine.inspect().arm9().next_instruction().wrapping_add(12)
    );
}

#[test]
fn given_a_machine_when_filled_then_each_line_holds_the_word_memory_has_there() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), PanelState::default(), false, Shown::ALL);
    let line = &view.disasm.lines[1];
    assert_eq!(line.word, machine.inspect().arm9_peek32(line.addr));
}

#[test]
fn given_a_filled_view_when_filled_again_then_the_lines_buffer_is_reused() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), PanelState::default(), false, Shown::ALL);
    let before = view.disasm.lines.as_ptr();
    view.fill(Some(&machine), PanelState::default(), false, Shown::ALL);
    assert_eq!(view.disasm.lines.as_ptr(), before);
}

#[test]
fn given_a_broken_run_when_filled_then_the_view_says_so() {
    let mut view = DebugView::default();
    view.fill(None, PanelState::default(), true, Shown::ALL);
    assert!(view.broken);
}

#[test]
fn given_no_panel_shown_when_filled_then_the_machine_is_present_but_no_view_is_filled() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), PanelState::default(), false, Shown::NONE);
    assert_eq!(
        (view.present, view.registers, view.disasm.lines.len()),
        (true, RegistersView::default(), 0)
    );
}

#[test]
fn given_only_the_registers_shown_when_filled_then_the_disassembly_stays_empty() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    let shown = Shown {
        registers: true,
        ..Shown::NONE
    };
    view.fill(Some(&machine), PanelState::default(), false, shown);
    assert_eq!(
        (view.registers.arm9.next_pc, view.disasm.lines.len()),
        (machine.inspect().arm9().next_instruction(), 0)
    );
}

#[test]
fn given_only_the_disassembly_shown_when_filled_then_the_registers_stay_empty() {
    let machine = smoke_machine();
    let mut view = DebugView::default();
    let shown = Shown {
        disasm: true,
        ..Shown::NONE
    };
    view.fill(Some(&machine), PanelState::default(), false, shown);
    assert_eq!(
        (view.registers, view.disasm.lines.len()),
        (RegistersView::default(), DISASM_LINES)
    );
}

/// The `gxpoly` ROM after 4 frames: its last complete frame ends with SWAP_BUFFERS and holds
/// thousands of commands.
fn gx_machine() -> Machine {
    let rom = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testroms/build/gxpoly.nds"),
    )
    .expect("gxpoly ROM is built");
    let mut machine = crate::source::boot(rom).expect("valid header");
    (0..4).for_each(|_| machine.run_frame(Default::default()));
    machine
}

fn gx_lower() -> PanelState {
    PanelState {
        lower: Panel::GxCommands,
        ..PanelState::default()
    }
}

fn gx_focus() -> PanelState {
    PanelState {
        panel: Panel::GxCommands,
        ..gx_lower()
    }
}

fn gx_shown() -> Shown {
    Shown {
        gx_commands: true,
        ..Shown::NONE
    }
}

fn lower_after(cycles: usize) -> Panel {
    let mut state = PanelState::default();
    (0..cycles).for_each(|_| state.cycle_lower());
    state.lower
}

#[test]
fn given_the_default_state_when_cycled_then_the_lower_slot_goes_through_the_panels_and_wraps() {
    assert_eq!(
        (
            lower_after(0),
            lower_after(1),
            lower_after(2),
            lower_after(3)
        ),
        (
            Panel::Disassembly,
            Panel::GxCommands,
            Panel::Wireframe,
            Panel::Disassembly
        )
    );
}

#[test]
fn given_the_registers_focus_when_the_lower_slot_is_cycled_then_the_focus_stays_on_the_registers() {
    let mut state = PanelState::default();
    state.cycle_lower();
    assert_eq!(
        (state.panel, state.lower),
        (Panel::Registers, Panel::GxCommands)
    );
}

#[test]
fn given_the_lower_slot_focus_when_the_slot_is_cycled_then_the_focus_follows_the_new_panel() {
    let mut state = disassembly_focus();
    state.cycle_lower();
    assert_eq!(
        (state.panel, state.lower),
        (Panel::GxCommands, Panel::GxCommands)
    );
}

#[test]
fn given_the_commands_in_the_lower_slot_when_the_next_panel_is_asked_twice_then_the_focus_goes_there_and_back()
 {
    let mut state = gx_lower();
    state.next_panel();
    let first = state.panel;
    state.next_panel();
    assert_eq!((first, state.panel), (Panel::GxCommands, Panel::Registers));
}

#[test]
fn given_the_command_focus_when_scrolled_then_only_the_command_scroll_moves() {
    let mut state = gx_focus();
    state.scroll_by(10);
    state.scroll_by(-3);
    assert_eq!((state.gx_scroll, state.scroll), (7, 0));
}

#[test]
fn given_the_command_focus_when_scrolled_above_the_first_command_then_it_stops_at_zero() {
    let mut state = gx_focus();
    state.scroll_by(-5);
    assert_eq!(state.gx_scroll, 0);
}

#[test]
fn given_the_disassembly_focus_when_scrolled_then_the_command_scroll_does_not_move() {
    let mut state = disassembly_focus();
    state.scroll_by(4);
    assert_eq!((state.scroll, state.gx_scroll), (4, 0));
}

#[test]
fn given_a_scrolled_command_list_when_recentered_then_it_is_back_at_the_first_command() {
    let mut state = PanelState {
        gx_scroll: 90,
        scroll: 5,
        ..gx_focus()
    };
    state.recenter();
    assert_eq!((state.gx_scroll, state.scroll), (0, 5));
}

#[test]
fn given_the_lower_slot_when_the_shown_set_is_made_then_only_its_panel_is_shown_with_the_registers()
{
    assert_eq!(
        (
            Shown::of(true, PanelState::default()),
            Shown::of(true, gx_lower()),
            Shown::of(false, gx_lower())
        ),
        (
            Shown {
                registers: true,
                disasm: true,
                gx_commands: false,
                wireframe: false
            },
            Shown {
                registers: true,
                disasm: false,
                gx_commands: true,
                wireframe: false
            },
            Shown::NONE
        )
    );
}

#[test]
fn given_no_machine_when_the_commands_are_filled_then_the_view_is_empty() {
    let mut view = DebugView::default();
    view.fill(None, gx_lower(), false, Shown::ALL);
    assert_eq!(view.gx_commands, GxCommandsView::default());
}

#[test]
fn given_the_command_panel_not_shown_when_filled_then_the_command_view_stays_empty() {
    let machine = gx_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), gx_lower(), false, Shown::NONE);
    assert_eq!(view.gx_commands, GxCommandsView::default());
}

#[test]
fn given_a_machine_when_the_commands_are_filled_then_the_window_is_the_frames_first_commands() {
    let machine = gx_machine();
    let inspect = machine.inspect();
    let log = inspect.gpu3d().command_log().last_complete();
    let expected: Vec<GxLine> = log.clone().take(GX_LINES).map(GxLine::of).collect();
    let mut view = DebugView::default();
    view.fill(Some(&machine), gx_lower(), false, gx_shown());
    assert_eq!(
        (
            view.gx_commands.lines,
            view.gx_commands.first,
            view.gx_commands.total
        ),
        (expected, 0, log.len())
    );
}

#[test]
fn given_a_scroll_of_100_when_the_commands_are_filled_then_the_window_starts_at_command_100() {
    let machine = gx_machine();
    let inspect = machine.inspect();
    let fourth = inspect
        .gpu3d()
        .command_log()
        .last_complete()
        .nth(100)
        .map(GxLine::of);
    let mut view = DebugView::default();
    let state = PanelState {
        gx_scroll: 100,
        ..gx_lower()
    };
    view.fill(Some(&machine), state, false, gx_shown());
    assert_eq!(
        (
            view.gx_commands.lines.first().copied(),
            view.gx_commands.first
        ),
        (fourth, 100)
    );
}

#[test]
fn given_a_scroll_past_the_end_when_the_commands_are_filled_then_the_window_holds_the_last_command()
{
    let machine = gx_machine();
    let mut view = DebugView::default();
    let state = PanelState {
        gx_scroll: i32::MAX,
        ..gx_lower()
    };
    view.fill(Some(&machine), state, false, gx_shown());
    let swap = view.gx_commands.lines.last().map(|line| line.id);
    assert_eq!(
        (
            view.gx_commands.lines.len(),
            view.gx_commands.first + 1,
            swap
        ),
        (1, view.gx_commands.total, Some(0x50))
    );
}

#[test]
fn given_a_filled_command_view_when_filled_again_then_the_lines_buffer_is_reused() {
    let machine = gx_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), gx_lower(), false, gx_shown());
    let room = view.gx_commands.lines.capacity();
    view.fill(Some(&machine), gx_lower(), false, gx_shown());
    assert_eq!(view.gx_commands.lines.capacity(), room);
}

#[test]
fn given_a_command_with_more_words_than_a_line_keeps_when_made_a_line_then_the_count_is_the_commands()
 {
    let words: Vec<u32> = (0..32).collect();
    let line = GxLine::of(LoggedCommand {
        id: 0x34,
        params: &words,
    });
    assert_eq!(
        (line.id, line.count, line.params),
        (0x34, 32, [0, 1, 2, 3, 4, 5, 6, 7])
    );
}

fn wireframe_lower() -> PanelState {
    PanelState {
        lower: Panel::Wireframe,
        ..PanelState::default()
    }
}

fn wireframe_shown() -> Shown {
    Shown {
        wireframe: true,
        ..Shown::NONE
    }
}

#[test]
fn given_the_wireframe_in_the_lower_slot_when_the_shown_set_is_made_then_only_it_and_the_registers_are()
 {
    assert_eq!(
        Shown::of(true, wireframe_lower()),
        Shown {
            registers: true,
            wireframe: true,
            ..Shown::NONE
        }
    );
}

#[test]
fn given_the_wireframe_focus_when_scrolled_then_nothing_moves() {
    let mut state = PanelState {
        panel: Panel::Wireframe,
        ..wireframe_lower()
    };
    state.scroll_by(10);
    assert_eq!((state.scroll, state.gx_scroll), (0, 0));
}

#[test]
fn given_a_machine_when_the_wireframe_is_filled_then_each_polygon_has_the_outline_the_core_gives() {
    let machine = gx_machine();
    let inspect = machine.inspect();
    let outlines: Vec<_> = inspect.gpu3d().outlines().collect();
    let mut view = DebugView::default();
    view.fill(Some(&machine), wireframe_lower(), false, wireframe_shown());
    let first = view
        .wireframe
        .polygons
        .first()
        .map(|p| p.corners().to_vec());
    let expected = outlines
        .first()
        .map(|o| o.points().iter().map(|p| (p.x, p.y)).collect());
    assert_eq!(
        (view.wireframe.polygons.len(), !outlines.is_empty(), first),
        (outlines.len(), true, expected)
    );
}

#[test]
fn given_a_polygon_when_made_a_wire_polygon_then_the_core_flags_are_kept() {
    let machine = gx_machine();
    let inspect = machine.inspect();
    let outline = inspect
        .gpu3d()
        .outlines()
        .next()
        .expect("gxpoly has polygons");
    let wire = WirePolygon::of(&outline);
    assert_eq!(
        (
            wire.wire,
            wire.translucent,
            wire.shadow,
            usize::from(wire.count)
        ),
        (
            outline.wire,
            outline.translucent,
            outline.shadow,
            outline.points().len()
        )
    );
}

#[test]
fn given_the_wireframe_not_shown_when_filled_then_the_polygons_stay_empty() {
    let machine = gx_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), wireframe_lower(), false, Shown::NONE);
    assert_eq!(view.wireframe.polygons.len(), 0);
}

#[test]
fn given_no_machine_when_the_wireframe_is_filled_then_the_polygons_are_empty() {
    let mut view = DebugView::default();
    view.fill(None, wireframe_lower(), false, Shown::ALL);
    assert_eq!(view.wireframe.polygons.len(), 0);
}

#[test]
fn given_a_filled_wireframe_when_filled_again_then_the_polygon_buffer_is_reused() {
    let machine = gx_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), wireframe_lower(), false, wireframe_shown());
    let room = view.wireframe.polygons.capacity();
    view.fill(Some(&machine), wireframe_lower(), false, wireframe_shown());
    assert_eq!(view.wireframe.polygons.capacity(), room);
}

#[test]
fn given_a_wireframe_when_the_panel_is_asked_to_show_the_commands_then_the_polygons_are_cleared() {
    let machine = gx_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), wireframe_lower(), false, wireframe_shown());
    view.fill(Some(&machine), gx_lower(), false, gx_shown());
    assert_eq!(view.wireframe.polygons.len(), 0);
}

#[test]
fn given_a_scroll_past_the_end_when_clamped_then_it_holds_at_the_last_command() {
    let mut state = PanelState {
        gx_scroll: 5000,
        ..gx_focus()
    };
    state.clamp_gx(100);
    assert_eq!(state.gx_scroll, 99);
}

#[test]
fn given_a_scroll_inside_the_list_when_clamped_then_it_is_unchanged() {
    let mut state = PanelState {
        gx_scroll: 7,
        ..gx_focus()
    };
    state.clamp_gx(100);
    assert_eq!(state.gx_scroll, 7);
}

#[test]
fn given_an_empty_list_when_clamped_then_the_scroll_is_zero() {
    let mut state = PanelState {
        gx_scroll: 7,
        ..gx_focus()
    };
    state.clamp_gx(0);
    assert_eq!(state.gx_scroll, 0);
}

#[test]
fn given_a_machine_not_locked_up_when_the_commands_are_filled_then_the_view_is_not_marked_locked() {
    let machine = gx_machine();
    let mut view = DebugView::default();
    view.fill(Some(&machine), gx_lower(), false, gx_shown());
    assert!(!view.gx_commands.locked);
}
