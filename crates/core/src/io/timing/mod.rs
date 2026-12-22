// SPDX-License-Identifier: Apache-2.0
//! The display's position in the frame and the registers that report it: VCOUNT and each CPU's
//! DISPSTAT (`docs/hw/display-timing.md`).
//!
//! The scheduler fires one event at the start of every line and one at the point in the line
//! where HBlank begins; this module holds what those events change and says which interrupt
//! requests they raise. The machine delivers the requests.
//!
//! One instance serves both CPUs: VCOUNT is shared and DISPSTAT is one per CPU, so the accessors
//! are generic over which CPU asks. That is the "seen by both CPUs" class of `AGENTS.md` §4
//! ("Per-CPU devices"), whatever per-CPU registers sit inside.

use crate::io::device::{Checked, Cx, Device, Effect, StateTimes, Width, read_bytes, write_bytes};
use crate::io::irq::{HBLANK_IRQ, Requests, VBLANK_IRQ, VCOUNT_IRQ};
use crate::scheduler::{FRAME_CYCLES, HBLANK_START_CYCLES, LINE_CYCLES};
use serde::{Deserialize, Serialize};

/// DISPSTAT, at `0400_0004h` (`display-timing.md`, "Registers").
pub const DISPSTAT_ADDR: u32 = 0x0400_0004;
/// VCOUNT, at `0400_0006h` (`display-timing.md`, "Registers").
pub const VCOUNT_ADDR: u32 = 0x0400_0006;
/// VCOUNT's offset in the register space of [`Timing`], which starts at DISPSTAT.
const VCOUNT_OFFSET: u32 = VCOUNT_ADDR - DISPSTAT_ADDR;
/// VCOUNT bits 0-8, the line; the rest is not used.
const VCOUNT_MASK: u16 = 0x01FF;

/// Lines in a frame (`display-timing.md`, "Frame layout").
pub const LINES: u16 = 263;
/// The first VBlank line: lines 0-191 are visible (`display-timing.md`, "Frame layout").
pub const FIRST_VBLANK_LINE: u16 = 192;
/// The line at whose start the rendering engine begins a frame: 48 lines ahead of the first visible
/// one, as RDLINES_COUNT puts it (`rasterizer.md`, "When the hardware draws").
pub const RENDER_START_LINE: u16 = 214;
/// The line at whose start the VBlank flag clears again (`display-timing.md`, "Flags").
// TODO(hw-unverified): the exact cycle within the line is not stated
// (`display-timing.md`, "Unverified").
pub const VBLANK_END_LINE: u16 = 262;

/// The lines in which a write to VCOUNT counts, for the line it is made in and for the value
/// (`display-timing.md`, "Writing VCOUNT").
const WRITE_LINES: core::ops::RangeInclusive<u16> = 202..=212;
/// The host's frame ends after this many lines even when VCOUNT never comes back to 0, so a program
/// that sets it back for ever cannot hold the host (`display-timing.md`, "Writing VCOUNT").
pub const MAX_FRAME_LINES: u16 = 2 * LINES;

/// The first master time at or after `time` at which line 192 begins, the start of VBlank, when
/// the frames start `shift` lines after the multiples of `FRAME_CYCLES` ([`Timing::shift`]). A line
/// starts at every multiple of `LINE_CYCLES`, so the frame position is a function of the time and
/// the shift (`scheduler.md`, "Savestate checks"). The geometry engine waits for it before it swaps
/// buffers (`geometry-engine.md`, "SWAP_BUFFERS").
pub(crate) const fn next_vblank_start(time: u64, shift: u16) -> u64 {
    let vblank = ((FIRST_VBLANK_LINE + shift) % LINES) as u64 * LINE_CYCLES;
    let frame_start = time - time % FRAME_CYCLES;
    if time - frame_start <= vblank {
        frame_start + vblank
    } else {
        frame_start + FRAME_CYCLES + vblank
    }
}

