// SPDX-License-Identifier: Apache-2.0
//! The debugger's data path through the thread split (#322, part 5; panels #56-#59).
//!
//! [`ninge_core::debug::Inspect`] borrows the machine, which lives on the emu thread, so a panel
//! cannot hold it. The emu thread fills plain-data view models from it ([`DebugView::fill`]) and
//! publishes them inside the [`crate::render::Snapshot`] through the same hand-off as the screens;
//! the render thread draws from the snapshot alone. What a panel owns — which panel shows, how far
//! it is scrolled — is [`PanelState`], kept in [`crate::app::App`] and copied into the snapshot, so
//! the logic here needs no terminal.
//!
//! A view is filled only while its panel is on screen ([`Shown`]): the emu thread pays for what is
//! drawn and nothing else, which a memory or VRAM viewer (#57-#59), far costlier than 24
//! instructions, needs before it is added. [`PanelState::panel`] is the panel that has the focus.
//!
//! The right column has two slots. The upper one is the registers. The lower one is one of the
//! panels in [`LOWER_PANELS`], and [`PanelState::cycle_lower`] steps through them; the focus moves
//! between the two slots ([`PanelState::next_panel`]), and a scroll applies to the focused panel
//! when it is one that scrolls (the disassembly and the 3D command list).

use ninge_core::Machine;
use ninge_core::debug::{Disassembled, Inspect, LoggedCommand, MAX_POLYGON_VERTICES, Outline};

/// How many instructions the disassembly view holds.
pub const DISASM_LINES: usize = 24;

/// How many commands the command list has now, for holding its scroll in range.
pub fn gx_total(inspect: &Inspect<'_>) -> u32 {
    inspect.gpu3d().listed_commands().len()
}

/// How many 3D commands the command view holds: more than any panel shows rows.
pub const GX_LINES: usize = 64;

/// How many parameter words of a command a line keeps. The panel is at most 28 cells wide, so no
/// line shows more than a few.
pub const GX_LINE_PARAMS: usize = 8;

/// The debugger panels this module has data for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    /// The two CPUs' registers.
    #[default]
    Registers,
    /// The ARM9's instructions around the next one to run.
    Disassembly,
    /// The geometry commands the 3D engine ran in the last complete frame.
    GxCommands,
    /// The outline of every polygon of that frame.
    Wireframe,
}

/// The panels the lower slot cycles through, in order.
pub const LOWER_PANELS: [Panel; 3] = [Panel::Disassembly, Panel::GxCommands, Panel::Wireframe];

/// What the panels own: which one has the focus, what the lower slot shows and how far the two
/// lists that scroll are scrolled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelState {
    /// The panel with the focus: the registers or the lower slot's.
    pub panel: Panel,
    /// What the lower slot shows, one of [`LOWER_PANELS`].
    pub lower: Panel,
    /// Instructions the disassembly starts past the next one to run (negative is before it).
    pub scroll: i32,
    /// The 3D command the list starts at (0 is the first of the frame).
    pub gx_scroll: i32,
}

impl Default for PanelState {
    /// The registers have the focus and the lower slot shows the disassembly.
    fn default() -> Self {
        Self {
            panel: Panel::Registers,
            lower: Panel::Disassembly,
            scroll: 0,
            gx_scroll: 0,
        }
    }
}

impl PanelState {
    /// Gives the focus to the other slot: the registers or whatever the lower slot shows.
    pub fn next_panel(&mut self) {
        self.panel = match self.panel {
            Panel::Registers => self.lower,
            _ => Panel::Registers,
        };
    }

    /// Shows the next of [`LOWER_PANELS`] in the lower slot, after the last the first again. The
    /// focus stays on the lower slot if it was there.
    pub fn cycle_lower(&mut self) {
        let at = LOWER_PANELS.iter().position(|&p| p == self.lower);
        let next = LOWER_PANELS[at.map_or(0, |n| (n + 1) % LOWER_PANELS.len())];
        if self.panel == self.lower {
            self.panel = next;
        }
        self.lower = next;
    }

    /// Scrolls the focused panel by `rows` lines (negative is up) when it is a list: the
    /// disassembly, by instructions, or the 3D commands, which start at the first of the frame and
    /// do not go before it. The registers and the wireframe have nothing to scroll.
    pub fn scroll_by(&mut self, rows: i32) {
        match self.panel {
            Panel::Disassembly => self.scroll = self.scroll.saturating_add(rows),
            Panel::GxCommands => self.gx_scroll = self.gx_scroll.saturating_add(rows).max(0),
            Panel::Registers | Panel::Wireframe => {}
        }
    }

