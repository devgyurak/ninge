# Memory timing: how long the CPUs' bus accesses take

Sources: GBATEK "DS Memory Timings"; measurements on a DS Lite (cleancart.nds, #321).
Used by: `crates/core/src/bus/access/`, `crates/core/src/machine/mod.rs`   Phase: 7

## Behavior

The memory bus runs at 33 MHz: one bus cycle is one ARM7 cycle and two master cycles
(`scheduler.md`, "One master clock"). An access is **sequential** when it goes to the address right
after the previous access of its kind, and **non-sequential** otherwise. Main RAM and VRAM have a
16-bit bus, so a word costs them two transfers.

### ARM7

Bus cycles per access; "first" is non-sequential and "next" is sequential:

| Memory | Opcode, word: first / next | Opcode, halfword: first / next | Data, word: first / next | Data, halfword or byte: first / next |
|---|---|---|---|---|
| Main RAM | 9 / 2 | 8 / 1 | 7 / 2 | 6 / 1 |
| VRAM | 2 / 2 | 1 / 1 | 2 / 2 | 1 / 1 |
| WRAM, BIOS, I/O and the rest | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |

GBATEK's data table has 10 cycles for the first word of main RAM and 9 for the first halfword; the
model has 7 and 6, because on the console a word of main RAM takes 6 more than one of WRAM. A DS Lite
ran these loops three times (2026-11-17, twice, and 2026-11-20), in bus cycles:

| What was timed | Console | Table |
|---|---|---|
| 64 LDRs from main RAM less 64 LDRs from WRAM (`mem7-main-nonseq`) | 383 every time | 64 * (7 - 1) = 384 |
| 64 more ARM instructions run from main RAM (`mem7-code-main-seq`) | 142 every time | 64 * 2 + 2 * (9 - 2) = 142 |
| 64 LDMs of 12 words less 64 LDMs of 4 words, main RAM (`mem7-main-seq`) | within 1,022-1,026 | 64 * 8 * 2 = 1,024 |
| The same from VRAM (`mem7-vram-seq`) | within 1,022-1,026 | 64 * 8 * 2 = 1,024 |

The loops of loads ran from ARM7 WRAM. For the last two rows the record only says that the console
was inside the range, not what it read.

- **An instruction** takes the sum of its accesses: its own opcode fetch, its data, and the two
  fetches that refill the pipeline after a branch, the first of which is never a following one. An
  interrupt entry takes its two fetches.
- **A data access breaks the run of fetches**: there is one bus, so the opcode fetch after it is a
  first one. A data access of the next instruction never continues the last one's.
- **Fetches from main RAM start anew every 32 words.** A run of 64 instructions costs 14 cycles more
  than 64 following fetches do, which is two more first fetches.

### ARM9

Not modeled yet: every ARM9 instruction costs one master cycle (`scheduler.md`, "Cost per
instruction").

## Edge cases

- A misaligned word or halfword is timed at the aligned address the bus sees.
- The routines of the BIOS that are done in one step (`hle-swi.md`) have their own cost, whatever
  memory they touch.
- A DMA unit and a sound capture take no time yet and do not disturb the CPU's run of fetches
  (`dma.md`).

## Unverified

- **The length of a fetch run in main RAM.** 32 words is the reading that gives the measured 142;
  other lengths with another cost for the restart could give the same total. —
  `crates/core/src/bus/access/mod.rs` (`MAIN_FETCH_RUN`) — verify by timing 16, 32, 48 and 128
  instructions, from two alignments.
- **First accesses not measured.** The first halfword or byte of data in main RAM is taken as one
  less than the word, 6, which keeps the difference in GBATEK's table and not its number (9). The first
  data word of VRAM is taken as 2, like the next ones: GBATEK has "1?", but the bus is 16 bits wide.
  The first opcode fetch from main RAM is GBATEK's. Data writes are timed as reads. — `data_cycles`,
  `fetch_cycles` — verify by the same loops with LDRH, STR and code.
- **What breaks a run.** That the opcode fetch after a data access is a first one, that a data access
  never continues the last instruction's, and that an interrupt entry costs its two fetches and no
  more. GBATEK does not say; the measurements above are differences and do not show it. —
  `Arm7Timing`, `arm7_instruction` in `crates/core/src/machine/mod.rs` — verify by timing loads and
  stores in code that runs from main RAM.
- **Cycles inside the CPU.** A load spends one cycle more after its access, and a multiply or a shift
  by a register one or more. They are not counted. The measurements above are differences, so they
  do not show it. — `ARM7_INSTRUCTION_COST` in `crates/core/src/cpu/mod.rs` — verify by timing one
  instruction of each kind.
- **The GBA slot** is timed as WRAM. GBATEK's example has 6 to 16 cycles; the times come from
  EXMEMCNT, which nothing reads. — `Region`.
- **Both CPUs on main RAM at once.** EXMEMCNT gives one of them priority and the other waits. No CPU
  waits for the other in the model. — `Arm7Timing` — verify by timing one CPU's loop while the
  other one reads main RAM.