/// DISPSTAT bit 0: VBlank flag (`display-timing.md`, "DISPSTAT bits").
pub const VBLANK_FLAG: u16 = 1 << 0;
/// DISPSTAT bit 1: HBlank flag.
pub const HBLANK_FLAG: u16 = 1 << 1;
/// DISPSTAT bit 2: VCount-match flag.
pub const VCOUNT_FLAG: u16 = 1 << 2;
/// DISPSTAT bit 3: VBlank IRQ enable.
pub const VBLANK_IRQ_ENABLE: u16 = 1 << 3;
/// DISPSTAT bit 4: HBlank IRQ enable.
pub const HBLANK_IRQ_ENABLE: u16 = 1 << 4;
/// DISPSTAT bit 5: VCount IRQ enable.
pub const VCOUNT_IRQ_ENABLE: u16 = 1 << 5;
/// DISPSTAT bit 7: bit 8 of the VCount setting.
const SETTING_MSB: u16 = 1 << 7;
/// DISPSTAT bits 8-15: bits 0-7 of the VCount setting.
const SETTING_LOW_SHIFT: u32 = 8;
/// The DISPSTAT bits software can write: the enables, the setting's top bit and its low byte
/// (`display-timing.md`, "DISPSTAT bits").
pub const WRITABLE: u16 = VBLANK_IRQ_ENABLE
    | HBLANK_IRQ_ENABLE
    | VCOUNT_IRQ_ENABLE
    | SETTING_MSB
    | (0xFF << SETTING_LOW_SHIFT);

/// One CPU's DISPSTAT: what it wrote, and its own VCount-match flag, which follows its own
/// setting (`display-timing.md`, "Flags").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Stat {
    /// The writable bits as written.
    control: u16,
    vcount_match: bool,
}

impl Stat {
    const fn new() -> Self {
        Self {
            control: 0,
            vcount_match: false,
        }
    }

    /// The 9-bit VCount setting: bit 7 is its top bit, bits 8-15 its low byte.
    fn setting(self) -> u16 {
        ((self.control >> SETTING_LOW_SHIFT) & 0xFF) | ((self.control & SETTING_MSB) << 1)
    }

    /// The IF mask for `enable` when this CPU has it set.
    fn if_enabled(self, enable: u16, request: u32) -> u32 {
        match self.control & enable {
            0 => 0,
            _ => request,
        }
    }
}

/// VCOUNT, the flags both CPUs share, and each CPU's DISPSTAT. Plain data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timing {
    vcount: u16,
    /// What VCOUNT was written in this line; the next line start takes it.
    written: Option<u16>,
    /// How many lines the frames start after the multiples of `FRAME_CYCLES`, below [`LINES`]:
    /// what the VCOUNT writes so far have added.
    shift: u16,
    /// Lines begun since the host's frame ended, below [`MAX_FRAME_LINES`].
    frame_lines: u16,
    vblank: bool,
    hblank: bool,
    // TODO(hw-unverified): each CPU has its own enables and setting; GBATEK lists the register
    // for both but does not say they are separate (`display-timing.md`, "Unverified").
    arm9: Stat,
    arm7: Stat,
}

impl Timing {
    /// The display at the start of line 0 with everything else 0.
    // TODO(hw-unverified): the reset values are not stated (`display-timing.md`, "Unverified").
    pub fn new() -> Self {
        Self {
            vcount: 0,
            written: None,
            shift: 0,
            frame_lines: 0,
            vblank: false,
            hblank: false,
            arm9: Stat::new(),
            arm7: Stat::new(),
        }
    }

    /// VCOUNT: the current line, 0-262.
    pub fn vcount(&self) -> u16 {
        self.vcount
    }

    /// How many lines the frames start after the multiples of `FRAME_CYCLES`.
    pub(crate) fn shift(&self) -> u16 {
        self.shift
    }

    /// Whether the line that just began ends the host's frame: it is line 0, or the frame has
    /// gone on for [`MAX_FRAME_LINES`].
    pub(crate) fn frame_ended(&self) -> bool {
        self.frame_lines == 0
    }

    /// The line after this one: the one VCOUNT was set to, when both are in the lines a write
    /// counts in, else the next one. A write moves the frame, so the shift takes the difference.
    // TODO(hw-unverified): the written line is the next one, not the one after it; the line grid
    // stays; a write outside lines 202-212 is dropped (`display-timing.md`, "Unverified").
    fn next_line(&mut self) -> u16 {
        let next = (self.vcount + 1) % LINES;
        let set = self
            .written
            .take()
            .filter(|line| WRITE_LINES.contains(line) && WRITE_LINES.contains(&self.vcount));
        let line = set.unwrap_or(next);
        self.shift = (self.shift + LINES + next - line) % LINES;
        line
    }

