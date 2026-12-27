# Display timing: lines, VBlank, HBlank, DISPSTAT and VCOUNT

Sources: GBATEK "DS Video" display dimensions and timings (dot clock, dots and lines per
frame); GBATEK "LCD I/O Display Status and Interrupt Control" (DISPSTAT, VCOUNT) with its DS
notes; GBATEK "DS Interrupts" for the three IE/IF bits (see `interrupts.md`).
Used by: `crates/core/src/io/timing/mod.rs`, `crates/core/src/scheduler/`,
`crates/core/src/io/mod.rs`, `crates/core/src/machine/mod.rs`   Phase: 3 (#104)

The screens are drawn line by line. Each line has a visible part and a blanking part, and the
frame ends with a block of lines that are not shown. Two registers report where the display is
(VCOUNT, DISPSTAT) and three interrupt sources hang off them. Frame length and clocks are in
`scheduler.md`; this note owns the line layout and the registers.

## Registers

| Address | Name | Width | Access | Reset |
|---|---|---|---|---|
| `0400_0004h` | DISPSTAT | 16 | flags R, enables and setting R/W | not stated, 0 here |
| `0400_0006h` | VCOUNT | 16 | R/W (see "Writing VCOUNT") | line 0 at power-on |

Both exist on the ARM9 and on the ARM7. On the ARM9 they belong to engine A's port block
(GBATEK lists the engine A+B pair; only one copy is modeled).

### DISPSTAT bits

| Bits | Meaning | Access |
|---|---|---|
| 0 | VBlank flag: 1 while in the vertical blanking lines | R |
| 1 | HBlank flag: 1 while in the horizontal blanking part of a line | R |
| 2 | VCount-match flag: 1 while VCOUNT equals the VCount setting | R |
| 3 | VBlank IRQ enable | R/W |
| 4 | HBlank IRQ enable | R/W |
| 5 | VCount IRQ enable | R/W |
| 6 | not used on the DS (reads 0; GBATEK says a later model uses it) | R |
| 7 | bit 8 (MSB) of the VCount setting | R/W |
| 8-15 | bits 0-7 of the VCount setting | R/W |

The setting is a 9-bit line number (0-262) split across bit 7 (the top bit) and bits 8-15 (the
low byte). Writable bits are 3, 4, 5, 7 and 8-15 (mask `FFB8h`); a write to a flag or to bit 6
changes nothing.

### VCOUNT bits

| Bits | Meaning |
|---|---|
| 0-8 | the current line, 0-262 |
| 9-15 | not used, read 0 |

## Behavior

### Frame layout

- A line is 355 dots; a dot is 6 bus cycles (the bus clock is the ARM7 clock). A line is
  therefore 2,130 bus cycles, which is 4,260 master cycles (`scheduler.md`, "One master clock").
- A frame is 263 lines: lines 0-191 are visible (256 dots of 355 each), lines 192-262 are the
  71 blanking lines. 263 x 4,260 = 1,120,380 master cycles, the frame length in `scheduler.md`.
- The master clock is 0 at the start of line 0. Line *n* starts at `n x 4,260` into the frame.

### VCOUNT

VCOUNT advances at the start of each line, 0 up to 262, and wraps from 262 to 0 at the start of
the next frame. It reads the same value on both CPUs.

### Writing VCOUNT

Either CPU can write VCOUNT, to synchronize linked consoles. GBATEK's guidance is to write a new
value in the range 202-212 only, and only while the old one is in 202-212 too.

On a DS Lite, 202 written in line 212 made the frame 10 or 11 lines longer (cleancart.nds, #321,
`vcount-write-lines`; one run, which records that the count was in that range and not which it was).

The rest is the model's (see "Unverified"):

- A write takes effect at the start of the next line, which then has the written number instead of
  the old one plus 1; until then VCOUNT reads the old line. So line 212 ends as usual, lines 202-212
  come again, and the frame is 11 lines longer. If the number changed at once it would be 10.
- The lines keep their grid: each still starts at a multiple of 4,260 master cycles. A write moves
  only the numbers, so the frame starts a whole number of lines later or earlier from then on. That
  number (`Timing::shift`, 0-262) with the master time gives the frame position (`scheduler.md`,
  "Savestate checks").
- A write outside the guidance does nothing. The two bytes of the register are joined before the
  value is judged, so writing one byte alone counts too, and the last write in a line counts,
  whichever CPU makes it.
- A SWAP_BUFFERS that waits for the VBlank waits for the moved one (`geometry-engine.md`,
  "SWAP_BUFFERS").
- A program can set VCOUNT back in every line 212, and then line 0 never comes. The host's frame
  (`Machine::run_frame`) therefore also ends after 526 lines, two normal frames. This is a rule of
  the emulator: the program sees only that the buttons may change at that point too.

### Flags

- **VBlank flag** sets at the start of line 192 and clears at the start of line 262: GBATEK
  gives it as set in lines 192-261 and not in line 262. It reads the same on both CPUs.
- **HBlank flag.** GBATEK says the visible part of a line takes 1,536 bus cycles (256 dots) but
  that the ARM9's HBlank flag reads 0 for the first 1,606 bus cycles of the line (about 1,613
  for the ARM7). The flag sets that far into the line and clears at the start of the next line.
  It toggles in every line, including the VBlank lines. One point, 1,606 bus cycles = 3,212
  master cycles after the line start, is used for both CPUs.
