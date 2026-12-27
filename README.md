<!-- README-KO.md is its approved Korean translation; change both together. -->

<div align="center">

<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/ninge-lockup-white.svg">
    <img src="docs/logo/ninge-lockup.svg" alt="ninge" width="360">
  </picture>
</h1>

**A terminal-native dual-screen handheld emulator, written from scratch in Rust**

[![CI](https://github.com/devgyurak/ninge/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/devgyurak/ninge/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
[![Rust 1.99.1](https://img.shields.io/badge/rust-1.99.1-orange?logo=rust)](rust-toolchain.toml)
[![Terminals: Ghostty · kitty](https://img.shields.io/badge/terminals-Ghostty%20%C2%B7%20kitty-informational)](#run)
[![Last commit](https://img.shields.io/github/last-commit/devgyurak/ninge/develop)](https://github.com/devgyurak/ninge/commits/develop)

[Try it](#try-it) · [Status](#status) · [Install](#install) · [Run](#run) · [Documentation](#documentation) ·
[Contributing](#contributing) · [Korean](README-KO.md)

<img src="docs/images/corvane.gif" width="640" alt="ninge in a Ghostty window: a 3D shooter on the top screen, its radar on the bottom screen, and the registers and disassembly beside them">

<sub>[Corvane](https://github.com/devgyurak/cleancart.nds/tree/main/games/corvane), an open-source game, playing its own demo in Ghostty.</sub>

</div>

**ninge** (said "ninji"; a twist on *hinge*, the joint between two screens) emulates a
Nintendo DS–compatible handheld inside the terminal. Both screens are drawn with the kitty
graphics protocol, so it runs in **Ghostty and kitty** only. The core is its own implementation, not
a port or a wrapper of another emulator, and it boots without any BIOS or firmware dump.

ninge is co-developed with Claude Code: nearly every non-merge commit has Claude as its co-author. What that
means for where the code comes from is under [How it is made](#how-it-is-made).

## Try it

You need no ROM of your own. [Corvane](https://github.com/devgyurak/cleancart.nds/tree/main/games/corvane) is an open-source (Apache-2.0)
3D shooter from [cleancart.nds](https://github.com/devgyurak/cleancart.nds), a homebrew collection by ninge's maintainer.

3D and sound need version 0.4.0. Until it is on crates.io, replace the first line below with
`cargo install --git https://github.com/devgyurak/ninge --branch develop ninge`. On Linux,
install the [system packages](#install) first. Then, in Ghostty or kitty:

```sh
cargo install ninge
curl -LO https://github.com/devgyurak/cleancart.nds/releases/download/corvane-v1.0.0/corvane-v1.0.0.zip
unzip corvane-v1.0.0.zip -d corvane
ninge corvane/corvane.nds
```

`X` is A (fire), `Z` is B (boost), the arrow keys move and Enter is Start. Left alone on its title
screen for 20 seconds, the game plays by itself.

## Status

ninge is early. Work follows the phases in [`docs/PLAN.md`](docs/PLAN.md); the current one is
in [`docs/STATUS.md`](docs/STATUS.md).

| Works today | Not yet |
|---|---|
| Both CPUs (ARMv5TE and ARMv4T) on a deterministic event scheduler | Performance work: it is a later phase, so a program may run below full speed |
| Both screens in 2D: backgrounds, sprites, windows, blending, display capture | The rest of the debugger: breakpoints and stepping, memory, video memory and event views |
| 3D: the geometry engine and a software rasterizer with textures, lighting, shadows, fog, edge marking and anti-aliasing | Layouts other than one screen above the other |
| Sound: 16 channels (PCM, ADPCM, PSG, noise) and capture, played through the default output device, which also sets the speed | Local wireless play between consoles |
| Keyboard, gamepad and mouse input; the touch screen, the microphone and the lid | |
| Cartridge reads, save chips (EEPROM, FLASH, FRAM) and save files | |
| The real-time clock, set from the host's clock | |
| HLE BIOS calls, direct boot and synthetic firmware: no dump needed | |
| Internet access for programs, off unless you ask for it; new, and little tested with real programs | |
| A first debugger: registers, disassembly, 3D commands and a polygon wireframe | |

The table describes the `develop` branch. A published release can be older: what each one
can and cannot do is in [`docs/release-notes/`](docs/release-notes/).

## Install

ninge needs Rust (the version pinned in [`rust-toolchain.toml`](rust-toolchain.toml) is the
one CI uses). From crates.io, from version 0.1.0 on:

```sh
cargo install ninge
```

From a clone of this repository:

```sh
cargo install --locked --path crates/frontend
```

macOS (Apple Silicon first) and Linux are supported; Windows is planned. On Linux the gamepad
support needs the libudev headers to build and the sound output needs the ALSA headers: install
`libudev-dev`, `libasound2-dev` and `pkg-config` (Debian and Ubuntu names) first.

## Run

Open Ghostty or kitty, then:

```sh
ninge                       # the start screen
ninge path/to/program.nds   # run a ROM at once
ninge --no-audio program.nds   # run without opening a sound device
ninge --volume 60 program.nds   # start at 60% volume
ninge --focus-pause program.nds   # pause while the terminal is not focused
ninge --3d-threads 2 program.nds   # draw the 3D scanlines on 2 threads
```

On the start screen, drop a ROM on the window and press Enter. You also set the save file and chip,
the volume, the network with its DNS server, and the options below there. A dropped `.sav` file
becomes the save; without one, the save is the `.sav` file beside the ROM.

ninge remembers these settings and the last programs in `ninge/start.conf`, in
`~/Library/Application Support` (macOS) or `~/.config` (Linux). They count for the start screen only:
`ninge program.nds` does just what its options say, and leaving it for the start screen keeps those
options there without remembering them; only what you change on the screen is remembered.

Sound plays through the default output device, and the device's clock keeps the speed. With
`--no-audio`, or when no device can be opened, ninge keeps the machine's own frame rate (about
59.83 Hz) instead and plays nothing.

With `--focus-pause`, ninge pauses, sound included, while its terminal is not focused, and goes
on when the focus comes back.

The 3D scanlines are drawn on a pool of threads. ninge times a few counts when it starts, for about
half a second, and recommends the one that is steady on your computer as busy as it is then: often
few, or one, while other programs use the cores. It takes that count unless you choose another (1 to
64), on the start screen, which shows the recommended one, or with `--3d-threads N`; `1` draws them on the emulation thread alone. The
picture is the same for every count.

The panel beside the screens says how well the run keeps up over the last second: its speed, the time
the slowest frame took to make (over about 16.7 ms it may stutter), the sound the device went without
since the start (pauses apart, and only with a sound device), and the number of 3D threads.

### Network

```sh
ninge --network program.nds                    # put the Internet behind the console's Wi-Fi
ninge --network --dns 192.0.2.53 program.nds   # ask this name server instead of the system's
```

The network is off unless you ask for it. With `--network` the console finds an access point named
`ninge` that its settings already know, and ninge passes the program's traffic on through ordinary
sockets, without administrator rights. A program reaches the Internet and the other devices of your
network, a home server for example, so run only programs you trust with it. It does not reach the
computer ninge runs on, nor addresses that start with `10.0.0.`, which the console's own network
uses. IPv4 only, and a `ping` gets no answer.

The console's network settings, with a hardware address made for you, are kept in one file for all
programs: `ninge/network.bin` in `~/Library/Application Support` (macOS) or `~/.local/share`
(Linux). `--network-settings PATH` names another. An online service a game was made for may
be closed; ninge names no replacement, and local wireless play between consoles is not supported.

With `--record`, the log also holds everything that arrived from the network, and the settings. Do
not share such a log if the program signed in anywhere.

**Known limitation: closing a Ghostty tab or window on macOS.** Ghostty keeps a closed tab's
program running for `undo-timeout` (5 seconds by default) so that the close can be undone, and
ends it only then, so ninge goes on, sound included, for about that long. In that time ninge
is told only that it lost the focus, as when you switch to another tab, so it cannot tell a
close from a switch. To make a close silent at once, either:

- run ninge with `--focus-pause`, which also pauses it whenever you switch away; or
- set `undo-timeout = 0` in Ghostty's config, which ends ninge at once but turns off undo for
  every tab; or
- keep undo elsewhere and give ninge a Ghostty instance of its own:
  `open -na Ghostty.app --args --undo-timeout=0 -e "$(command -v ninge)" /path/to/program.nds`

Press `Esc` twice to leave the program for the start screen, and `Ctrl-C` or `Ctrl-Q` to quit ninge.
Either way the save is written first. ninge runs programs you have the right to run, such as
homebrew you built yourself; it ships no ROMs and never needs a BIOS or firmware file.

| Console | Keyboard | Gamepad |
|---|---|---|
| D-pad | Arrow keys | D-pad or left stick |
| A, B | `X`, `Z` | East, South (by position, not by label) |
| X, Y | `S`, `A` | North, West |
| L, R | `Q`, `W` | Shoulder buttons |
| Start, Select | Enter, Backspace | Start, Select |
| Touch screen | Mouse: the left button is the pen. Or `Tab` for a cursor: `h` `j` `k` `l` move it, Space presses, `d` toggles a drag | |
| Microphone | `M`, held, is blowing into it | |
| Volume | `-` and `=`, 5% a press | |
| Lid | `` ` `` closes and opens it | |
| Game speed | `[` slower, `]` faster: 0.5x to 4x. `\` goes back to normal, and to the last speed again | |
| Leave for the start screen | `Esc`, twice within about three seconds | |

These are the defaults. To change them, run `ninge` without a ROM and press Enter on **Controls**:
each control can have another key and another gamepad button, the microphone, the lid and the speed
too. They
are kept in `ninge/controls.conf` in `~/Library/Application Support` (macOS) or `~/.config`
(Linux), as lines such as `key.a = X` and `pad.a = East`, and hold for every run.

At another speed the sound is played faster or slower too, so its pitch changes. A computer that cannot
reach the speed runs as fast as it can; the panel shows what it reaches. Online services may time
out while a program runs faster than normal.

A cartridge's save is kept in a file beside the ROM, with the extension `.sav`; `--save PATH`
names another file, and `--save-type TYPE` names the save chip when detecting it gets it
wrong.

## Build and test

```sh
./scripts/verify.sh            # the whole gate: config checks, fmt, clippy, tests, 90% coverage
./scripts/build_testroms.sh    # build our own test ROMs into testroms/build/ (needs Docker)
```

The test ROMs are bare-metal programs in [`testroms/`](testroms/), built with the
[BlocksDS](https://blocksds.skylyrac.net/) SDK from a Docker image pinned by digest, so
`verify.sh` needs [Docker](https://www.docker.com/). `ninge-runner` runs a ROM headlessly
and prints a hash of each screen:

```sh
cargo run -p ninge-runner -- testroms/build/smoke.nds --frames 3
# frames=3 top=<hash> bottom=<hash>
```

## Branches and releases

`develop` and `main` only change through pull requests, and CI must be green:

```
<prefix>/<summary>  ──PR──▶  develop  ──release PR──▶  main  ──tag vX.Y.Z──▶  crates.io
```

A branch off `develop` is merged by a PR whose title starts with a prefix (`ADD:`, `FIX:`,
`REF:`, `DEL:`, `DOCS:`, `UPT:`). A release is a PR from `develop` into `main` that bumps the
version, followed by a `vX.Y.Z` tag on `main`. The tag runs
[`release.yml`](.github/workflows/release.yml), which publishes `ninge-core` and `ninge` to
crates.io after the maintainer approves it, and creates the GitHub Release with the notes
from [`docs/release-notes/`](docs/release-notes/). `ninge-runner` and `ninge-tracediff` are
repository tools and are not published.

## How it is made

ninge is written with Claude Code. The maintainer sets the goals, settles the design decisions and
tries the result; the agent writes most of the code, the tests and the notes.

- **No code from another emulator is copied, ported or translated.** The coding agents may not open
  GPL emulator source, and a hook blocks the best-known projects. People may read it to understand how a problem was
  solved ([plan §2](docs/PLAN.md#2-legal-and-licensing-principles-apply-before-everything-else)).
  A reference emulator's release binary may be used only as a black box to compare with.
- **We do not call this a clean-room implementation.** A language model may have seen emulator source
  in its training data, and we cannot show that it did not. What you can check is in the repository:
  the notes the code is written from, the tests, and the history.
- **Hardware behavior comes from notes** in our own words in [`docs/hw/`](docs/hw/), mainly from
  GBATEK. Uncertain behavior is marked unverified, not guessed, and there is still a lot of it.
- **It has been run against programs checked on a console.** ninge itself has not been compared with a
  console side by side. The self-judging ROMs of [cleancart.nds](https://github.com/devgyurak/cleancart.nds) were run on a DS Lite; most of
  their expected values come from GBATEK and some were measured on it. Running them in ninge led to
  the changes in #368 to #385; they are not part of the automatic tests yet.
- **The automatic tests** are our own, plus the
  [SingleStepTests](https://github.com/SingleStepTests/ARM7TDMI) ARM7TDMI suite for the ARMv4T
  instructions.
- No commercial ROM, save, BIOS or firmware dump, or anything extracted from one, is in this
  repository — not even our own built test ROMs. Tests use only programs built from
  [`testroms/`](testroms/) and the CPU suite above.

The full rules are in [`AGENTS.md`](AGENTS.md) §3.

## Repository layout

```
crates/core/       ninge-core       the emulator: pure logic, no IO
crates/frontend/   ninge            the TUI and the `ninge` binary
crates/runner/     ninge-runner     headless runner: tests, traces, golden frames
crates/tracediff/  ninge-tracediff  trace comparison against a reference emulator
testroms/          our own bare-metal test ROM sources
tests/             integration tests, golden-frame hashes
docs/hw/           hardware notes in our own words
docs/              the plan, the current status, release notes, the logo
scripts/           verify.sh, test-ROM build, agent hooks
AGENTS.md          project conventions for every coding agent and contributor
```

## Documentation

| Document | What is in it |
|---|---|
| [`docs/PLAN.md`](docs/PLAN.md) ([Korean](docs/PLAN-KO.md)) | Goals, architecture, the phased roadmap ([§5](docs/PLAN.md#5-roadmap)), references ([§9](docs/PLAN.md#9-references)) |
| [`docs/STATUS.md`](docs/STATUS.md) | The current phase, each phase's done-when, settled decisions |
| [`docs/release-notes/`](docs/release-notes/) | What each release can and cannot do |
| [`docs/hw/`](docs/hw/README.md) | Hardware notes in our own words, which the code is written from |
| [`AGENTS.md`](AGENTS.md) | Architecture rules ([§2](AGENTS.md#2-architecture--never-violate)), source and legal rules ([§3](AGENTS.md#3-clean-room-and-legal-invariants--the-most-dangerous-part)), tests ([§5](AGENTS.md#5-tests--enforced-rules)) |
| [`testroms/README.md`](testroms/README.md) | Each test ROM and what it checks |
| [`tests/golden/README.md`](tests/golden/README.md) | How golden-frame hashes are made and when they may change |
| [Issues labeled `decision`](https://github.com/devgyurak/ninge/issues?q=label%3Adecision) | Design decisions with their context and alternatives |

## Contributing

Read [`AGENTS.md`](AGENTS.md) first: it holds the architecture rules, the source and legal
rules and the test conventions, and `./scripts/verify.sh` must pass before a pull request. Pull
requests go to `develop`.

## License

[Apache License 2.0](LICENSE).

ninge is not affiliated with, endorsed by or sponsored by Nintendo. Nintendo DS is a
trademark of Nintendo, named here only to say which hardware ninge is compatible with.