    /// DISPSTAT as the ARM9 reads it when `ARM9`, else as the ARM7 does.
    pub fn dispstat<const ARM9: bool>(&self) -> u16 {
        let stat = self.stat::<ARM9>();
        let flags = [
            (self.vblank, VBLANK_FLAG),
            (self.hblank, HBLANK_FLAG),
            (stat.vcount_match, VCOUNT_FLAG),
        ]
        .iter()
        .filter(|&&(set, _)| set)
        .fold(0, |bits, &(_, flag)| bits | flag);
        stat.control | flags
    }

    fn stat<const ARM9: bool>(&self) -> &Stat {
        match ARM9 {
            true => &self.arm9,
            false => &self.arm7,
        }
    }

    fn stat_mut<const ARM9: bool>(&mut self) -> &mut Stat {
        match ARM9 {
            true => &mut self.arm9,
            false => &mut self.arm7,
        }
    }

    /// A new line begins: VCOUNT advances (262 wraps to 0) or takes what was written to it
    /// (`display-timing.md`, "Writing VCOUNT"), the HBlank flag clears, the VBlank
    /// flag follows the line, and each CPU's VCount-match flag is compared again
    /// (`display-timing.md`, "Flags"). Returns the requests of the flags that rose.
    // TODO(hw-unverified): the VCount-match flag is evaluated only here, not on a write to the
    // setting; the VBlank IRQ is raised at the line start (`display-timing.md`, "Unverified").
    pub(crate) fn line_started(&mut self) -> Requests {
        self.vcount = self.next_line();
        self.frame_lines = match self.vcount {
            0 => 0,
            _ => (self.frame_lines + 1) % MAX_FRAME_LINES,
        };
        self.hblank = false;
        let was_vblank = self.vblank;
        self.vblank = (FIRST_VBLANK_LINE..VBLANK_END_LINE).contains(&self.vcount);
        let vblank_rose = self.vblank && !was_vblank;
        let vcount = self.vcount;
        let mut requests = Requests::default();
        [
            (&mut self.arm9, &mut requests.arm9),
            (&mut self.arm7, &mut requests.arm7),
        ]
        .into_iter()
        .for_each(|(stat, mask)| {
            let matched = stat.setting() == vcount;
            let rose = matched && !stat.vcount_match;
            stat.vcount_match = matched;
            *mask |= match vblank_rose {
                true => stat.if_enabled(VBLANK_IRQ_ENABLE, VBLANK_IRQ),
                false => 0,
            } | match rose {
                true => stat.if_enabled(VCOUNT_IRQ_ENABLE, VCOUNT_IRQ),
                false => 0,
            };
        });
        requests
    }

    /// HBlank begins in the current line: the flag sets and each CPU with the enable gets a
    /// request (`display-timing.md`, "Flags", "Interrupt requests").
    // TODO(hw-unverified): the HBlank flag and request also occur in the VBlank lines
    // (`display-timing.md`, "Unverified").
    pub(crate) fn hblank_started(&mut self) -> Requests {
        self.hblank = true;
        Requests {
            arm9: self.arm9.if_enabled(HBLANK_IRQ_ENABLE, HBLANK_IRQ),
            arm7: self.arm7.if_enabled(HBLANK_IRQ_ENABLE, HBLANK_IRQ),
        }
    }

    /// The byte at `offset` of DISPSTAT or VCOUNT for the ARM9 when `ARM9`, else the ARM7; 0
    /// where no register is.
    fn read_byte<const ARM9: bool>(&self, offset: u32) -> u8 {
        let (value, base) = match offset {
            0 | 1 => (self.dispstat::<ARM9>(), 0),
            VCOUNT_OFFSET | 3 => (self.vcount, VCOUNT_OFFSET),
            _ => return 0,
        };
        (value >> (8 * (offset - base))) as u8
    }

