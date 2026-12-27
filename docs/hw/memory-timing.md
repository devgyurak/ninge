# Memory timing: how long the CPUs' bus accesses take

Sources: GBATEK "DS Memory Timings", "ARM CP15 System Control Coprocessor" (cachability, write-bufferability); measurements on a DS Lite (cleancart.nds, #321).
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

Master cycles per access, two to a bus cycle. The table is GBATEK's; the rules under it that GBATEK does
not give are in "Unverified". Nothing here was timed on a console:

| Memory | Opcode, word | Data, word: first / next | Data, halfword or byte: first / next |
|---|---|---|---|
| Main RAM, no cache | 18 | 20 / 4 | 18 / 2 |
| VRAM, palette RAM | 10 | 10 / 4 | 8 / 2 |
| WRAM, BIOS, I/O, OAM and the rest | 8 | 8 / 2 | 8 / 2 |
| A TCM, a cached address | 1 with its data | 1 | 1 |

- **Opcode fetches on the bus are never following ones**, and always a word. Two Thumb opcodes come in
  one fetch, so each is charged half of it.
- **A branch and an interrupt entry** are charged the two fetches that refill the pipeline. A data
  access never continues the last instruction's.
- **An instruction** takes the sum of its accesses on the bus and of its data accesses to a TCM or a
  cache, and at least 1. An opcode from the ITCM or the cache adds nothing: it is that 1.
- **What is cached** comes from CP15 (`cp15.md`): the protection unit must be on; the highest enabled
  region that holds the address decides; its bit in C2,C0,1 (opcodes) or C2,C0,0 (data) and the
  enable bit of that cache in the control register must be set. A data write is served at once when
  its region's bit in C3,C0,0 is set, whatever the cache does.
- **Every cached access is a hit.** No cache is modeled, so the model does not know which lines are in
  it. This is right for loops and too fast for code or data that is touched once.
- **A program that never sets CP15 up runs from main RAM with no cache**, at 18 cycles an opcode. The
  machine starts that way (`direct-boot.md`, "CP15 state at entry"), which is itself unverified. A program
  turns the caches on in its startup code, as does `ICACHE_ON` in our test ROMs (`testroms/common/icache.inc`).

The console evidence for this side is indirect. In `3d-limits-overflow` (cleancart.nds, #321) the ARM9
submits 600 to 2,980 triangles a frame, and the ROM counts the frames in which polygon RAM overflowed. A
DS Lite counts 47. With one cycle an instruction ninge counted 46; with the 8 cycles of each store to
a register it counts 47. Other costs could give 47 too.

## Edge cases

- A misaligned word or halfword is timed at the aligned address the bus sees.
- The routines of the BIOS that are done in one step (`hle-swi.md`) have their own cost, whatever
  memory they touch.
- A DMA has the bus for its own time (`dma.md`, "How long a transfer takes"); the CPU's run of fetches goes
  on after it as if it had not been there. A sound capture takes no time.

## Unverified

- **The length of a fetch run in main RAM.** 32 words is the reading that gives the measured 142;
  other lengths with another cost for the restart could give the same total. —
  `crates/core/src/bus/access/mod.rs` (`MAIN_FETCH_RUN`) — verify by timing 16, 32, 48 and 128
  instructions, from two alignments.
- **First accesses not measured.** The first halfword or byte of data in main RAM is taken as one
  less than the word, 6, which keeps the difference in GBATEK's table and not its number (9). The first
  data word of VRAM is taken as 2, like the next ones: GBATEK has "1?", but the bus is 16 bits wide.
  The first opcode fetch from main RAM is GBATEK's. Data writes are timed as reads, on the ARM9 as well. —
  `data_cycles`, `fetch_cycles`, `arm9_data_cycles` — verify by the same loops with LDRH, STR and code.
- **What breaks a run.** That the opcode fetch after a data access is a first one, that a data access
  never continues the last instruction's, and that an interrupt entry costs its two fetches and no
  more. GBATEK does not say; the measurements above are differences and do not show it. —
  `Arm7Timing`, `arm7_instruction` in `crates/core/src/machine/mod.rs` — verify by timing loads and
  stores in code that runs from main RAM.
- **Cycles inside the CPU.** A load spends one cycle more after its access, and a multiply or a shift
  by a register one or more. They are not counted. The measurements above are differences, so they
  do not show it. — `ARM7_INSTRUCTION_COST` in `crates/core/src/cpu/mod.rs` — verify by timing one
  instruction of each kind.
- **The GBA slot** is timed as WRAM on both CPUs. GBATEK's example has 6 to 19 cycles; the times come from
  EXMEMCNT, which nothing reads. — `Region`.
- **Both CPUs on main RAM at once.** EXMEMCNT gives one of them priority and the other waits. No CPU
  waits for the other in the model. — `Arm7Timing` — verify by timing one CPU's loop while the
  other one reads main RAM.
- **ARM9 cache misses, write-buffer waits and cache maintenance** cost nothing. GBATEK gives 23 bus
  cycles for a data miss in main RAM. — `CacheMap` in `crates/core/src/bus/access/mod.rs` — verify by
  timing a walk through more memory than the cache holds.
- **ARM9 opcode and data accesses at once.** The ARM9 has a bus for each, and GBATEK says a single load
  can overlap an opcode fetch from other memory. The model adds the two. The cycles a load, a multiply
  or a branch spends inside the CPU are not counted either. — `Arm9Timing` — verify by timing LDR
  loops in the ITCM and in main RAM.
- **All ARM9 numbers** are GBATEK's and not measured by us. — `arm9_fetch_cycles`, `arm9_data_cycles`
  — verify by running the `memtime` test ROM's loops on a console.
- **The write buffer.** That a set C3,C0,0 bit makes every data write free is the model's reading. GBATEK
  calls the bit the choice between write-through and write-back; its list of recommended regions has
  a column for the write buffer. With the data cache off, or the region not cached, the rule is a guess,
  and so is charging a write to a cached write-through region in full. — `CacheRegisters::served` in
  `crates/core/src/cpu/cp15.rs` — verify by timing STR loops under each pair of bits.
- **A Thumb opcode that runs alone.** GBATEK says an opcode whose neighbour in the word does not run, as at
  a branch, takes the time of the whole word. The model charges it half. — `Arm9Timing::fetch` — verify
  by timing Thumb branches in main RAM.
- **The pipeline refill.** That an ARM9 branch waits for two fetches, and that a data access never
  continues the one of the instruction before. — `Arm9Timing` — verify by timing a branch and a run
  of LDRs from following addresses in main RAM.
- **Smaller waits of the ARM9.** GBATEK rounds an access up to the bus clock and adds a wait to VRAM while
  the display reads it. Neither is modeled. — `Arm9Timing`.
- **Odd regions.** A region size below 4 KiB is taken as 4 KiB, and the bits of a base below its size are
  ignored. — `CacheMap::served`.
