// SPDX-License-Identifier: Apache-2.0
//! The logo, `docs/logo/ninge-lockup.svg`, in three sizes of block characters: each character has 2 by
//! 4 dots, which are square, and its shape is the closest to the logo's there that the halves, quarters
//! and quadrants of U+2580 to U+259F can give. Every font has those. The finer ones of later Unicode
//! versions show as `?` in a terminal that leaves them to its font.
//!
//! Two shapes that range lacks stand here as the characters they look like, the upper quarter
//! `\u{1FB82}` and the upper three quarters `\u{1FB85}`. They are never printed: the screen draws them as
//! [`reversed`] lower blocks.
//!
//! Drawn in the terminal's own text colour, since the logo is black or white only
//! (`docs/logo/README.md`).

/// For a wide terminal.
pub const LARGE: [&str; 15] = [
    "▗█████████▆▄                                          ▂▂▂",
    "  ▀▀█🮂🮂🮂🮂🮂▀🮅██▄▂                                      ███",
    "     🮂▀▆▂▂   ▀▀██▄▄                                   ███",
    "         ▀▚▄▂   🮂▀🮅██▄▂                               ▀▀▀",
    "            🮂▀██████████▌             ▄▄▄▂▄▄▄▄▂       ▄▄▄   ▄▄▄▂▄▄▄▄▂           ▂▄▄▄▄▂▂▄▄▄        ▂▄▄▄▄▂",
    "                ▀▀████▀▂▗▄██▆▄        ██████████▄▖    ███   ██████████▄▖      ▆███████████      ▆████████▄▖",
    "                   🮂▀▘▐ ██▛▀▜█▙       ███▛🮂   ▜██▙    ███   ███▛🮂   ▜██▙    ▗███▀🮂   ▀▜███    ▗███▀    ▀███▖",
    "                   ▂▄▖▐ ██▙▄▟█▛       ███      ▐██▌   ███   ███      ▐██▌   ███▘      ▝███    ████▆▆▆▆▆▆████",
    "                ▄▄████▄🮂▝▀██🮅▀        ███      ▐██▌   ███   ███      ▐██▌   ███▖       ███    ████🮅🮅🮅🮅🮅🮅🮅🮅🮅🮅",
    "            ▂▄██████████▌             ███      ▐██▌   ███   ███      ▐██▌   ▝███▄▂   ▄████    ▝███▄    ▄",
    "         ▄▞▀🮂   ▂▄▆██▀🮂               ███      ▐██▌   ███   ███      ▐██▌     🮅███████████      🮅████████▘",
    "     ▂▄🮅🮂🮂   ▄▄██▀▀                   ▀▀▀      ▝▀▀▘   ▀▀▀   ▀▀▀      ▝▀▀▘      ▟██▛▀▀🮂🮂███        🮂▀▀▀▀🮂",
    "  ▄▄█▂▂▂▂▂▄▆██▀🮂                                                               ▐██▙▄▄▄███▀",
    "▝█████████🮅▀                                                                     🮅█████🮅▀",
    "                                                                                    🮂",
];

/// For one of 100 columns.
pub const FULL: [&str; 10] = [
    "▗▆▆▆▆▆▆▄▂                            ▂▂",
    "  ▀▀▄▂ 🮂▀█▄▄                         ██",
    "     🮂▀▆▂▂ ▀🮅▆▄▂                     🮅🮅",
    "         ▀▀█████▘▂▂▂      ▆▆▄▆▆▄▄    ▆▆  ▆▆▄▆▆▄▄      ▄▄▆▆▆▄▆▆   ▂▄▆▆▆▄▂",
    "            🮂▀🮅▗▐█▀██     ██▛▀🮂▀█▙▖  ██  ██▛▀🮂▀█▙▖  ▗▟█▀▀🮂▀███  ▄██🮂🮂▀▜█▙",
    "            ▂▄▆▝▐█▄██     ██    ▐█▌  ██  ██    ▐█▌  ▐█▛     ██  █████████▌",
    "         ▄▄█████▖🮂🮂🮂      ██    ▐█▌  ██  ██    ▐█▌  ▝██▄  ▂▟██  ▜██🮂🮂🮂▂🮂🮂",
    "     ▂▄🮅🮂🮂 ▄▆🮅▀🮂          ██    ▐█▌  ██  ██    ▐█▌   ▝▀████🮅██   ▀🮅███🮅▘",
    "  ▄▄▀🮂 ▂▄█▀▀                                          ▝██▂▂▄█▛",
    "▝🮅🮅🮅🮅🮅🮅▀🮂                                               ▀🮅🮅🮅▀",
];

/// For one of 80 columns.
pub const SMALL: [&str; 8] = [
    "▗▄▄▄▄▄",
    " 🮂▀▄▄▀▀▆▄▖                █▌",
    "     ▀▆▄▟██▄▖      ▄▄▄▄▂  ▄▖  ▄▄▄▄▂    ▄▄▄▄▄▖   ▂▄▄▄",
    "        🮂▀🮅▌▆🮅█▖   █▛🮂▀▜█ █▌  █▛🮂▀▜█ ▗▆▛🮂🮂▀█▌ ▗▟█▄▄█▆▖",
    "        ▂▄▆▌🮅▆█▘   █▌  ▐█ █▌  █▌  ▐█ ▐█    █▌ ▐██🮅🮅🮅🮅▘",
    "     ▄🮅▀▜██▀▘      █▌  ▐█ █▌  █▌  ▐█  ▀█▆▆██▌  ▝🮅▆▆█",
    " ▂▄▀▀▄▄🮅▀▘                             ▀█▄▄█▘",
    "▝▀▀▀▀▀                                  🮂🮂🮂",
];

/// The lower block that shows as `shape` in reverse video, if `shape` is one of the two that U+2580 to
/// U+259F lack.
pub fn reversed(shape: char) -> Option<char> {
    match shape {
        '\u{1FB82}' => Some('\u{2586}'),
        '\u{1FB85}' => Some('\u{2582}'),
        _ => None,
    }
}