- **VCount-match flag.** At the start of each line, each CPU compares VCOUNT with its own VCount
  setting; the flag is 1 when they are equal and 0 otherwise. So it is per CPU, and it is
  re-evaluated only at the start of a line (see "Unverified").

### Interrupt requests

A flag rising requests the matching bit in that CPU's IF (`interrupts.md`) when that CPU's
enable bit in its own DISPSTAT is set:

| Event | IF bit | Enable bit |
|---|---|---|
| VBlank flag rises (start of line 192) | 0 | DISPSTAT bit 3 |
| HBlank flag rises (every line) | 1 | DISPSTAT bit 4 |
| VCount-match flag rises (start of a line) | 2 | DISPSTAT bit 5 |

DISPSTAT's enables and setting are separate per CPU: a write by one CPU does not show on the
other. The VBlank and HBlank flags and VCOUNT are shared, because there is one display.

### Where the frame is drawn

Each visible line (0-191) is drawn at its own line start, from the registers and memory as they
are at that moment (`bg-text.md`, "Lines"). The lines go into a frame in progress; when line 192
starts, the last visible line is done, the frame in progress becomes the one `Machine::frame`
returns, and the VBlank flag and IRQ rise as before. The start of line 0 still ends the frame
(`run_frame` stops there) and draws line 0 of the next one, which is why a write that follows
that point shows from line 1 on. Line 0 of the very first frame is drawn when the ROM is loaded,
from the power-on registers (the first line start is line 1). Sampling at the line start is a
model choice, not hardware: the hardware reads the registers while the line is drawn
(`bg-text.md`, "Unverified").

### Hooks for later features

The start of VBlank and the start of HBlank are where VBlank-start and HBlank-start DMA
(`dma.md`, "Starting") and the IntrWait SWIs (#27) attach. Each is handled in one place in the
machine.

## Edge cases

- Software that writes 1 to a flag bit of DISPSTAT sees no change.
- A VCount setting above 262 can never match: VCOUNT never reaches it.
- Reading DISPSTAT or VCOUNT is a plain read; it has no side effects.
- The requests are level-free: a flag that stays 1 requests once, when it rises.

## Unverified

- **HBlank point.** One point (1,606 bus cycles into the line, 3,212 master cycles) for both
  CPUs, although GBATEK gives about 1,613 for the ARM7. — `scheduler/mod.rs` (`HBLANK_START_CYCLES`) —
  verify with a test ROM on hardware that polls the ARM7's flag against a timer.
- **HBlank flag and IRQ in the VBlank lines.** The flag is modeled as toggling in every line
  and the IRQ as raised in every line. GBATEK's DISPSTAT text for the GBA says HBlank
  conditions occur once per scanline "including the hidden ones" while its timing page says no
  HBlank interrupts occur in VBlank; the DS pages do not settle it. — `io/timing/mod.rs`
  (`hblank_started`) — verify by a hardware test ROM counting HBlank IRQs per frame.
- **VBlank clears at line 262.** From GBATEK's "not in line 262"; the exact cycle within the
  line is not stated, taken as the line start. — `io/timing/mod.rs` (`line_started`).
- **VCount-match is evaluated at the start of a line only.** A write to the setting while a
  line runs does not change the flag or request an IRQ until the next line start. The flag
  starts 0 at power-on and is not evaluated for line 0 before the first line change. —
  `io/timing/mod.rs` (`line_started`) — verify by a hardware test ROM writing the setting
  mid-line.
- **The VBlank IRQ is requested at the start of line 192**, not at some cycle into it. —
  `io/timing/mod.rs` — verify as above.
- **Reset values.** DISPSTAT is not stated at reset; 0. — `io/timing/mod.rs` (`Timing::new`).
- **VCOUNT writes outside lines 202-212.** Dropped; GBATEK does not say what they do, nor whether
  its guidance is enforced. — `io/timing/mod.rs` (`Timing::next_line`) — verify by a hardware test ROM
  writing other lines and values.
- **When a VCOUNT write counts.** The model: the next line gets the number (11 lines more, not 10),
  VCOUNT reads the old line until then, the lines keep their grid, and the last write in a line
  counts, with its two bytes joined. — `io/timing/mod.rs` (`Timing::next_line`, `Timing::write_byte`)
  — verify by a test ROM that records the count and reads VCOUNT back in the same line.
- **SWAP_BUFFERS and a moved VBlank.** A waiting SWAP_BUFFERS waits for the moved VBlank. One
  exception is the model's own: a write to a full geometry FIFO runs the engine ahead to the end of
  the SWAP_BUFFERS in front of it, so a VCOUNT write that takes effect after that (made in the same
  line, or by the ARM7 while the ARM9 is held) no longer moves that swap, nor the hold. —
  `gpu3d/mod.rs` (`Gpu3d::frame_moved`).
- **DISPSTAT bit 6 and a write to the flag bits** read 0 and change nothing, from the
  register's description. — `io/timing/mod.rs` (`Timing::write_byte`).
- **Whether the ARM7's register is the same copy of the hardware.** GBATEK lists DISPSTAT and
  VCOUNT for both CPUs; separate enables per CPU follows from the IRQ being per CPU. —
  `io/timing/mod.rs` (`Timing`, fields `arm9` and `arm7`) — verify by writing the ARM9's and reading the ARM7's.