    /// Holds the command scroll at the last of `total` commands, so that scrolling back up from
    /// the end of the list moves at once.
    pub fn clamp_gx(&mut self, total: u32) {
        let last = i32::try_from(total.saturating_sub(1)).unwrap_or(i32::MAX);
        self.gx_scroll = self.gx_scroll.min(last);
    }

    /// Back to the next instruction to run, or to the first command of the frame.
    pub fn recenter(&mut self) {
        match self.panel {
            Panel::GxCommands => self.gx_scroll = 0,
            _ => self.scroll = 0,
        }
    }
}

/// One CPU as the registers panel shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuView {
    /// r0-r15 in the current mode.
    pub regs: [u32; 16],
    /// The CPSR.
    pub cpsr: u32,
    /// Whether the CPU is halted.
    pub halted: bool,
    /// The address of the instruction that runs next.
    pub next_pc: u32,
}

impl CpuView {
    /// The view of `cpu`'s registers, as `Inspect` gives them.
    fn of<const ARM9: bool>(cpu: &ninge_core::cpu::Cpu<ARM9>) -> Self {
        Self {
            regs: std::array::from_fn(|n| cpu.regs().get(n)),
            cpsr: cpu.regs().cpsr(),
            halted: cpu.halted(),
            next_pc: cpu.next_instruction(),
        }
    }
}

/// Both CPUs, for the registers panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegistersView {
    /// The ARM9.
    pub arm9: CpuView,
    /// The ARM7.
    pub arm7: CpuView,
}

/// Which panels are on screen this frame, so which views a fill pays for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The registers panel.
    pub registers: bool,
    /// The disassembly panel.
    pub disasm: bool,
    /// The 3D command list.
    pub gx_commands: bool,
    /// The polygon wireframe.
    pub wireframe: bool,
}

impl Shown {
    /// Every panel on screen.
    pub const ALL: Self = Self {
        registers: true,
        disasm: true,
        gx_commands: true,
        wireframe: true,
    };

    /// No panel on screen (the terminal has no room, or no area to draw them in).
    pub const NONE: Self = Self {
        registers: false,
        disasm: false,
        gx_commands: false,
        wireframe: false,
    };

    /// The panels on screen when the layout has room for them (`on`): the registers and the one
    /// the lower slot of `state` shows. A view of a panel that is not shown is not filled.
    pub fn of(on: bool, state: PanelState) -> Self {
        Self {
            registers: on,
            disasm: on && state.lower == Panel::Disassembly,
            gx_commands: on && state.lower == Panel::GxCommands,
            wireframe: on && state.lower == Panel::Wireframe,
        }
    }
}

/// The ARM9's instructions, for the disassembly panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisasmView {
    /// The lines, the first being `scroll` instructions past the next one. Each is plain `Copy`
    /// data from `Inspect`; the text is formatted by the renderer when it draws.
    pub lines: Vec<Disassembled>,
}

/// One 3D command as the list shows it: plain `Copy` data, formatted by the renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GxLine {
    /// The command ID.
    pub id: u8,
    /// How many parameter words the command has, which can be more than `params` holds.
    pub count: u8,
    /// The first [`GX_LINE_PARAMS`] parameter words.
    pub params: [u32; GX_LINE_PARAMS],
}

impl GxLine {
    fn of(command: LoggedCommand<'_>) -> Self {
        let mut params = [0; GX_LINE_PARAMS];
        command
            .params
            .iter()
            .zip(params.iter_mut())
            .for_each(|(word, slot)| *slot = *word);
        Self {
            id: command.id,
            // A command has at most 32 parameters.
            count: command.params.len() as u8,
            params,
        }
    }
}

/// The 3D commands of the last complete frame (or the one the hardware locked up in), for the
/// command panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GxCommandsView {
    /// The window of commands, the first being number `first` of the frame.
    pub lines: Vec<GxLine>,
    /// Which command of the frame (from 0) the window starts at, as scrolled and held within the
    /// frame.
    pub first: u32,
    /// How many commands the frame has in the log.
    pub total: u32,
    /// How many more the log could not keep, after those.
    pub dropped: u32,
    /// The 3D hardware has locked up, so the list is the frame it locked up in.
    pub locked: bool,
}

/// The most corners a polygon has, as the core says (a clipped triangle gains up to 7).
pub const WIRE_CORNERS: usize = MAX_POLYGON_VERTICES;

