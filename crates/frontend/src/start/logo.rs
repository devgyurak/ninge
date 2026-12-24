// SPDX-License-Identifier: Apache-2.0
//! The logo, `docs/logo/ninge-lockup.svg`, in three sizes of block characters: each character has 2 by
//! 4 dots, which are square, and a dot is there where the shape covers half of it. Lines thinner than
//! a dot, the screens' near edges and the rim of the barrel, get a dot. They are octants (Unicode 16),
//! which Ghostty and kitty draw themselves, whatever the font. The four with a single dot in a corner
//! are in another block and are not used: a line of the mark is a dot longer there, a letter's corner
//! a dot shorter.
//!
//! Drawn in the terminal's own text colour, since the logo is black or white only
//! (`docs/logo/README.md`).

/// For a wide terminal.
pub const LARGE: [&str; 14] = [
    "𜶪████████𜷤𜷞▂                                          𜶖▆▆𜵈",
    " 🮂▀𜴮𜶾𜴸🮂🮂🮂𜴅𜴦𜶫█▆𜶻▂                                      ▐██▌",
    "    🮂𜴅𜴣𜶜▂   🮂▀🮅█𜷤▄▂                                   ▐██▌",
    "        🮂𜴇𜶠𜶻   🮂𜴅𜴦𜶫█𜷞𜶻▂",
    "           🮂𜴅𜴦█████████𜵮𜴉             ▐██𜷤▆███𜷤𜷞𜶻     ▐██▌  ▐██𜷤▆███𜷤𜷞𜶻        𜷋𜷡𜷥███𜷤▆▟██▌     𜷋𜷡𜷥███𜷤𜷞𜶻",
    "               🮂▀𜶫███▛𜵱𜴐𜷋▆█𜷤𜷞▂        ▐███𜵰𜴗▀▀𜶫██𜷤    ▐██▌  ▐███𜵰𜴗▀▀𜶫██𜷤     ▗𜷥██𜵰𜴗▀▀🮅████▌   ▗𜷥██𜵰▀▀▀𜶫██𜷤▖",
    "                  🮂𜴅𜴦 𜵊▐█𜵰𜴂▀██▂       ▐██▛     𜴢██▙   ▐██▌  ▐██▛     𜴢██▙    ███▘      𜶫██▌  ▗███𜶰▂▂▂▂▂𜶵███▖",
    "                  ▂𜷋𜷡 𜷀▐█𜷤𜶻▄██🮂       ▐██▌      ███   ▐██▌  ▐██▌      ███   ▐██▌       ▐██▌  ▐█████████████▌",
    "               ▂▄𜷥███▙𜴷𜴜𜴅🮅█𜵰𜴗🮂        ▐██▌      ███   ▐██▌  ▐██▌      ███    ███▖      𜷥██▌  ▝███𜵇🮂🮂🮂🮂🮂🮂🮂🮂🮂",
    "           ▂𜷋𜷡█████████𜵮𜴀             ▐██▌      ███   ▐██▌  ▐██▌      ███    ▝𜶫██𜷤𜷞▄▄▆████▌   ▝𜶫██𜷤▄▄▄𜷥𜷤𜶻",
    "        ▂𜵡𜴖𜴂   ▂𜷋𜷡𜷥█𜴗𜴂🮂               ▐██▌      ███   ▐██▌  ▐██▌      ███      𜴅𜷚████𜵰🮅▜██▌     𜴅𜴦𜶫███𜵰𜴗𜴂",
    "    ▂𜷋𜴯𜴈🮂   ▂▄▆█𜵰▀🮂                                                            ▝██𜷤    ▟██𜴍",
    " ▂▄𜷇𜶲𜶬▂▂▂𜷋𜷡𜷥█🮅𜴂🮂                                                                𜴅𜶫███████𜴏",
    "𜶪████████𜵰𜴗🮂                                                                      𜴅▀𜴦𜴗▀𜴂",
];

/// For one of 100 columns.
pub const FULL: [&str; 10] = [
    "𜴥𜶫𜵰🮅🮅🮅𜶩𜷞𜶻                            ▆▆",
    "  🮂𜴆𜶜▂ 🮂▀🮅▆▄▂                        ██",
    "     🮂𜴄𜴜𜶻▂𜶭𜶶𜷚𜷤𜷞𜶻           ▂  ▂▂     𜶮𜶮  ▂▂ ▂▂         ▂▂▂  ▂      ▂▂",
    "         🮂▀𜶫██𜵰𜵷𜶁▄▄𜶻      ▐███🮅𜶫█𜷞   ██  ███𜵰🮅█𜷤𜶻    𜷡██🮅𜶫███▌  𜷋𜷥█🮅🮅█𜷤𜷞",
    "            🮂𜴅▘▌█▛𜴅█▌     ▐█▛   ▝█𜷤  ██  ██▘   ▜█𜵈  𜷥█𜴏    𜶫█▌ 𜶖██𜷛▄▄▄𜷣█▙",
    "           𜷋𜷡𜷥𜷀𜴝𜵠█𜷥𜵰▘     ▐█▌    ██  ██  ██    ▐█▌  ██▖    ▟█▌ ▐██🮅🮅🮅🮅🮅🮅𜴗",
    "       ▂𜵡𜴳🮅🮅𜶫██𜵮𜴀         ▐█▌    ██  ██  ██    ▐█▌  ▝𜶫█▆▄𜷡𜷥██▌  𜴦█𜷤▄▄▆𜷞",
    "    𜷋𜴯𜴁🮂 ▂𜷡𜷥𜴗𜴂🮂           ▝▀▘    ▀▀  ▀▀  ▀▀    ▝▀▘    𜷝█𜵄▀𜴂𜷖█▌    𜴅▀▀𜴂",
    "▂𜷋𜷇𜶮▂▂𜷋𜷡𜵰▀🮂                                           ▝𜶫█▆𜷥█𜴗",
    "𜴅▀▀▀▀▀𜴂🮂                                                 🮂🮂",
];

/// For one of 80 columns.
pub const SMALL: [&str; 7] = [
    "𜴦𜶏𜵄▀🮅𜷞𜶻▂                  𜶖▆",
    "  🮂𜴆𜴧▂🮂𜴦𜶩▄▂               ▝▀",
    "     🮂𜴅𜴦𜶫█𜵰𜵄𜷋▄▂    ██🮅𜶫▆𜶻 ▐█  ██🮅𜶫▆𜶻  𜷋𜷥🮅🮅𜷤█▌  𜷋▆🮅🮅𜷤𜶻",
    "         𜶮𜵚▐𜷂𜷖█    █▌  ▐█ ▐█  █▌  ▐█ ▐█    █▌ 𜶖█𜷤▆▆𜷥█▌",
    "     ▂𜷋𜷡𜷥█𜷤𜷛𜴅▀🮂    █▌  ▐█ ▐█  █▌  ▐█ ▝𜶫𜷞▂▂𜷡█▌  𜶫𜷠𜶮𜶮𜷝𜴸",
    "  ▂𜴧𜴆🮂▂𜷡𜵯▀🮂        ▀▘  ▝▀ ▝▀  ▀▘  ▝▀   𜷣𜷊▀𜵷█▌   🮂▀▀𜴂",
    "𜷡𜷟𜷛▄▆𜴗𜴂🮂                                𜴦🮅🮅▀",
];
