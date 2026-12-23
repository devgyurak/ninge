# Scheduler: clocks, frame timing, and CPU interleaving

Sources: GBATEK "DS Memory Timings" / "DS Technical Data" (clock rates); GBATEK "DS Display
Dimensions / Timings" (lines, dots, frame length); GBATEK "DS Memory Maps" (ARM7 WRAM).
Used by: `crates/core/src/scheduler/`, `crates/core/src/machine/mod.rs` (`run_frame`, `step_arm9`),
`crates/core/src/bus/` (the ARM7 view)   Phase: 3 (#21)

The machine has two processors on one bus clock. The emulator advances them in turns and
fires timed effects (a frame ending, later a timer overflow or a DMA start) between turns.
The first half of this note is hardware; the second half is the model ninge chooses and is
**not** hardware.

## Hardware

### Clocks

| Clock | Rate | Relation |
|---|---|---|
| Bus | 33.513982 MHz | the reference clock |
| ARM7 | 33.513982 MHz | 1 x bus |
| ARM9 | 67.027964 MHz | 2 x bus |

The ARM9 clock is therefore exactly twice the ARM7 clock. GBATEK adds that the full ARM9 rate
only holds for accesses that stay inside the cache and the TCM; any other access waits for the
bus and takes several cycles. How many is in
`memory-timing.md`.

### Frame timing

A frame is 263 scanlines of 355 dots, and a dot lasts 6 bus cycles:

- 263 x 355 x 6 = 560,190 bus (ARM7) cycles per frame;
- x 2 = 1,120,380 ARM9 cycles per frame.

The visible part is 192 lines of 256 dots; the rest is blanking. The line layout, when VBlank
and HBlank start, and the DISPSTAT / VCOUNT registers that report them are in
`display-timing.md` (#104).

### ARM7 memory

The ARM7 sees main RAM (shared, same 4 MiB as the ARM9) and its own 64 KiB of WRAM at
`0380_0000h` (`memory-map.md`). Shared WRAM, WRAMCNT and the `037F_8000h`
mirror are in `wramcnt.md` (#22); the rest of its I/O is still unmodeled.

## Model (not hardware)

Everything in this section is a choice made so the two CPUs can run in turns with a
deterministic result. None of it is claimed to match hardware timing.

### One master clock

Time is a `u64` counted in **ARM9 cycles**. The ARM9 is the reference CPU: `now` is how far the
ARM9 has run. One bus cycle is two master cycles, so the ARM7 clock, counted in the same unit,
advances in steps of 2.

### Cost per instruction

- An instruction costs what its bus accesses take (`memory-timing.md`): on the ARM9 at least 1 master
  cycle, which is what it costs from a TCM or a cache; on the ARM7 at least 2. An idle step of a
  halted CPU costs that least.
- `Cpu::step`, and `Cpu::take_interrupt` when it takes an interrupt, return the least cost; the bus
  view adds up the accesses, and the machine advances the clock by the larger of the two. The
  constants live with the CPU (`cpu/mod.rs`), which does not depend on the scheduler.
- A step cannot tell the bus view its own end time, so the caller hands the view a **floor**: the
  earliest time an event the step schedules may fire (`timers.md`, "Model"). It is the clock plus
  the least cost for the ARM9 and the master clock for the ARM7. An event that falls inside a longer
  instruction fires when that instruction ends.
- The bounds a savestate is checked against are more than any instruction takes (`MAX_ARM7_STEP`,
  `MAX_ARM9_STEP`).

A frame is 1,120,380 master cycles, so an ARM9 that runs from its cache and touches nothing else gets
at most that many instructions done in one.

### Events

A timed effect is an event: a kind and a timestamp in master cycles. Events live in a binary
heap. Order is **(timestamp, priority of the kind)**: two events with the same timestamp fire in
a fixed order that depends only on what they are, never on when they were scheduled. The order
is:

1. Line start
2. HBlank start
3. Card word ready (`cart-protocol.md`): the card slot is seen by both CPUs, so it sorts in the first
   registry group, before the per-CPU timers
4. SPI bus unit done (`spi.md`): an ARM7-only device, so it sorts in the third registry group,
   before the per-CPU timers
5. Timer overflow, ARM9 timers 0-3, then ARM7 timers 0-3
6. DMA start, ARM9 channels 0-3, then ARM7 channels 0-3

The card, SPI, timer and DMA entries are not kinds of their own in the model: each is one event slot of a
registered device. Events of one time sort by the device's place in the registry, whose groups
come first (devices both CPUs see, then the ARM9's own, then the ARM7's own, then the per-CPU
copies: the interrupt controllers, the timers, DMA, the keypad), then the ARM9's copy before the
ARM7's, then the lower slot. So a device registered later does not necessarily sort after the
timers and DMA: an ARM7-only device would sort before them. The reasoning below (transfers go
last) holds because DMA is the last device with event slots, and a test pins that; a device with
events registered after DMA must revisit the order and this note.

The card slot has one event, and it is the ARM9's whichever CPU's access queued it: a device both
CPUs see has one event, so the CPU that starts or takes a word replaces the same one. A word of the
card that becomes ready at some time therefore comes before a DMA channel that waits for it at that
time, and a test pins that order.

Why this order: the order in which the events raise their IF bits changes nothing, because IF
is only read between rounds. A tie matters only where one event's effect is seen by another,
and that is the DMA transfer, which moves data that a line, HBlank or timer handler may have
just changed. So transfers go last, within a CPU in ascending channel order (a lower channel has
the higher priority on hardware, `dma.md`). The ARM9 goes before the ARM7 in each group to match
the round's own tie order (ARM9, ARM7, events). The order is a model choice, not a hardware
fact (see "Unverified"). It is a function of the kind, so it is the same for a machine that
was saved and loaded, whose queue was rebuilt (see "Savestate checks"). The queue holds at most
one event of each kind (a reschedule cancels the pending one first), so `(timestamp, priority)`
orders every event completely. A sequence number, assigned from a counter that only goes up,
is kept only for the guard below; it is not part of the order and is not saved. The heap's internal
order is never relied on.

Events due at the target fire in priority order. An event a handler schedules during the
dispatch waits for the next round (the sequence number tells it from the ones queued before):
the dispatch only looks at the top of the heap, so if such an event sorts to the top, the
other events due at the same time wait for the next round too. That round is zero cycles long
and fires them in the same order, so nothing observable changes. This keeps a handler that reschedules itself
from being popped forever if the clock ever saturated; the machine would stall, not the host.

Seven events exist so far, the line start (every 4,260 master cycles), the HBlank start (once per
line, 3,212 master cycles after it; see `display-timing.md`), the timer overflow (one per
started, clock-driven timer of either CPU, so at most eight; see `timers.md`) and the DMA start (one
per channel whose transfer is waiting to run or to end, at most eight; see `dma.md`) and the card word (one,
for the next word of a cartridge transfer; see `cart-protocol.md`) and the SPI bus's completion interrupt (one, only
for a unit that started with SPICNT bit 14 set; see `spi.md`) and the geometry engine's command end
(one, while a command executes; see `geometry-engine.md`). A pending event of
a kind can be cancelled, which a timer write uses to replace its overflow: the bus view holds the
scheduler, so the write schedules at once, never before the end of the writing instruction
(`timers.md`, "Model"). Each line start of a visible line draws that line (`bg-text.md`, "Lines"); the one that begins
line 192 presents the finished frame, and the one that begins line 0 counts the frame, which ends
`run_frame`: frames stay 1,120,380 master cycles apart, unless a program writes VCOUNT
(`display-timing.md`, "Writing VCOUNT"). Each reschedules from its own time, so nothing drifts.

### Interleaving

One round works like this:

1. `target` = the smaller of the next event's time and `now + SLICE`, where SLICE is 64 master
   cycles. If an event is already due (its time is not after `now`), `target` is `now`.
2. The ARM9 runs until its clock reaches `target` or the earliest queued event, whichever is
   earlier, checked before every instruction. That includes an event the ARM9 itself queues
   during the round: it stops at the first instruction boundary at or after that event's time.
   Call the clock where it stopped `stop`; it is the ARM9's actual clock, which can be past the event
   or the slice by what its last instruction took.
3. The ARM7 runs until its clock reaches `stop`. An ARM7 instruction that starts before
   `stop` finishes even if it ends past it; the ARM7 simply starts the next round that much
   ahead.
4. Every event due at `stop` is dispatched, in (timestamp, priority) order. An event a handler
   queues waits for the next round.

**Tie order is explicit: ARM9, then ARM7, then events.** An event at time T therefore sees
the effects of every instruction either CPU ran before T, and no instruction that starts at or
after T.

**The exception is the ARM7.** The ARM9 runs ahead to `stop` before the ARM7 starts, so an event
the ARM7 queues is floored at `now`, which is already `stop` (`timers.md`, "Model"). A timer
whose computed overflow lies before `now` therefore fires at the end of the round instead of
at its time. That lag is a known, bounded approximation (under `MAX_LAG`: a slice and one ARM9 instruction) and is not changed by
the early ARM9 stop; an overflow that lies after `now` is queued at its time and fires on time.

**A halted CPU** (`hle-swi.md`, "Halt, and what wakes a CPU") runs nothing. In step 2 or 3 the
machine first lets it wake if `IE & IF` is not zero; if it stays halted its clock is moved to the
round's target (`target` for the ARM9, `stop` for the ARM7) in one step and the round goes on.
No event can raise IF inside the skip, because the round's target is never past the next event.
A single `step_arm9` of a halted ARM9 advances its clock by one cost unit.

SLICE bounds how far one CPU runs ahead of the other. It is a trade-off between interleaving
fidelity and per-round overhead, not a hardware fact.

### Debugger single-step

`Machine::step_arm9` advances the ARM9 by one instruction and `now` by its cost. With a
program booted it then settles: the ARM7 runs up to `now` and every event due at or before `now`
fires, oldest first, so the queue never holds an event before `now` and a step across a frame end
draws and counts the frame. The events fire in passes until none is due: a step can move `now`
over many events (a held ARM9 runs its whole hold, and a line start schedules the next), and VCOUNT
and the HBlank flag must be those of `now`, since a line start only adds one to VCOUNT and a
wrong value would stay wrong. If the ARM9 is held when
the step begins, the events up to the end of the hold fire before its instruction, and an instruction that
a DMA refused the bus runs after the DMA's end (`dma.md`). A pass fires the events due when it began; an event that keeps
rescheduling itself at its own time ends the settle after 64 passes. A machine with no program
steps only the ARM9.

Stepping therefore catches the ARM7 up after every ARM9 instruction, where `run_frame` does it
once per slice. A program whose two CPUs race over the same memory can behave differently when
stepped than when run. Replay determinism is not affected: a given sequence of calls always
gives the same result.

### No program loaded

A machine with no booted program neither runs a CPU nor advances `now`: `run_frame` only counts
the frame.

### Savestate checks

The queue is not saved. It is derived from the device state and `now`, like the page tables,
and a load rebuilds it, so no check has to prove that the queue and the devices agree:

- The line start and the HBlank start sit on a fixed grid, at `k * LINE_CYCLES` and
  `k * LINE_CYCLES + HBLANK_START_CYCLES`, because each reschedules from its own time starting
  at time 0. Between rounds no line event is due at `now`, so the next of each is the first
  grid point strictly after `now`.
- Every started, clock-driven timer gets a timer overflow event at the later of the overflow time
  its own counter gives and `now` (`timers.md`, "Model").
- Every channel whose transfer is under way gets an event at the transfer's end, which the channel keeps.
  Every other channel with a start waiting gets a DMA start event at the time the channel keeps
  for it: the time the event was queued for when the start was raised, already floored then
  (`dma.md`, "Model"). Neither is raised to `now`. In a round a stop interrupted after the ARM9
  ran, the ARM9's last instruction may have queued a start and ended past a line event: the start
  is then before `now`, and it must stay before that line event, as in the run that was not saved.
- The geometry engine gets an event at the end of the command it is executing, if it is executing
  one (`geometry-engine.md`, "Executing a command").

Every event the queue can hold between rounds is covered, except the known gap under "Edge cases": the event a handler scheduled during
the last dispatch and that waits for the next round is one of these (a DMA start the VBlank
raised, due at `now`).

A saved machine is refused on load when:

- a started, clock-driven timer's overflow time is more than `MAX_LAG` behind `now`: that
  cannot arise, and the run loop would take forever to catch up (checked by the timers);
- `now` is above `MAX_TIME` (2^62 master cycles, about 2,180 years of emulated time, which no
  real run reaches). A smaller margin below `u64::MAX` cannot work: a frame end would
  eventually saturate at the maximum and stay due;
- a program is booted, no round is in progress, and the ARM7 clock is behind `now`; or the ARM7 clock
  is `MAX_ARM7_STEP` or more master cycles ahead of `now`. A booted machine between rounds is
  settled, so the ARM7 is at `now` or past it by what is left of its last instruction. (A machine with no program steps only the ARM9, so
  its ARM7 clock may lag, and so does the ARM7 in a round a stop interrupted.)
- a round is in progress and no program is booted, or its times are above `MAX_TIME`;
- a program is booted and VCOUNT or the HBlank flag is not what the line events up to the time
  make them: the line is `(t / LINE_CYCLES - shift) % 263`, where `shift` is what VCOUNT writes have
  added (`display-timing.md`, "Writing VCOUNT"), and the flag is set from
  `HBLANK_START_CYCLES` into the line, for `t` = `now`, or one before the round's target in a round a stop interrupted
  after the ARM9 ran (the events from the target on have not fired there; the ARM9's last instruction
  may have ended past them). A step settles by firing every
  due event (see "Debugger single-step"), so a state a run reaches always has this.

## Run control

A host can stop the run anywhere, not only at a frame end: `Machine::run_until(input, &StopSet)`
runs until a frame is complete or a condition is met and returns why (`StopReason::FrameEnd`,
`InstructionLimit`, or `Breakpoint { arm9, pc }`). `run_frame` is `run_until` with nothing but the
frame end, with the same behavior. The conditions are an instruction limit (instructions of either
CPU in the call) and up to eight PC breakpoints for each CPU; a breakpoint stops the run before the
instruction at its address runs.

A stop in the middle of a round must not change what the rest of the run does. A round is the ARM9
up to a target, then the ARM7 up to where the ARM9 stopped, then the events due there. The model
keeps the interrupted round (`Machine::round`: its target, and where the ARM9 stopped once it has)
as plain, saved state, and the next call finishes that round with the same target. The ARM7 and the
events are not run at the stop, so the interleaving, the frames, the audio and the savestate bytes
after stop and continue are the uninterrupted run's. A frame's input is latched when the frame
begins, so a call that resumes a frame ignores its input.

What the host asked for is not state. The `StopSet`, what it has counted and the breakpoint to run
over live in the call (`machine::run::Running`, which hands the scheduler the machine and the
conditions); the machine keeps none of them. To go on from a breakpoint the host passes the reason
back in (`StopSet::resuming(reason)`): the instruction at that address runs once, then breakpoints
apply again. A host that does not pass it stops at the same breakpoint again. The reason applies
only while its CPU is still at that address: a host that kept an old reason across a step does not
skip the breakpoint's next hit. A savestate taken at
a stop therefore holds the round and nothing of the debugger.

A load rebuilds the event queue from the saved state. The rebuild looks at the round in one place
(`Machine::events_from`): in a round a stop interrupted after the ARM9 ran, the events from the
round's target to `now` have not fired (the round fires them last), so the line, HBlank and sample events
are queued at their own times, not after `now`. A device's event is queued at `now` at the earliest,
except a DMA channel's start and end, which the channel keeps the times of ("Savestate checks").

`step_arm9` and the public `step_arm7` first finish the round a stop interrupted (with no stop
conditions), so the step lands on the state the uninterrupted run has at the end of that round; the
step itself is one extra instruction between two rounds, which the uninterrupted run does not have.
Then the other CPU and the events catch up to it: after `step_arm7` the master clock follows the
ARM7's until the ARM7 leads by less than one instruction (`scheduler::catch_up`), the settled state
a load accepts; a pass that moves neither the clock nor an event ends it, and a pass that only
fires events keeps going, since the ARM9 may run on afterwards. This is the model's choice, not
hardware behavior. Expressing a step as a run with
a per-CPU instruction limit would make it one more stop of the same run, with no extra instruction;
it would change what every stepping test sees (a step would no longer settle the other CPU and the
events), so it is left to the work that moves the debugger onto `run_until` (#56).

That leaves a side effect a debugger would see, so #56 must remove it before it binds a step key:
a step taken at a breakpoint first finishes the round the stop interrupted, which is up to one
slice (64 master cycles, so up to about 64 ARM9 instructions) of the ARM9 running before the one
instruction the user asked for. It is the same run an uninterrupted one makes up to the round's
end, but it is not one step to the user. The per-CPU instruction limit is what removes it. The address of
the instruction about to run is the fetch address (`r15`) less 8 in ARM state or 4 in Thumb state,
for both CPUs. The debugger's CPU panel and breakpoint list (#56) read and set these through
the same calls.

## Edge cases

- Two events at the same time fire in priority order, whatever order they were scheduled in.
- Events scheduled out of timestamp order fire in timestamp order.
- An event in the future is not returned when popping at an earlier time.
- A machine with no program that is stepped past its frame end with `step_arm9` only advances
  `now`; no event fires, so its queue holds events before `now`. A savestate does not hold
  them, and a load rebuilds the queue from `now`, so those past events are gone. Such a machine
  never fires its events anyway (there is no program to run), so the only difference a caller
  can see is `pending()`.
- A timer overflow or the end of a geometry command is rebuilt at `now` when its own time is
  earlier. Between rounds no such event is left, but in a round a stop interrupted after the ARM9
  ran, one that was due between the round's target and `now` then fires after a line event or a DMA
  start it came before in the run that was not saved. Its handler does the same work either way; a
  DMA transfer between the two would see the difference. Only a DMA channel keeps the time of its
  events (`dma.md`, "Model"). A known gap.
- A sequence counter is a `u64` and cannot realistically wrap; it uses wrapping arithmetic so
  that a hand-made state cannot panic.

## Unverified

- **Instruction costs**: see `memory-timing.md`, "Unverified".
- **The tie order of same-time events** (line, HBlank, the card word, timers, DMA; ARM9 before ARM7;
  the card's one event counts as the ARM9's) is a model
  choice. IF is read only between rounds, so only a DMA transfer can see another event's effect,
  and the real order on hardware is not known. — `crates/core/src/scheduler/mod.rs`
  (`EventKind::priority`) — revisit if a test ROM or the oracle shows two same-time events
  ordered differently.
- **SLICE = 64 master cycles** is a model choice. — `crates/core/src/scheduler/mod.rs`
  (`SLICE`) — not a hardware quantity; revisit when a test ROM depends on how closely the two
  CPUs interleave (shared-memory races, IPC).
- **An ARM7 event is floored at the ARM9's clock.** The ARM9 reaches `stop` before the ARM7
  runs, so an ARM7 event computed behind it is raised to `now` and fires up to `MAX_LAG` late
  (`timers.md`, "Model"). A model choice, not a hardware quantity. — `crates/core/src/bus/view.rs`
  (`at`) — revisit with the ARM7 own-timer lag when a test ROM depends on it.
- **ARM7 WRAM mirroring**: the 64 KiB block is modeled as repeating through
  `0380_0000h`-`03FF_FFFFh`, GBATEK's general mirroring rule. Anything else on the ARM7 bus is
  open bus and reads 0. The shared WRAM window now sits in front of it (`wramcnt.md`). — `crates/core/src/bus/memory/mod.rs`
- **ARM7 entry state**: R13 values come from `direct-boot.md`; the CPSR is chosen as for the
  ARM9 (System mode, ARM state, I and F set). — `crates/core/src/hle/direct_boot.rs` — verify
  as for the ARM9.
