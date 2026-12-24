# Status

The current phase is the single line that starts with `▶`. The SessionStart hook prints it
and `scripts/check_agent_config.py` fails unless there is exactly one. Move the marker only
when the phase's DoD (plan §5) is met — that is a human decision.

▶ Phase 7 — 3D: geometry engine, software rasterizer (started)

| Phase | Scope (plan §5) | DoD | State |
|---|---|---|---|
| 0 | Workspace, CI, bare-metal test-ROM toolchain, golden-frame infra, TUI skeleton | A dummy frame buffer shows in Ghostty and kitty; one test ROM builds and `ninge-runner` loads it | Done |
| 1 | CPU: ARMv4T (ARM + Thumb), ARMv5TE extensions, minimal CP15, disassembler | ARM7TDMI JSON suite passes; a self-written test passes for each v5 extension | Done |
| 2 | First pixel, ARM9 only: header parse, direct boot, main RAM, TCM, VRAM A LCDC, display mode 2 | A test ROM's VRAM image shows in Ghostty, pinned by a golden-frame test | Done |
| 3 | Both CPUs: scheduler, two bus views, WRAMCNT, IPC, IRQ, timers, DMA, HLE SWI, text BG | A libnds homebrew's console printf output displays correctly | Done |
| 4 | 2D complete: engines A/B, sprites, ext palettes, windows, blending, brightness, VRAM page table, capture | Every 2D test ROM's golden frame passes | Done |
| 5 | Commercial boot: cart protocol, AUXSPI saves, synthetic firmware, RTC, touch SPI, power, sound-register stubs | Pokémon Diamond boots, starts a new game, saves, and reloads the save (3D may be a non-drawing stub) | Done |
| 6 | Sound: 16 channels, PCM/ADPCM/PSG, capture, `cpal`, audio pacing | Waveform snapshot tests pass; a commercial game's sound is correct | Done |
| 7 | 3D: geometry engine, software rasterizer | 3D test ROM golden frames pass; Pokémon Diamond is playable | In progress |
| 8 | Performance and accuracy | Full speed on Apple Silicon for the main games | — |
| 9 | Internet: wireless hardware, a virtual access point, network settings in the synthetic firmware, a user-mode NAT in the frontend | A test ROM associates, gets an address by DHCP and exchanges UDP and TCP data | Started alongside Phase 7 |

Phase 9 started on 2026-12-24 while Phase 7 is open, on the maintainer's go-ahead. The marker stays
on Phase 7: the exception is for Phase 9 alone, and Phase 8 still waits for Phase 7's DoD.

Parallel track from Phase 1: debugger panels, trace diff (a reference emulator as the
oracle), replay-based regression tests.

## Decided

Settled by the maintainer on 2026-10-29. Each one is already reflected in AGENTS.md and the
gates; reopening one is a new `decision` issue.

- [x] **Package names** — library crates are `ninge-*` (`ninge-core`, `ninge-runner`,
      `ninge-tracediff`) and the frontend package is plain `ninge`, so `cargo install ninge`
      installs the binary; a package named `core` would collide with Rust's built-in crate.
      Enforced by `check_architecture.py`.
- [x] **Top-level state struct** — `Machine`, not the plan's `Nds` (plan §8 rule 10).
- [x] **`rayon` stays out of ninge-core.** The Phase 7 rasterizer is a pure per-scanline
      function in ninge-core, driven through a `ScanlineExecutor` trait that ninge-core defines
      with a sequential implementation. The `rayon` implementation lives outside core (in
      the frontend, or a dedicated crate added in Phase 7) and is passed in as a generic
      parameter — static dispatch, no thread dependency in core. Each scanline reads only an
      immutable snapshot and writes only its own line, so the output does not depend on
      scheduling; a test pins parallel output = sequential output. (AGENTS.md §2 rule 1.)
- [x] **Agent GPL-source rule** — agents open no GPL emulator source at all; humans may read
      it for ideas (plan §2). (AGENTS.md §3.3.)
- [x] **Built test ROMs are never committed.** Only their sources in `testroms/` are tracked.
      Golden tests build the ROMs from source (BlocksDS); CI installs the SDK. The clean-room
      scan fails on any tracked ROM, ours included, and the guard blocks `git` on one.
      (AGENTS.md §3.1.)
- [x] **License: Apache-2.0** (single license). `LICENSE` holds the text; every source
      carries `SPDX-License-Identifier: Apache-2.0` on line 1; dependencies are limited to
      the permissive allow-list in `deny.toml`. (AGENTS.md §3.7.)
- [x] **Coverage floor: 90% line coverage**, workspace-wide, over the unit tests, through
      `cargo-llvm-cov` in `./scripts/verify.sh` and CI. (AGENTS.md §5.9.)
- [x] **Repository** — `github.com/devgyurak/ninge`.
- [x] **Branch model** — PRs to `develop`, releases `develop` → `main`. After the first
      commit on `main`, create `develop` and protect both (PR + green CI). (AGENTS.md §7.)
- [x] **Toolchain** — an exact stable version in `rust-toolchain.toml` (≥ 1.85), bumped by
      its own `UPT:` PR; `verify.sh` refuses a floating channel. (AGENTS.md §4.)
- [x] **BlocksDS is required** — the official Docker image pinned by digest, the same locally
      and in CI. macOS CI cannot run Docker: the ubuntu `testroms` job builds the ROMs, the
      ubuntu verify job rebuilds and must match them, and the macOS job verifies the
      artifact's checksums. (AGENTS.md §7, docs/contributing/ci-and-release.md, decision #65.)
