// SPDX-License-Identifier: Apache-2.0
//! The renderer: a [`Snapshot`] of what the emu side decided, written to the terminal.
//!
//! The renderer makes no emulation decision (AGENTS.md §2 rule 12). The pixels it sends are the
//! ones the model chose to show (backlight, cursor overlay), the layout is the model's, and what
//! it adds is only what it owns: the transfer medium and its label.

use crate::audio::volume::Volume;
use crate::debugger::{DebugView, GX_LINE_PARAMS, GxLine, Panel};
use crate::input::FALLBACK_HOLD_FRAMES;
use crate::kitty;
use crate::layout::Areas;
use crate::net::Status;
use crate::placeholder::ScreenImage;
use crate::speed::{GameSpeed, Report};
use crate::transfer::{NoShm, ShmSink, Transfer};
use crate::wireframe::Wireframe;
use anyhow::anyhow;
use ninge_core::Station;
use ninge_core::debug::command_name;
use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use std::io::Write;

/// Image id of the top screen.
pub const TOP_IMAGE_ID: u32 = 1;
/// Image id of the bottom screen.
pub const BOTTOM_IMAGE_ID: u32 = 2;

/// Everything the renderer needs for one frame, as plain data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The top screen as shown: black while its backlight is off.
    pub top: Vec<u32>,
    /// The bottom screen as shown: black while its backlight is off, with the cursor's crosshair
    /// over it. Both are empty while `areas` is `None`, since nothing is sent then.
    pub bottom: Vec<u32>,
    /// The layout, `None` when the terminal is too small to show a screen.
    pub areas: Option<Areas>,
    /// False when the cell size is a guess, which the panel says.
    pub px_known: bool,
    /// Whether the terminal reports key release; without it the panel warns.
    pub key_release_reported: bool,
    /// Where the virtual cursor is while cursor mode is on, for the panel.
    pub cursor: Option<(u8, u8)>,
    /// Whether the gamepad library started.
    pub pad_available: bool,
    /// How many pads are plugged in.
    pub pads_connected: u32,
    /// Whether the run is paused because the terminal is not focused, which the panel says.
    pub paused: bool,
    /// What the panel says about the network, `None` while it is off.
    pub network: Option<Status>,
    /// The volume, for a while after it changed.
    pub volume: Option<Volume>,
    /// How well the run keeps up, `None` in its first second and without a program.
    pub speed: Option<Report>,
    /// How many threads draw 3D.
    pub threads_3d: usize,
    /// How fast the user has the machine run.
    pub game_speed: GameSpeed,
    /// Whether another Esc leaves for the start screen.
    pub leave_asked: bool,
    /// What the debugger panels show, filled on the emu thread from `Inspect`.
    pub debug: DebugView,
}

/// The network's line in the panel, short enough not to wrap; empty while the network is off.
fn network_text(network: Option<Status>) -> String {
    match network {
        None => String::new(),
        Some(Status {
            station: Station::Associated,
            open,
        }) => format!("\nnetwork joined, {open} open"),
        Some(_) => "\nnetwork on, not joined".to_string(),
    }
}

/// The panel's lines on how well the run keeps up; empty while that is not known. They are
/// about as wide as the registers.
fn speed_text(speed: Option<Report>, threads: usize) -> String {
    let Some(speed) = speed else {
        return String::new();
    };
    let sound = match speed.silence {
        Some(silence) => format!("sound gaps {}ms, ", silence.as_millis()),
        None => String::new(),
    };
    format!(
        "\nspeed {}%, {:.1}ms max\n{sound}3D x{threads}",
        speed.percent,
        speed.slowest.as_secs_f64() * 1000.0
    )
}

/// The registers panel's text: the ARM9's registers two to a row, its next address and CPSR, the
/// ARM7's next address. Empty without a machine.
fn registers_text(debug: &DebugView) -> String {
    if !debug.present {
        return String::new();
    }
    let (a9, a7) = (&debug.registers.arm9, &debug.registers.arm7);
    let halted = |halted: bool| if halted { " halted" } else { "" };
    let mut text = format!("ARM9{}\n", halted(a9.halted));
    (0..8).for_each(|n| {
        text.push_str(&format!(
            "r{n:<2}{:08x} r{:<2}{:08x}\n",
            a9.regs[n],
            n + 8,
            a9.regs[n + 8]
        ));
    });
    text.push_str(&format!(
        "pc {:08x} ps {:08x}\nARM7 pc {:08x}{}\n",
        a9.next_pc,
        a9.cpsr,
        a7.next_pc,
        halted(a7.halted)
    ));
    text
}