    /// Writes a byte of DISPSTAT; the flags and the unused bit 6 ignore it. A byte of VCOUNT waits
    /// for the next line start, joined to the other byte.
    // TODO(hw-unverified): a write to a flag bit or bit 6 changes nothing; VCOUNT reads the old line
    // until the next begins, and the last write of either CPU counts (`display-timing.md`,
    // "Unverified").
    fn write_byte<const ARM9: bool>(&mut self, offset: u32, value: u8) {
        if let VCOUNT_OFFSET | 3 = offset {
            let line = self.written.unwrap_or(self.vcount);
            let byte = u16::from(value);
            self.written = Some(match offset {
                VCOUNT_OFFSET => line & 0xFF00 | byte,
                _ => line & 0x00FF | (byte << 8 & VCOUNT_MASK),
            });
            return;
        }
        let stat = self.stat_mut::<ARM9>();
        match offset {
            0 => {
                stat.control = (stat.control & 0xFF00) | (u16::from(value) & WRITABLE & 0x00FF);
            }
            1 => {
                stat.control = (stat.control & 0x00FF) | (u16::from(value) << SETTING_LOW_SHIFT);
            }
            _ => {}
        }
    }

    /// Whether VCOUNT and the HBlank flag are what the line events have made them by master time
    /// `time`: every line start up to it has fired, and so has every HBlank start. A machine that is
    /// settled has this at its master time; `line_started` adds one to VCOUNT and never looks at
    /// the time, so a value that is wrong stays wrong (`state-contents.md`).
    pub(crate) fn follows(&self, time: u64) -> bool {
        let line = (time / LINE_CYCLES + u64::from(LINES - self.shift)) % u64::from(LINES);
        u64::from(self.vcount) == line && self.hblank == (time % LINE_CYCLES >= HBLANK_START_CYCLES)
    }

    /// Whether decoded state could have been reached: VCOUNT is a line, the VBlank flag agrees
    /// with it, and each DISPSTAT holds only writable bits. A savestate that decodes to
    /// anything else is corrupt (`savestate`).
    pub(crate) fn is_well_formed(&self) -> bool {
        self.vcount < LINES
            && self.shift < LINES
            && self.frame_lines < MAX_FRAME_LINES
            && self.written.is_none_or(|line| line <= VCOUNT_MASK)
            && self.vblank == (FIRST_VBLANK_LINE..VBLANK_END_LINE).contains(&self.vcount)
            && (self.arm9.control | self.arm7.control) & !WRITABLE == 0
    }
}

#[cfg(test)]
impl Timing {
    /// Sets VCOUNT unchecked, to build a corrupt state in a test.
    pub(crate) fn set_vcount_for_test(&mut self, vcount: u16) {
        self.vcount = vcount;
    }

    /// Sets the VBlank flag unchecked, to build a corrupt state in a test.
    pub(crate) fn set_vblank_for_test(&mut self, vblank: bool) {
        self.vblank = vblank;
    }

    /// Sets the HBlank flag unchecked, to build a corrupt state in a test.
    pub(crate) fn set_hblank_for_test(&mut self, hblank: bool) {
        self.hblank = hblank;
    }

    /// Sets the ARM7's stored DISPSTAT bits unchecked, to build a corrupt state in a test.
    pub(crate) fn set_arm7_control_for_test(&mut self, control: u16) {
        self.arm7.control = control;
    }
}

impl Checked for Timing {
    /// The registers on their own, and the line and the HBlank flag against the time the line
    /// events have reached ([`Timing::follows`]), when the machine runs a program
    /// (`state-contents.md`).
    fn well_formed(&self, times: StateTimes) -> bool {
        self.is_well_formed() && times.lines.is_none_or(|time| self.follows(time))
    }
}

/// One instance serves both CPUs ("seen by both CPUs", `AGENTS.md` §4). Its registers are bytes;
/// a wider access is split into them.
impl<const ARM9: bool> Device<ARM9> for Timing {
    fn peek(&self, offset: u32, width: Width, _cx: Cx<'_>) -> u32 {
        read_bytes(offset, width, |at| self.read_byte::<ARM9>(at))
    }

    fn write(&mut self, offset: u32, width: Width, value: u32, _cx: Cx<'_>) -> Effect {
        write_bytes(offset, width, value, |at, byte| {
            self.write_byte::<ARM9>(at, byte);
            Effect::default()
        })
    }
}

impl Default for Timing {
    fn default() -> Self {
        Self::new()
    }
}
