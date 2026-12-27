// SPDX-License-Identifier: Apache-2.0
//! The command log: every geometry command the engine executed, kept for the debugger
//! (`docs/hw/gx-stub.md`, "The command set"; the names are that table's).
//!
//! The log is debug output, not machine state. It is left out of a savestate (`serde(skip)`) and
//! never read by emulation, and the same ROM and input log rebuild it exactly. The price is that
//! the frame right after a load shows an empty log.
//!
//! Like Polygon RAM the log has two sets: the commands since the last SWAP_BUFFERS (filling) and
//! the commands of the frame that last swap handed on, through its own SWAP_BUFFERS (last
//! complete). The panel therefore lists the commands of the frame `Gpu3d::scene` shows.

use super::{MAX_PARAMS, parameter_count};

/// Words one set holds. A command takes one header word and its parameter words.
///
/// A heavy frame fills Vertex RAM (6144 vertices) and draws every vertex with a position (2 words
/// for VTX_16), a colour, a texture coordinate and a normal (1 each), each with its header word:
/// 6144 * 9 = 55,296 words. The rest of the room covers matrix and lighting commands. A frame
/// that needs more still renders; the log counts the commands it cannot keep.
pub const LOG_WORDS: usize = 65_536;

/// Bits of a header word: the command ID in the low byte, the parameter count above it.
const COUNT_SHIFT: u32 = 8;
const ID_MASK: u32 = 0xFF;

/// One logged command: its ID and the parameter words it ran with (none for a command without).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoggedCommand<'a> {
    /// The command ID, as `gx-stub.md`'s table numbers it.
    pub id: u8,
    /// The parameter words in order.
    pub params: &'a [u32],
}

/// One set: header and parameter words one after the other.
#[derive(Debug)]
struct Set {
    words: Vec<u32>,
    /// Commands kept.
    commands: u32,
    /// Commands that did not fit. Once one is dropped every later one is, so that what is kept is
    /// the start of the frame and not a sample.
    dropped: u32,
}

impl Set {
    fn new() -> Self {
        Self {
            words: Vec::with_capacity(LOG_WORDS),
            commands: 0,
            dropped: 0,
        }
    }

    /// Empties the set; the room stays.
    fn clear(&mut self) {
        self.words.clear();
        self.commands = 0;
        self.dropped = 0;
    }

    fn push(&mut self, id: u8, params: &[u32]) {
        let needed = 1 + params.len();
        if self.dropped > 0 || self.words.len() + needed > LOG_WORDS {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        // `params` is at most `MAX_PARAMS` (32) words, so the count fits above the ID.
        self.words
            .push(u32::from(id) | (params.len() as u32) << COUNT_SHIFT);
        self.words.extend_from_slice(params);
        self.commands += 1;
    }
}

/// A clone keeps the room a full set needs, so that commands logged after it never allocate.
impl Clone for Set {
    fn clone(&self) -> Self {
        let mut set = Self::new();
        set.words.extend_from_slice(&self.words);
        set.commands = self.commands;
        set.dropped = self.dropped;
        set
    }
}

/// The two sets of the log.
#[derive(Clone, Debug)]
pub struct CommandLog {
    sets: [Set; 2],
    /// The set being filled.
    fill: u8,
}

impl Default for CommandLog {
    fn default() -> Self {
        Self {
            sets: [Set::new(), Set::new()],
            fill: 0,
        }
    }
}

/// Every log is equal. The log is not machine state: a savestate leaves it out, so a machine that
/// was saved and loaded holds an empty one where the original holds frames of commands, and the
/// round-trip tests that compare the state with `==` would fail on it alone.
impl PartialEq for CommandLog {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for CommandLog {}

impl CommandLog {
    /// Notes a command the engine executed, in the set being filled. A SWAP_BUFFERS that then
    /// swaps the polygon sets calls [`CommandLog::swap`] too.
    pub(super) fn record(&mut self, id: u8, params: &[u32; MAX_PARAMS]) {
        let count = parameter_count(id).map_or(0, usize::from);
        let set = &mut self.sets[usize::from(self.fill & 1)];
        set.push(id, &params[..count]);
    }

    /// The sets exchange roles and the one the engine gets back is emptied: the same moment
    /// Polygon RAM swaps.
    pub(super) fn swap(&mut self) {
        self.fill ^= 1;
        self.sets[usize::from(self.fill & 1)].clear();
    }

    /// The words of room one set holds, to show that nothing grows it.
    #[cfg(test)]
    pub(super) fn capacity_for_test(&self) -> usize {
        self.sets.iter().map(|set| set.words.capacity()).sum()
    }

    /// The commands since the last SWAP_BUFFERS.
    pub fn filling(&self) -> Commands<'_> {
        Commands::of(&self.sets[usize::from(self.fill & 1)])
    }

    /// The commands of the frame the last SWAP_BUFFERS handed on, up to and including it.
    pub fn last_complete(&self) -> Commands<'_> {
        Commands::of(&self.sets[usize::from(!self.fill & 1)])
    }
}

/// The commands of one set, in execution order: an iterator over [`LoggedCommand`], and the
/// number the set could not keep.
#[derive(Clone, Debug)]
pub struct Commands<'a> {
    words: &'a [u32],
    len: u32,
    dropped: u32,
}

impl<'a> Commands<'a> {
    fn of(set: &'a Set) -> Self {
        Self {
            words: &set.words,
            len: set.commands,
            dropped: set.dropped,
        }
    }

    /// Commands that did not fit and are missing from the end of the list.
    pub const fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Commands kept and not yet taken from the iterator.
    pub const fn len(&self) -> u32 {
        self.len
    }

    /// Whether no command was kept.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<'a> Iterator for Commands<'a> {
    type Item = LoggedCommand<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (&header, rest) = self.words.split_first()?;
        let count = (header >> COUNT_SHIFT) as usize;
        // A header is written together with its `count` words, so they are there.
        let (params, rest) = rest.split_at(count.min(rest.len()));
        self.words = rest;
        self.len = self.len.saturating_sub(1);
        Some(LoggedCommand {
            id: (header & ID_MASK) as u8,
            params,
        })
    }
}
