# DMA

Sources: GBATEK "DS DMA Transfers" (the DMA registers, the control bits, the start-timing
tables, the fill registers, the CPU during a transfer, main RAM to main RAM); GBATEK "GBA DMA
Transfers" (the time of a transfer, the priority, the paused CPU); GBATEK "DS Memory Timings"; GBATEK
"DS Interrupts" for the IF bits (see `interrupts.md`).
Used by: `crates/core/src/io/dma/mod.rs`, `crates/core/src/io/mod.rs`, `crates/core/src/machine/mod.rs`,
`crates/core/src/scheduler/mod.rs`   Phase: 3 (#26)

Each CPU has four DMA channels. They sit at the same addresses on the ARM9 and the ARM7 but are
separate hardware, like the timers (`timers.md`): a write by one CPU never shows on the other, and
a channel's end-of-transfer IRQ goes to the CPU that owns it. A channel copies a block of 16-bit
or 32-bit units from a source address to a destination address through the owning CPU's bus.

## Registers

Channel *n* (0-3) owns twelve bytes starting at `0400_00B0h + 12n`:

| Address | Name | Width | Access | Reset |
|---|---|---|---|---|
| `0400_00B0h` + 12n | DMAnSAD | 32 | R/W | not stated, 0 here |
| `0400_00B4h` + 12n | DMAnDAD | 32 | R/W | not stated, 0 here |
| `0400_00B8h` + 12n | DMAnCNT | 32 | R/W | not stated, 0 here |
| `0400_00E0h` + 4n | DMAnFILL | 32 | R/W, ARM9 only | not stated, 0 here |

DMAnCNT is one 32-bit register: its low half (GBATEK's `_L`) is the word count and its high half
(`_H`) is the control. The ARM7 has no fill registers: that block is not on its bus.

### Address masks

The source and destination are 28-bit addresses on the ARM9 (bits 28-31 read 0). On the ARM7 the
width depends on the channel; see "Unverified".

| CPU | Source | Destination |
|---|---|---|
| ARM9, all channels | 28 bits | 28 bits |
| ARM7, channel 0 | 27 bits | 27 bits |
| ARM7, channels 1-2 | 28 bits | 27 bits |
| ARM7, channel 3 | 28 bits | 28 bits |

### Word count (DMAnCNT bits 0-20)

The count is in units of the transfer width. It is 21 bits on the ARM9. On the ARM7 it is 14 bits
for channels 0-2 and 16 bits for channel 3; the bits above read 0. A count of 0 means the largest
value, one past the field's top: 200000h (ARM9), 4000h (ARM7 channels 0-2) or 10000h (ARM7
channel 3).

### DMAnCNT control bits (the high half)

| Bits | Meaning |
|---|---|
| 21-22 | Destination control: 0 increment, 1 decrement, 2 fixed, 3 increment and reload |
| 23-24 | Source control: 0 increment, 1 decrement, 2 fixed, 3 prohibited |
| 25 | Repeat |
| 26 | Unit: 0 = 16-bit, 1 = 32-bit |
| 27-29 | Start timing, ARM9 (three bits) |
| 28-29 | Start timing, ARM7 (two bits; bit 27 is not used) |
| 30 | IRQ at the end of the transfer |
| 31 | Enable (busy) |

### Start timing

ARM9 (bits 27-29):

| Value | Start | Phase |
|---|---|---|
| 0 | Immediately | 3 (#26) |
| 1 | VBlank start | 3 (#26) |
| 2 | HBlank start | 3 (#26) |
| 3 | Start of display (line 0; how often is Unverified, `display-capture.md`) | 4 (#36) |
| 4 | Main-memory display (`display-capture.md`) | 4 (#36) |
| 5 | DS cartridge slot: one unit per word the card makes ready (`cart-protocol.md`, "DMA start") | 5 (#37) |
| 6 | GBA cartridge slot | no phase plans it |
| 7 | Geometry command FIFO: a burst of up to 112 words each time the FIFO is less than half full (`geometry-engine.md`, "The FIFO IRQ, the DMA start and the stall") | 5 (#43), 7 (#48) |

ARM7 (bits 28-29):

| Value | Start | Phase |
|---|---|---|
| 0 | Immediately | 3 (#26) |
| 1 | VBlank start | 3 (#26) |
| 2 | DS cartridge slot: one unit per word the card makes ready (`cart-protocol.md`, "DMA start") | 5 (#37) |
| 3 | Channels 0 and 2: wireless interrupt; channels 1 and 3: GBA cartridge slot | no phase plans it |

The ARM7 has no HBlank start. A channel set to a start timing that is not implemented is enabled
and busy but never starts.

### IF bits

The end of a channel's transfer requests IF bit 8 + *n* on the CPU that owns it, when control bit
30 is set (`interrupts.md`, "IE and IF bits"): bits 8-11.

## Behavior

### Enabling

Enable is control bit 31. When it goes from 0 to 1, the channel latches its source address,
destination address and word count into internal copies; the transfer works on those, and the
registers keep what was written. A write that leaves enable at 1 changes the registers only: the
internal copies are not reloaded. A write that clears enable stops the channel; a transfer that
was waiting for its start trigger never runs.

Enable reads 1 for as long as the channel is armed or transferring (it is the busy flag): code
that polls it waits for the transfer to finish.

### Starting

- **Immediately:** the transfer starts when the enable write retires.
- **Geometry command FIFO (ARM9 mode 7):** a burst of up to 112 words each time the FIFO is less than
  half full, until the count runs out. A repeating channel then starts again with its count reloaded
  (`geometry-engine.md`, "The FIFO IRQ, the DMA start and the stall").
- **VBlank start:** the transfer starts at the start of VBlank, line 192 (`display-timing.md`,
  "Hooks for later features"). Enabling during VBlank waits for the next one.
- **HBlank start:** the transfer starts at the start of HBlank in each visible line, 0-191. See
  "Unverified" for the blank lines.

- **Start of display (ARM9 mode 3):** the transfer starts at the start of line 0, once a frame.
- **Main-memory display (ARM9 mode 4):** one transfer of 32 requests (a line of the bitmap) starts in
  each visible line but the last, and in the last line of the frame, for the line after it; a channel
  enabled during a frame waits for the last line of that frame. See `display-capture.md`, "The
  main-memory display".
- **Cartridge slot (ARM9 mode 5, ARM7 mode 2):** each word the card makes ready is one request, and
  a request moves **one unit**. Only the CPU that owns the slot (EXMEMCNT bit 11) sees the request.
  The channel stays enabled with its addresses moved between requests; its count is used up one unit
  at a time, and the end of the transfer below applies when the last unit has moved. A channel
  enabled while a word already waits takes it at once. GBATEK's recipe
  (fixed source `0410_0010h`, length 1, 32-bit, repeat on) therefore takes one word for each
  request and re-arms itself. `cart-protocol.md`, "DMA start".

When several channels of one CPU start at the same time, channel 0 goes first, then 1, 2, 3. When
both CPUs have channels waiting for the same trigger, the ARM9's go before the ARM7's (the tie
order of `scheduler.md`, "Interleaving").

### Transferring

A transfer moves *count* units. For each unit the channel reads the source, then writes the
destination, both through the owning CPU's bus (so it reaches main RAM, VRAM, I/O registers and
the other devices alike), then moves the addresses by the unit's size (2 or 4 bytes):

- **Increment:** add the size. **Decrement:** subtract it. **Fixed:** no change.
- **Increment and reload** (destination only) behaves as increment during the transfer; it matters
  at a repeat.
- Source control 3 is prohibited. The model treats it as increment (see "Unverified").
- Addresses are aligned down to the unit's size (halfword or word) before use.

DMA cannot reach the ARM9's tightly-coupled memories. The model gives its accesses the bus as it
is with both TCM regions switched off, so an address inside a mapped ITCM or DTCM window reads and
writes the address behind it (`arm9-memory-map.md`, `cp15.md`); see "Unverified".

### Fill (ARM9)

The fill registers hold data that a DMA can use as a source: a channel whose source address is
that channel's DMAnFILL address, with source control fixed, writes the fill word over and over.
They are ordinary readable registers; no special mode is involved.

### The end of a transfer

When the last unit is written:

1. If control bit 30 is set, IF bit 8 + *n* is requested.
2. If repeat (bit 25) is set and the start timing is not Immediate, the channel stays enabled and
   waits for its next trigger: the internal count is reloaded from the register, and the internal
   destination is reloaded from the register when destination control is 3. The internal source
   is not reloaded; it continues from where the transfer ended.
3. Otherwise enable is cleared.

## Edge cases

- **Count 0** moves the largest count above. **Count 1** moves one unit.
- **A transfer whose source or destination is a DMA register** (its own channel's, another
  channel's, or the fill registers) goes through the same bus as any access and takes effect as a
  register write would; the transfer works on its latched copies.
- **A transfer whose destination is an IPC FIFO** sends one word per unit through the same path as
  a CPU write, so a full FIFO sets its error bit as `ipc.md` ("Behavior") says it does for a
  write.
- **Two channels due at once** run one after the other in channel order.

### How long a transfer takes

GBATEK gives the rule on its GBA page: *n* units take `2N + 2(n-1)S + xI`, the first read and write
non-sequential, the others sequential, and *x* internal cycles, 2 in the usual case. Its DS page
("DS DMA Transfers", "NDS Sequential Main Memory DMA") adds that when source and destination are both in main RAM, every access is
non-sequential, because each one breaks the burst of the other side. A transfer is counted in bus
cycles (33 MHz) on both CPUs. The model's numbers, a word (a halfword):

| Memory | First | Next |
|---|---|---|
| Main RAM | 9 (8) | 2 (1) |
| VRAM, and the ARM9's palette RAM | 2 (1) | 2 (1) |
| Everything else | 1 (1) | 1 (1) |

The ARM9 waits 3 cycles more for a first access outside main RAM (`memory-timing.md`). The transfer
takes 2 cycles, plus the reads, plus the writes; from main RAM to main RAM each of them is a first one.

**Measured.** A DS Lite takes 590,170 timer ticks (bus cycles) for 32,768 words from main RAM to
main RAM (cleancart.nds, #321, `games/ledgerine/docs/HW-QA.md`, `dma-itcm-runs`, run of 2026-11-17): 18 a
word and a few hundred for the code around it. No other pair of memories was measured.

**Where the 9 comes from.** GBATEK's table of data accesses has 10 for a first word in main RAM, which would
make 20 a word. The model takes the 9 of its opcode column, for the read and for the write, because their
sum is the measured 18. The CPUs' own data accesses have other numbers (`memory-timing.md`).

### The CPU during a transfer

GBATEK, "DS DMA Transfers": the ARM9 goes on during a DMA for as long as it uses only its TCMs and its
caches; at the first access to the bus it waits until the DMA has finished. The ARM7 has neither, so it
stops for the whole transfer, as the GBA's CPU does (GBATEK, "GBA DMA Transfers": the CPU is paused). The same DS Lite run shows the first half: a loop in the ITCM, started
with the DMA above, adds nothing to its 590,170 ticks.

A register is on the bus too, so a program that polls DMAxCNT from its cache reads it once, after the end.
In the model only the CPU that owns the channel waits (see "Unverified").

### Priority

Channel 0 goes before 1, 1 before 2, 2 before 3 (GBATEK, "GBA DMA Transfers"). A channel that starts while a
channel of the same CPU with a higher priority is under way waits for its end; one that starts
while a channel with a lower priority is under way goes first, and the other ends that much later.

## Model (not hardware)

These are choices so DMA fits the event scheduler (`scheduler.md`); none is claimed to be
hardware behavior.

- **One event per channel.** A start, whatever its timing, is a DMA-start event on the channel's
  slot, queued when the start is known: at the end of the enable write for Immediate, at the
  trigger's time for VBlank and HBlank. Events for channels triggered together are queued in
  channel order, so `(time, seq)` fires them 0 to 3.
- **The channel keeps the time of its start event**, as it keeps the end of its transfer. A load
  queues the event at that time again, not at `now`: when a stop interrupts a round after the ARM9
  ran, the ARM9's last instruction may have queued a start and ended past an HBlank or a line
  start, and the start must still fire before it (`scheduler.md`, "Savestate checks"). A start
  queued while the channel's own transfer had the bus (the transfer re-armed the channel) is
  queued when the end fires, and is due then.
- **The units move at the start, the end comes later.** When the start event fires, all units move at
  once, at that master time. The channel then has the bus for the time the table above gives, and its
  slot holds the event of its end. Until that fires, enable stays set; then the IRQ is raised and the
  repeat rules apply. The end is saved with the channel, so a load rebuilds the event.
- **The CPU waits for the bus.** The ARM9 runs on until an instruction needs the bus; that instruction is
  then undone and runs after the end, while the events in between fire. The ARM7 runs
  nothing until the end event has fired, a few cycles late when an ARM9 instruction ran past it. The HLE BIOS's routines wait on the ARM9 whatever they touch.
- **A level is asked for again at the end.** A cartridge word or a geometry FIFO that is less than half
  full starts the next unit or burst when the last one has had its time.
- **An ARM7 start can be late.** The ARM7's clock lags the master clock inside a round, so a
  transfer an ARM7 write starts fires at the end of the round, up to `MAX_LAG` later
  (`scheduler.md`, "Interleaving"; `timers.md`, "Model" has the same lag for a timer).
- **The transfer uses the owning CPU's bus view with no TCM**, and the ARM7 side uses the ARM7's
  clock for the register reads it makes.
- **A full geometry FIFO makes the transfer longer.** The transfer then takes as long as the engine
  needs to make room, if that is longer than its own time (`geometry-engine.md`, "The FIFO IRQ, the DMA start
  and the stall").
- **A unit's write is floored at `now`.** A unit's write is not an instruction, so an event it
  queues (the start of a chained Immediate channel, written through DMAxCNT) may fire no earlier
  than the transfer's own master time. It waits for the next round and fires at `now`, the time a
  load rebuilds it at (`scheduler.md`, "Savestate checks"), so a save and load around it equals an
  uninterrupted run. An instruction's write is floored one instruction later (`timers.md`,
  "Model").

## Unverified

- **Geometry FIFO start with repeat.** A repeating ARM9 mode 7 channel stays enabled after its count
  and starts again each time the FIFO is less than half full (`geometry-engine.md`, "Unverified") —
  `crates/core/src/io/dma/mod.rs` (`Dma::finish`) — verify with a test ROM that repeats a mode 7
  channel on hardware.
- **A unit for each cartridge request.** GBATEK gives the recipe with length 1 and repeat on and does
  not say what a longer count does. The model paces any count one unit for each word, which equals the
  recipe's behavior for count 1 — `crates/core/src/io/dma/mod.rs` (`Dma::begin`, `Dma::finish`) —
  verify with a test ROM that uses a count above 1 on hardware.
- **Edge or level.** GBATEK calls ROMCTRL bit 23 "Ready/DRQ", which reads like a level that stays up
  while a word is ready. The model raises a request when a word becomes ready, and also when a
  channel set to start on the slot is enabled while a word already waits for its CPU, so the transfer
  never stalls on the order of the two writes — `crates/core/src/io/mod.rs` (`Io::apply`,
  `Io::route`), `crates/core/src/io/cart/mod.rs` (`Cart::held_signals`) — verify with a test ROM that enables the channel late.
- **When each unit moves.** On hardware the units move over the whole transfer; the model moves them at
  its start, so another CPU or a device sees all of them at once, and a channel that goes first
  comes too late to be ahead of the units of the one it interrupts —
  `crates/core/src/machine/events.rs` (`run_dma`) — verify with a test ROM whose ARM7 watches the
  destination.
- **The table.** Only the sum of a read and a write of a word within main RAM was measured, not that each is
  half of it, nor the halfword's 8. The 2 cycles of setup, the 3 more of an ARM9 first access,
  the palette's bus and all the pairs with another memory are GBATEK's or derived from it. The GBA
  slot is timed as WRAM; GBATEK's example has 6 to 19 cycles. GBATEK also says that reads from main RAM
  reportedly overlap the writes to another memory in some cases; the model adds them. A fixed or
  decrementing address is timed as an incrementing one, and a transfer that crosses into another
  memory by where it starts —
  `crates/core/src/bus/access/mod.rs` (`dma_cycles`) — verify by timing each pair.
- **A cartridge unit** takes the time of a transfer of one unit, with its setup —
  `crates/core/src/io/dma/mod.rs` (`Transfer::duration`) — verify by timing a block read by DMA.
- **A trigger during the channel's own transfer** is lost — `crates/core/src/io/dma/mod.rs`
  (`Dma::trigger`) — verify with an HBlank channel whose transfer is longer than a line.
- **Enable cleared during a transfer.** It frees the bus and raises no IRQ, and the units have all moved —
  `crates/core/src/io/dma/mod.rs` (`Dma::write_control`) — verify from code in the ITCM, or from the
  other channels' transfers.
- **The BIOS's routines during a transfer.** The ARM9's BIOS is on its own bus, so a routine that touches
  only a TCM may go on; the model's waits — `crates/core/src/machine/mod.rs` (`arm9_beside_dma`) —
  verify by timing a `Div` beside a DMA.
- **The other CPU during a transfer.** A DMA of one CPU does not slow the other one down, on main RAM or
  anywhere else — `crates/core/src/io/dma/mod.rs` (`Dma::bus_taken_until`) — verify by timing an ARM7 loop
  over main RAM beside an ARM9 DMA.
- **A buffered write during a transfer.** A store to a region with its write-buffer bit set needs no bus in
  the model (`memory-timing.md`, "Unverified"), so the ARM9 goes on past it during a DMA, and the
  store lands at once. GBATEK names only the TCMs and cached memory —
  `crates/core/src/bus/view.rs` (`Arm9View::time_data`) — verify by timing STR loops beside a DMA.
- **ARM7 start lag** (see "Model") — `crates/core/src/machine/mod.rs` — the same bounded approximation as
  the ARM7 timer lag (#118).
- **Bit 0 of an address register.** GBATEK gives the ranges as ending in an even address
  (`0FFFFFFEh`, `07FFFFFEh`) and lists the registers as readable. The model stores bit 0 and reads
  it back; the transfer aligns it away — `crates/core/src/io/dma/mod.rs` — verify with a test ROM that
  writes `FFFF_FFFFh` to each address register and reads it back.
- **ARM7 address widths** (the table in "Registers") follow GBATEK's statement that the ARM7's
  channels keep the GBA's limits; the exact bit that is cut for each channel is as read, not
  tested — `crates/core/src/io/dma/mod.rs` — verify with the same test ROM on each ARM7 channel.
- **HBlank start in the blank lines (192-262).** GBATEK marks the ARM9's HBlank start as paused
  during VBlank, which is what the model does. Whether the first blank line's HBlank counts is
  not stated — `crates/core/src/machine/mod.rs` — verify with a test ROM that counts HBlank transfers
  over a frame.
- **Repeat with Immediate.** The model ignores repeat for Immediate: the channel ends and enable
  clears — `crates/core/src/io/dma/mod.rs` — verify with a test ROM.
- **Source control 3** acts as increment — `crates/core/src/io/dma/mod.rs`.
- **Unused control bits** (ARM7 bit 27, and the ARM7's third start-timing bit) read 0 and are
  dropped on write — `crates/core/src/io/dma/mod.rs`.
- **Same-time channel order** (0 to 3, the ARM9's before the ARM7's) is the model's reading of
  the priority rule — `crates/core/src/io/dma/mod.rs`, `crates/core/src/io/mod.rs`.
- **What is behind a TCM window.** GBATEK says DMA cannot reach the TCMs; that its access falls
  through to the address behind the window is the model's choice —
  `crates/core/src/machine/events.rs` (`run_dma`) — verify with a test ROM that DMAs from a mapped DTCM
  address.
- **Writes to the channel's own registers during its transfer.** The transfer works on its
  latched copies; at its end enable is cleared or kept by the repeat rule above, by what the
  register then holds — `crates/core/src/io/dma/mod.rs`.
- **A channel re-armed by its own transfer.** If the transfer clears and sets its own enable, for
  any start timing, the new latched copies and start are kept and the end-of-transfer rules do not
  touch the channel; the transfer's IRQ is still raised from the live control —
  `crates/core/src/io/dma/mod.rs`.
- **Half and byte accesses** to a register split into bytes in ascending address order, and the
  enable edge is seen when the byte holding bit 31 is written (`arm9-memory-map.md`,
  "Unverified") — `crates/core/src/io/dma/mod.rs`.
- **The IRQ bit** is read at the end of the transfer — `io/dma/mod.rs`.
- **The interrupt-during-DMA note** in GBATEK ("raw TCM-only IRQs may be processed during
  DMA(?)", `interrupts.md`): in the model the ARM9 takes an interrupt during a transfer if its vectors
  and its handler are in a TCM or a cache and it is not waiting for the bus already, and otherwise after it —
  `crates/core/src/machine/mod.rs` (`arm9_beside_dma`) — verify with a timer IRQ handler in the ITCM.