- [x] **Platforms** — macOS first-class, Linux CI-verified, **Windows planned**: no Windows
      code path yet, OS-specific frontend pieces stay behind one module. (AGENTS.md §2.)
- [x] **Savestate format** — binary serde encoding with a magic number and a format version;
      no backward compatibility before 1.0; a mismatch is refused with a clear error.
      (AGENTS.md §2 rule 5.)
- [x] **First commercial target: Pokémon Diamond.** Its overworld is 3D, so it cannot meet
      the plan's original "a 2D game plays from boot to save": Phase 5's DoD is now boot →
      new game → save → reload after restart, with the 3D engine allowed to be a stub that
      accepts geometry commands without drawing; Phase 7's DoD is Diamond fully playable.
      It is a **local, manual** check on the maintainer's own cartridge dump — never a CI
      test, a fixture, a golden hash, or a name in code (AGENTS.md §3.1, §3.5, §5.7). Its use
      of RTC, touch, and FLASH saves makes it a good Phase 5 exercise.
- [x] **Frame transfer** — kitty shared memory (`t=s`) where supported, direct zlib transfer
      (`t=d`, `o=z`) otherwise. Chosen at startup by a `t=s` query (Ghostty and kitty
      accept it; see Phase 0 checks), never by the terminal's name; a failed shm write
      falls back to zlib for good. (AGENTS.md §2 rule 12.)

## Phase 0 checks

Facts to confirm while building Phase 0, not decisions:

- [x] **Ghostty's kitty-graphics shared-memory (`t=s`) support** (plan §3.3) — supported.
      Measured 2026-11-02 on macOS 26.5 (arm64) with a throwaway probe: Ghostty 1.3.1 and
      kitty 0.49.2 answer an `a=q,t=s` query with `OK`, draw the image through both a plain
      placement and `U=1` Unicode placeholders, and unlink the object after reading it
      (`ENOENT` on reopen). Two images per frame, a fresh object name for each, aimed
      at 60 fps for 20 s: Ghostty took 1058 frames (2116 objects) and kitty 1059 (2118), about
      53 fps because the loop's own work was not subtracted from the pause. Both left 0
      objects behind and showed no stalls. Orca 1.4.219 answers the
      same query `EINVAL:unsupported transmission medium`, draws nothing, and leaves every
      object in place, so the frontend must detect support at run time and unlink its own
      probe object on a refusal. The reply (`ESC _G i=…;OK ESC \`) arrives before the DA1
      reply, which is how "no graphics reply" is told apart. Unverified: Linux (Ghostty and
      kitty); tmux and ssh were not tested, and the startup probe decides either way. macOS shm
      constraints confirmed: a name is at most 31 bytes including the leading `/` (32 gives
      `ENAMETOOLONG`); `write()` on the shm fd fails with `ENXIO`, so the data goes through
      `mmap`; `ftruncate` works once (a second call gives `EINVAL`).
- [x] **BlocksDS image** — `skylyrac/blocksds` tag `slim-v1.24.0`, multi-arch index digest
      `sha256:779f6193d1030c62e60d1f0f39c3e32cf4045c0bd224a45c0ceadf9d9ab01a51`. Code reads the
      digest only from `scripts/build_testroms.sh`; this line records it and
      `check_agent_config.py` keeps the two equal. It builds the bare-metal `smoke` ROM; the
      build is byte-identical across clean rebuilds and across arm64 and amd64.
- [x] The current stable Rust version to pin — `1.99.1` (released 2026-10-13).
- [x] **ARM7TDMI JSON suite** — `SingleStepTests/ARM7TDMI` (MIT, Apache-2.0-compatible),
      pinned to commit `e3097d88d428752736b949d94c094d5da50f0db6`. About 1 GB of `.json.bin`
      files in `v1/` (45 files, 891 MB): fetched into `tests/data/` (git-ignored) by
      `scripts/fetch_cpu_suite.sh`, which checks each file against the tracked
      `tests/cpu_suite/SHA256SUMS` (recorded after matching git blob ids with the commit's tree);
      never vendored. `check_agent_config.py` keeps this commit equal to the script's. ARMv4T
      only — v5TE gets self-written tests. The `.json.bin` reader is Phase 1 work.
      (AGENTS.md §5.1.)
- [x] **Trace-diff oracle** — a melonDS release binary over the GDB remote protocol (NooDS's
      binary as the fallback), installed by each developer, never redistributed. Line-oriented
      text traces, compared per CPU. Whether the stub reaches both CPUs is checked when the
      track starts. (AGENTS.md §6.)
- [x] **Releases** — SemVer `0.x`, tag-driven; `0.1.0` after the Phase 3 DoD; a `vX.Y.Z` tag
      on `main` publishes ninge-core and ninge to crates.io; the release PR bumps both
      versions, sets `publish = true` and refreshes `Cargo.lock`. ninge-runner and
      ninge-tracediff are not published (2026-11-11).
      The GitHub Release is created after the publish: `docs/release-notes/<version>.md`
      (written in the release PR, required before any upload) above notes generated from PR
      labels (`.github/release.yml`). GitHub Releases binaries (macOS arm64, Linux x86_64) and
      a Homebrew tap later. (AGENTS.md §7.)

## Open decisions

None. A new one is decided by a human and recorded in a GitHub issue labeled `decision`
(`.github/ISSUE_TEMPLATE/decision.md`); the PR that acts on it links the issue.