/// One polygon's outline for the wireframe: its corners and what the core decided about it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WirePolygon {
    /// The corners `(x, y)` in 1/256 pixel, y down, the first `count` of them.
    pub points: [(i32, i32); WIRE_CORNERS],
    /// How many of `points` are used.
    pub count: u8,
    /// A wire frame or a line segment.
    pub wire: bool,
    /// Drawn with the translucent polygons.
    pub translucent: bool,
    /// A shadow polygon.
    pub shadow: bool,
}

impl WirePolygon {
    fn of(outline: &Outline) -> Self {
        let mut points = [(0, 0); WIRE_CORNERS];
        outline
            .points()
            .iter()
            .zip(points.iter_mut())
            .for_each(|(corner, slot)| *slot = (corner.x, corner.y));
        Self {
            points,
            count: outline.points().len().min(WIRE_CORNERS) as u8,
            wire: outline.wire,
            translucent: outline.translucent,
            shadow: outline.shadow,
        }
    }

    /// The corners, in drawing order.
    pub fn corners(&self) -> &[(i32, i32)] {
        &self.points[..usize::from(self.count).min(WIRE_CORNERS)]
    }
}

/// The polygons of the last complete 3D frame, for the wireframe panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WireframeView {
    /// One outline for each polygon, in Polygon RAM order.
    pub polygons: Vec<WirePolygon>,
}

/// What the debugger panels show of one frame, as plain data for the render thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugView {
    /// Which panel has the focus and how far the disassembly is scrolled.
    pub panel: PanelState,
    /// Whether a machine is behind the panels; with the dummy pattern they are empty.
    pub present: bool,
    /// Whether the run is stopped by the debugger ([`crate::app::App::broken`]).
    pub broken: bool,
    /// The registers of both CPUs.
    pub registers: RegistersView,
    /// The disassembly of the ARM9.
    pub disasm: DisasmView,
    /// The 3D commands of the last complete frame.
    pub gx_commands: GxCommandsView,
    /// The polygons of that frame.
    pub wireframe: WireframeView,
}

impl DebugView {
    /// Fills the view for `state` from `machine` (`None` while the dummy pattern is shown: the
    /// panels are then empty), only the panels `shown` says are on screen. Nothing allocates once
    /// the lines' `Vec` has grown to [`DISASM_LINES`].
    pub fn fill(
        &mut self,
        machine: Option<&Machine>,
        state: PanelState,
        broken: bool,
        shown: Shown,
    ) {
        self.panel = state;
        self.broken = broken;
        self.present = machine.is_some();
        self.registers = RegistersView::default();
        self.disasm.lines.clear();
        self.gx_commands.lines.clear();
        (
            self.gx_commands.first,
            self.gx_commands.total,
            self.gx_commands.dropped,
            self.gx_commands.locked,
        ) = (0, 0, 0, false);
        self.wireframe.polygons.clear();
        let Some(machine) = machine else {
            return;
        };
        let inspect = machine.inspect();
        if shown.registers {
            self.registers = RegistersView {
                arm9: CpuView::of(inspect.arm9()),
                arm7: CpuView::of(inspect.arm7()),
            };
        }
        if shown.disasm {
            self.fill_disasm(&inspect, state.scroll);
        }
        if shown.gx_commands {
            self.fill_gx_commands(&inspect, state.gx_scroll);
        }
        if shown.wireframe {
            self.wireframe
                .polygons
                .extend(inspect.gpu3d().outlines().map(|o| WirePolygon::of(&o)));
        }
    }

    /// The window of the last complete frame's commands that starts at `scroll`, held so that it
    /// starts at a command that exists.
    fn fill_gx_commands(&mut self, inspect: &Inspect<'_>, scroll: i32) {
        let log = inspect.gpu3d().listed_commands();
        self.gx_commands.locked = inspect.gpu3d().locked_up();
        let (total, dropped) = (log.len(), log.dropped());
        let first = u32::try_from(scroll)
            .unwrap_or(0)
            .min(total.saturating_sub(1));
        self.gx_commands.first = first;
        self.gx_commands.total = total;
        self.gx_commands.dropped = dropped;
        self.gx_commands
            .lines
            .extend(log.skip(first as usize).take(GX_LINES).map(GxLine::of));
    }

    /// The ARM9's instructions, `scroll` past the next one, in its current instruction set.
    fn fill_disasm(&mut self, inspect: &Inspect<'_>, scroll: i32) {
        self.disasm
            .lines
            .extend(inspect.disassemble_arm9(scroll, DISASM_LINES));
    }
}

#[cfg(test)]
mod tests;
