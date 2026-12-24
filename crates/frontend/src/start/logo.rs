// SPDX-License-Identifier: Apache-2.0
//! The logo as block characters: `docs/logo/ninge-symbol-small.svg` and `ninge-wordmark.svg`, each
//! quarter of a cell full where the shape covers half of it. Drawn in the terminal's own text colour,
//! since the logo is black or white only (`docs/logo/README.md`).

/// The mark.
pub const MARK: [&str; 11] = [
    " ▄▄▄▖",
    "▐█████▙▄",
    " ▀▜███████▄▖",
    "    ▝▀███████▙▄▄▄▄▖",
    "        ▀▜██████████▖",
    "           ▐███▌  ██▌",
    "        ▄▟██████████▘",
    "    ▗▄███████▛▀▀▀▀▘",
    " ▄▟███████▀▘",
    "▐█████▛▀▘",
    " ▀▀▀▀",
];

/// The name, to go beside the mark.
pub const WORD: [&str; 10] = [
    "           ▄▄",
    "           ██",
    "▗▄  ▄      ▄▖  ▄▄  ▖          ▄  ▗▄       ▖",
    "███████▄   ██  ███████▄   ▗▟███████   ▗▟█████▄",
    "██▌   ▜█▌  ██  ██▘   ▜█▌  ██▘   ▝██  ▗██▙▄▄▄██▙",
    "██    ▐█▌  ██  ██    ▐█▌ ▝██     ██  ▐██▀▀▀▀▀▀▀",
    "██    ▐█▌  ██  ██    ▐█▌  ▀██▄▄▄███   ▜█▙▄▄▄▙▖",
    "▀▀    ▝▀▘  ▀▀  ▀▀    ▝▀▘    ██▀▀▀██     ▀▀▀▀▘",
    "                            ▀█████▛",
    "                              ▀▀▀",
];

/// The name alone, for a smaller terminal.
pub const SMALL_WORD: [&str; 7] = [
    "        █▌",
    "        ▀▘",
    "▐████▄  █▌ ████▙▖  ▗▟██▙█▌ ▗▄███▄▖",
    "▐█  ▝█▌ █▌ █▌  ▐█ ▗█▘  ▝█▌ ██▄▄▄█▙",
    "▐█   █▌ █▌ █▌  ▐█  █▙▄▄▟█▌ ▜█▄▄▄▖",
    "▝▀   ▀▘ ▀▘ ▀▘  ▝▀   ██▀▜█▌   ▀▀▀",
    "                    ▝▀█▛▀",
];