/// The disassembly panel's text: one line for each instruction, `>` on the next one to run.
fn disasm_text(debug: &DebugView) -> String {
    let next = debug.registers.arm9.next_pc;
    debug
        .disasm
        .lines
        .iter()
        .map(|line| {
            let mark = if line.addr == next { '>' } else { ' ' };
            format!("{mark}{:08x} {}", line.addr, line.instruction)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One 3D command as a line of at most `width` cells: the mnemonic and the parameter words in hex,
/// cut with a `+` where the line does not fit or the command has more words than the view keeps.
fn gx_line_text(line: &GxLine, width: usize) -> String {
    let mut text = match command_name(line.id) {
        Some(name) => name.to_string(),
        None => format!("?? {:02x}", line.id),
    };
    let shown = usize::from(line.count).min(GX_LINE_PARAMS);
    line.params[..shown]
        .iter()
        .for_each(|word| text.push_str(&format!(" {word:08x}")));
    if usize::from(line.count) > shown {
        text.push_str(" +");
    }
    if text.chars().count() > width {
        text = text.chars().take(width.saturating_sub(1)).collect();
        text.push('+');
    }
    text
}

/// The 3D command panel's text: one line for each command of the window, cut to `width`.
fn gx_text(debug: &DebugView, width: usize) -> String {
    debug
        .gx_commands
        .lines
        .iter()
        .map(|line| gx_line_text(line, width))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The 3D command panel's title: which commands of how many, and how many the log lost.
fn gx_title(debug: &DebugView) -> String {
    let view = &debug.gx_commands;
    let lost = match view.dropped {
        0 => String::new(),
        n => format!(" +{n} lost"),
    };
    // A locked-up engine never swaps: the list is the frame it locked up in.
    let name = if view.locked {
        "3D LOCKED"
    } else {
        "3D commands"
    };
    match view.lines.len() {
        0 => format!("{name} 0{lost}"),
        n => format!(
            "{name} {}-{}/{}{lost}",
            view.first + 1,
            view.first as usize + n,
            view.total
        ),
    }
}

/// What the keys of the debugger do, on the bottom border of its lower slot.
const HELP: &str = "f focus v view PgUp/Dn";

/// Writes snapshots to the terminal. `S` is where shared-memory frames are written.
pub struct Renderer<S = NoShm> {
    transfer: Transfer,
    sink: S,
}

impl<S: ShmSink> Renderer<S> {
    /// A renderer that sends frames the `transfer` way, writing shared-memory frames through
    /// `sink`.
    pub fn new(sink: S, transfer: Transfer) -> Self {
        Self { transfer, sink }
    }

    /// The medium frames go over now; it turns to zlib for good if a shared-memory write
    /// fails.
    pub fn transfer(&self) -> &Transfer {
        &self.transfer
    }

    /// The graphics bytes for `snapshot`: each screen's pixels with its virtual placement.
    /// Re-transmitting an image deletes its placements, so every frame places both again.
    /// Nothing is sent when the terminal is too small to show the screens.
    pub fn graphics(&mut self, snapshot: &Snapshot) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(areas) = snapshot.areas {
            out.extend(self.send(TOP_IMAGE_ID, &snapshot.top, areas.top));
            out.extend(self.send(BOTTOM_IMAGE_ID, &snapshot.bottom, areas.bottom));
        }
        out
    }

    /// One screen over the current medium. A failed shared-memory write is not retried:
    /// this frame and every later one go as zlib, and the panel says why.
    fn send(&mut self, image_id: u32, pixels: &[u32], area: Rect) -> Vec<u8> {
        if self.transfer == Transfer::Shm {
            match self.sink.put(&kitty::rgb24(pixels)) {
                Ok(name) => {
                    return kitty::transmit_shm(image_id, &name, area.width, area.height);
                }
                Err(e) => self.transfer = Transfer::direct(format!("shm write failed: {e}")),
            }
        }
        kitty::transmit(image_id, pixels, area.width, area.height)
    }

    /// Draws the screens and panels.
    pub fn draw(&self, snapshot: &Snapshot, frame: &mut Frame) {
        // Above all else, so that no other line pushes it out of the panel.
        let leave_note = if snapshot.leave_asked {
            "Esc again to leave\n"
        } else {
            ""
        };
        let Some(areas) = snapshot.areas else {
            let text = format!("{leave_note}terminal too small");
            frame.render_widget(Paragraph::new(text), frame.area());
            return;
        };
        frame.render_widget(
            ScreenImage {
                image_id: TOP_IMAGE_ID,
            },
            areas.top,
        );
        frame.render_widget(
            ScreenImage {
                image_id: BOTTOM_IMAGE_ID,
            },
            areas.bottom,
        );
        let note = if snapshot.px_known {
            ""
        } else {
            "\ncell size unknown, assuming 8x16"
        };
        let keys_note = if snapshot.key_release_reported {
            String::new()
        } else {
            format!("\nkey release not reported:\na press holds {FALLBACK_HOLD_FRAMES} frames")
        };
        let cursor_note = match snapshot.cursor {
            Some((x, y)) => format!("\ncursor mode: {x},{y}"),
            None => String::new(),
        };
        let pad_note = if !snapshot.pad_available {
            "\ngamepad unavailable".to_string()
        } else if snapshot.pads_connected == 0 {
            "\nno gamepad connected".to_string()
        } else {
            "\ngamepad connected".to_string()
        };
        // Short enough for one line of the panel.
        let paused_note = if snapshot.paused {
            "\npaused: not focused"
        } else {
            ""
        };
        let speed_note = speed_text(snapshot.speed, snapshot.threads_3d);
        let network_note = network_text(snapshot.network);
        let volume_note = match snapshot.volume {
            Some(volume) => format!("\nvolume {volume}"),
            None => String::new(),
        };
        let game_speed_note = match snapshot.game_speed {
            GameSpeed::NORMAL => String::new(),
            speed => format!("\nrunning at {speed}"),
        };
        let debug = &snapshot.debug;
        let broken_note = if debug.broken { "\nBREAK" } else { "" };
        let title = |panel: Panel, name: &str| match debug.panel.panel == panel {
            true => format!("{name} *"),
            false => name.to_string(),
        };
        frame.render_widget(
            Paragraph::new(format!(
                "{leave_note}{}{speed_note}{note}{keys_note}{cursor_note}{pad_note}{network_note}{volume_note}{game_speed_note}{paused_note}{broken_note}\n{}",
                self.transfer.label(),
                registers_text(debug)
            ))
            .wrap(Wrap { trim: false })
            .block(
                Block::new()
                    .borders(Borders::ALL)
                    .title(title(Panel::Registers, "Registers")),
            ),
            areas.registers,
        );
        let width = usize::from(areas.disasm.width.saturating_sub(2));
        let lower = debug.panel.lower;
        match lower {
            Panel::Wireframe => frame.render_widget(
                Wireframe {
                    view: &debug.wireframe,
                    title: title(lower, "Wireframe"),
                    help: HELP,
                },
                areas.disasm,
            ),
            _ => {
                let (title_text, body) = match lower {
                    Panel::GxCommands => (gx_title(debug), gx_text(debug, width)),
                    _ => ("Disassembly".to_string(), disasm_text(debug)),
                };
                frame.render_widget(
                    Paragraph::new(body).block(
                        Block::new()
                            .borders(Borders::ALL)
                            .title(title(lower, &title_text))
                            .title_bottom(HELP),
                    ),
                    areas.disasm,
                );
            }
        }
    }

    /// One tick: write the graphics to `gfx`, then draw with ratatui.
    pub fn present<B: Backend, W: Write>(
        &mut self,
        snapshot: &Snapshot,
        terminal: &mut Terminal<B>,
        gfx: &mut W,
    ) -> anyhow::Result<()> {
        gfx.write_all(&self.graphics(snapshot))?;
        gfx.flush()?;
        terminal
            .draw(|f| self.draw(snapshot, f))
            .map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
