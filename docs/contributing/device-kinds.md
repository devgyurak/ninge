# Device kinds and the rayon exception

Longer form of `AGENTS.md` §4 (per-CPU devices) and the `rayon` rationale of §2 rule 1.

## Per-CPU devices

A device is one of three kinds, by who sees it:

- *An independent copy for each CPU*: two instances of `Device<const ARM9: bool>`.
  `InterruptController` and `Timers`; DMA too.
- *Seen by both CPUs*: one instance, with `fn x<const ARM9: bool>` accessors, even when
  per-CPU registers sit inside it. `Ipc`, and `Timing` (DISPSTAT is per CPU, VCOUNT shared).
- *Seen by one CPU*: a plain type, no const generic. `Gpu2d` (both 2D engines, ARM9 only); SPI,
  RTC and SPU (ARM7 only) will be too.

Every device returns the IF bits it would raise as an `irq::Requests` (a device for one CPU
builds it with `Requests::for_cpu::<ARM9>`); only `Io::request_irq` hands them to a controller.

## Why `rayon` is on the forbidden list, and where it lives

`rayon` is listed although plan §3.2 names it for the Phase 7 rasterizer (decided,
`docs/STATUS.md`): the rasterizer is a pure per-scanline function in ninge-core, driven
through a `ScanlineExecutor` trait that core defines with a sequential implementation. The
`rayon` executor lives outside core and is passed in as a generic parameter (static dispatch,
no thread dependency in core). The `rayon` executor lives in the frontend, and the executor is passed
per call to the function that draws the frame, not as a type parameter of `Machine` (decided in
#322): `Machine::run_frame_with` and `run_until_with` take it, and `run_frame` and `run_until`
pass the sequential one. Each scanline reads only an immutable snapshot and writes only
its own line, so scheduling cannot change the result. The frontend's `RayonExecutor` runs on a
dedicated pool (`--3d-threads N`; 1 is the sequential executor, and the default is the count that a
short timing at startup finds steady, at most the host's cores less the frontend's four threads), and a test in the frontend (where the executor lives;
the runner stays sequential) pins parallel output = sequential output: the frames and the
savestate bytes of our 3D test ROMs on a pool of 2 and of 5 threads against the sequential run (#52).
