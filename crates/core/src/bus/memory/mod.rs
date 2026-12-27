// SPDX-License-Identifier: Apache-2.0
//! The memory both CPUs see: main RAM, the two TCMs, the nine VRAM banks (as LCDC, and bank A as
//! engine A BG), the palette RAM, the 32 KiB of shared WRAM that WRAMCNT hands out, and the ARM7's own WRAM. Each
//! CPU has a page table of its own (`docs/hw/arm9-memory-map.md`, `docs/hw/vram-banks.md`,
//! `docs/hw/palette-ram.md`, `docs/hw/wramcnt.md`).
//!
//! Access order: (ARM9 only) TCM, then the page table. An address neither answers returns
//! `None` and the bus view sends it to the register devices (`Io`), which read 0 for an address
//! nothing holds and drop a write. Guest addresses never panic. WRAMCNT and the VRAMCNT registers stay here
//! because the page tables derive from them: a VRAMCNT write rebuilds the VRAM block of both tables
//! and a WRAMCNT write the shared-WRAM block.

mod vram;

pub(crate) use vram::{ExtPalette, ExtSlots, TEX_IMAGE_SLOT_BYTES};
pub use vram::{ExtPaletteBanks, Textures, VramMapping, VramWindow, VramWindowKind};

use super::TcmConfig;
use crate::cpu::Tcm;
use crate::gpu2d::{EngineId, EngineInputs};
use crate::io::device::{Width, read_bytes};
use serde::{Deserialize, Serialize};

/// Page size of the fast-path table: 16 KiB (AGENTS.md §2 rule 9).
const PAGE_SHIFT: u32 = 14;
const PAGE_SIZE: usize = 1 << PAGE_SHIFT;
const PAGE_MASK: u32 = (1 << PAGE_SHIFT) - 1;
/// Bytes of palette RAM one engine reads: its BG and OBJ tables (`palette-ram.md`, "Layout").
const PALETTE_HALF: usize = 1 << 10;
/// Bytes of OAM one engine reads: 128 entries of 8 bytes (`obj.md`).
const OAM_HALF: usize = 1 << 10;

/// One entry per page of the 4 GiB address space.
const PAGE_COUNT: usize = 1 << (32 - PAGE_SHIFT);

/// Main RAM: 4 MiB at `0200_0000h` (`arm9-memory-map.md`, "Main RAM").
const MAIN_RAM_BASE: u32 = 0x0200_0000;
const MAIN_RAM_SIZE: usize = 4 << 20;
/// The 16 MiB block the main RAM repeats through.
const MAIN_RAM_BLOCK_SIZE: usize = 16 << 20;
/// Physical TCM sizes: 32 KiB ITCM, 16 KiB DTCM (`cp15.md`, "C0,C0,0 / 1 / 2").
const ITCM_SIZE: usize = 32 << 10;
const DTCM_SIZE: usize = 16 << 10;

/// ARM7 WRAM: 64 KiB at `0380_0000h` (`memory-map.md`).
const WRAM7_BASE: u32 = 0x0380_0000;
const WRAM7_SIZE: usize = 64 << 10;
/// Shared WRAM: 32 KiB in two 16 KiB halves (`wramcnt.md`, "Registers").
const SHARED_WRAM_SIZE: usize = 32 << 10;
const WRAM_HALF_SIZE: usize = 16 << 10;
/// The window shared WRAM repeats through: `0300_0000h`-`03FF_FFFFh` for the ARM9; the ARM7's
/// shared part ends at `WRAM7_BASE` (`wramcnt.md`, "Behavior").
const WRAM_WINDOW_BASE: u32 = 0x0300_0000;
const WRAM_WINDOW_END: u32 = 0x0400_0000;
/// WRAMCNT at `0400_0247h` (ARM9) and its ARM7 read-only copy WRAMSTAT at `0400_0241h`.
const WRAMCNT_ADDR: u32 = 0x0400_0247;
const WRAMSTAT_ADDR: u32 = 0x0400_0241;
/// WRAMCNT bits 0-1: the allocation mode. Bits 2-7 are not used.
const WRAMCNT_MODE_MASK: u8 = 0x03;

/// The BIOS areas: 32 KiB at `FFFF_0000h` for the ARM9, 16 KiB at 0 for the ARM7 (`hle-swi.md`,
/// "The BIOS area").
pub(crate) const BIOS9_BASE: u32 = 0xFFFF_0000;
const BIOS9_SIZE: u32 = 32 << 10;
pub(crate) const BIOS7_BASE: u32 = 0;
const BIOS7_SIZE: u32 = 16 << 10;

/// The nine VRAM banks, A to I (`vram-banks.md`, "The banks").
pub(crate) const BANK_COUNT: usize = 9;
/// Bank indices used by name below.
const BANK_C: usize = 2;
const BANK_D: usize = 3;
const BANK_H: usize = 7;
const BANK_I: usize = 8;
/// VRAMSTAT: bank C is bit 0, bank D bit 1 (`vram-banks.md`, "VRAMSTAT (ARM7)").
const VRAMSTAT_D_SHIFT: u32 = 1;
/// Where each bank starts in the one VRAM buffer: alphabetical order, so the LCDC offsets.
const BANK_BASE: [usize; BANK_COUNT] = [
    0, 0x2_0000, 0x4_0000, 0x6_0000, 0x8_0000, 0x9_0000, 0x9_4000, 0x9_8000, 0xA_0000,
];
/// The size of each bank: 128, 128, 128, 128, 64, 16, 16, 32 and 16 KiB.
const BANK_SIZE: [usize; BANK_COUNT] = [
    0x2_0000, 0x2_0000, 0x2_0000, 0x2_0000, 0x1_0000, 0x4000, 0x4000, 0x8000, 0x4000,
];
/// 656 KiB in all.
const VRAM_SIZE: usize = 0xA_4000;
/// The LCDC window of the banks: bank X sits at `LCDC_BASE + BANK_BASE[X]`.
const LCDC_BASE: u32 = 0x0680_0000;
/// The VRAM block of the address space: the only part VRAMCNT writes can change.
pub(super) const VRAM_BLOCK_BASE: u32 = 0x0600_0000;
const VRAM_BLOCK_END: u32 = 0x0700_0000;
/// Palette RAM: 2 KiB at `0500_0000h`, repeated through its 16 MiB block (`palette-ram.md`,
/// "Layout" and "Behavior").
const PALETTE_BASE: u32 = 0x0500_0000;
const PALETTE_SIZE: usize = 2 << 10;
const PALETTE_BLOCK_SIZE: usize = 16 << 20;
/// OAM: 2 KiB at `0700_0000h` (engine A's 1 KiB, then engine B's), repeated through its 16 MiB
/// block (`obj.md`, "Registers and memory").
const OAM_BASE: u32 = 0x0700_0000;
const OAM_SIZE: usize = 2 << 10;
const OAM_BLOCK_SIZE: usize = 16 << 20;
/// VRAMCNT_A, at `0400_0240h`; B to G follow, WRAMCNT is at `0400_0247h`, and H and I at
/// `0400_0248h` and `0400_0249h` (`vram-banks.md`, "Registers").
pub(crate) const VRAMCNT_A_ADDR: u32 = 0x0400_0240;
const VRAMCNT_G_ADDR: u32 = 0x0400_0246;
const VRAMCNT_H_ADDR: u32 = 0x0400_0248;
const VRAMCNT_I_ADDR: u32 = 0x0400_0249;
/// VRAMCNT bits 3-4: OFS.
const VRAMCNT_OFS_SHIFT: u32 = 3;
const VRAMCNT_OFS_MASK: u8 = 0x03;
/// VRAMCNT bit 7: enable.
const VRAMCNT_ENABLE: u8 = 0x80;
/// The bits each VRAMCNT keeps, A to I: MST (bits 0-1, and bit 2 for C-G), OFS (bits 3-4, not for
/// E, H, I) and enable (`vram-banks.md`, "VRAMCNT bits").
const VRAMCNT_USED: [u8; BANK_COUNT] = [0x9B, 0x9B, 0x9F, 0x9F, 0x87, 0x9F, 0x9F, 0x83, 0x83];
/// VRAMCNT bits 0-2: MST.
const VRAMCNT_MST_MASK: u8 = 0x07;

/// Which memory a page of the address space is backed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Nothing answers on the fast path; I/O and unmapped addresses use the slow path.
    Unmapped,
    /// Main RAM.
    MainRam,
    /// The VRAM banks, as LCDC or (bank A) as engine A BG VRAM; one buffer for all nine.
    Vram,
    /// The palette RAM, 2 KiB repeated through its block (`palette-ram.md`).
    Palette,
    /// The OAM, 2 KiB repeated through its block (`obj.md`).
    Oam,
    /// The shared WRAM, as WRAMCNT allocates it to the CPU asking.
    SharedWram,
    /// The BIOS area: synthetic, reads zero, writes are ignored (`hle-swi.md`, "The BIOS area").
    Bios,
    /// The ARM7's own 64 KiB WRAM.
    Wram7,
}

/// What share of the 32 KiB shared WRAM a CPU owns (`wramcnt.md`, "WRAMCNT bits").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WramShare {
    /// Nothing.
    None,
    /// Bytes 0-16383 of the shared WRAM.
    First16,
    /// Bytes 16384-32767.
    Second16,
    /// All 32 KiB.
    All32,
}

impl WramShare {
    /// `(start, length)` inside the shared WRAM, or `None` when the CPU owns nothing.
    fn span(self) -> Option<(usize, usize)> {
        match self {
            Self::None => None,
            Self::First16 => Some((0, WRAM_HALF_SIZE)),
            Self::Second16 => Some((WRAM_HALF_SIZE, WRAM_HALF_SIZE)),
            Self::All32 => Some((0, SHARED_WRAM_SIZE)),
        }
    }
}

/// WRAMCNT as decoded (`wramcnt.md`, "WRAMCNT bits"). A debugger's memory view (#57) shows each
/// CPU's window from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WramState {
    /// Bits 0-1.
    pub mode: u8,
    /// What the ARM9 owns.
    pub arm9: WramShare,
    /// What the ARM7 owns.
    pub arm7: WramShare,
}

/// One VRAMCNT register as decoded (`vram-banks.md`, "VRAMCNT bits").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VramBankState {
    /// Bit 7.
    pub enabled: bool,
    /// Bits 0-2 (bit 2 is not used by banks A, B, H and I, so it reads 0 there).
    pub mst: u8,
    /// Bits 3-4 (not used by banks E, H and I, so it reads 0 there).
    pub offset: u8,
    /// What the register means for this bank (`vram-banks.md`, "Where each bank goes").
    pub mapping: VramMapping,
}

/// One page-table entry: a region and an offset into that region's buffer, never a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Page {
    region: Region,
    /// Offset in the region's buffer of the first byte of this page.
    offset: u32,
}

const UNMAPPED_PAGE: Page = Page {
    region: Region::Unmapped,
    offset: 0,
};

/// The RAM buffers and the two page tables. Plain data: the buffers are allocated once in
/// [`Memory::new`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    main_ram: Vec<u8>,
    itcm: Vec<u8>,
    dtcm: Vec<u8>,
    // The nine VRAM banks in one buffer, A first (`vram-banks.md`, "The banks"), and their
    // VRAMCNT registers.
    vram: Vec<u8>,
    vramcnt: [u8; BANK_COUNT],
    // The palette RAM (`palette-ram.md`); the ARM9 alone sees it.
    palette: Vec<u8>,
    // The OAM (`obj.md`); the ARM9 alone sees it.
    oam: Vec<u8>,
    // The ARM7's own WRAM (64 KiB); only the ARM7 view reaches it.
    wram7: Vec<u8>,
    // The shared WRAM (32 KiB) and the WRAMCNT mode (bits 0-1) that splits it (`wramcnt.md`).
    shared_wram: Vec<u8>,
    wramcnt: u8,
    // Derived from `vramcnt` and `wramcnt`, so the tables are not saved; `build_page_table`
    // rebuilds both. Empty after a load until then, which reads as all-unmapped rather than
    // panicking. One entry per 16 KiB page, one table per CPU (the page-table decision is
    // recorded in the PR that added #22).
    #[serde(skip)]
    pages9: Vec<Page>,
    #[serde(skip)]
    pages7: Vec<Page>,
}

/// Which bank's VRAMCNT register sits at `addr`: A-G at `0400_0240h`-`0400_0246h`, H and I at
/// `0400_0248h` and `0400_0249h`; `0400_0247h` is WRAMCNT (`vram-banks.md`, "Registers").
fn vramcnt_index(addr: u32) -> Option<usize> {
    match addr {
        VRAMCNT_A_ADDR..=VRAMCNT_G_ADDR => Some((addr - VRAMCNT_A_ADDR) as usize),
        VRAMCNT_H_ADDR => Some(BANK_H),
        VRAMCNT_I_ADDR => Some(BANK_I),
        _ => None,
    }
}

/// The entry for the page holding `addr`; an address outside a (not yet built) table is unmapped.
fn page_of(pages: &[Page], addr: u32) -> Page {
    pages
        .get((addr >> PAGE_SHIFT) as usize)
        .copied()
        .unwrap_or(UNMAPPED_PAGE)
}

/// Points every page of `[base, end)` at `region`, repeating `span` (start, length in the
/// region's buffer) through the window one page at a time; no span leaves them unmapped.
fn map_window(
    pages: &mut [Page],
    base: u32,
    end: u32,
    region: Region,
    span: Option<(usize, usize)>,
) {
    let first = (base >> PAGE_SHIFT) as usize;
    let count = ((end - base) >> PAGE_SHIFT) as usize;
    let Some(window) = pages.get_mut(first..first + count) else {
        return;
    };
    for (i, page) in window.iter_mut().enumerate() {
        *page = match span {
            Some((start, len)) => Page {
                region,
                offset: (start + (i * PAGE_SIZE) % len) as u32,
            },
            None => UNMAPPED_PAGE,
        };
    }
}

/// The bytes of `buf` at `offset`, or zeros when the range is outside it (an invariant we
/// own, kept total so a guest address cannot panic).
fn bytes_at<const N: usize>(buf: &[u8], offset: usize) -> [u8; N] {
    buf.get(offset..offset.saturating_add(N))
        .and_then(|bytes| bytes.try_into().ok())
        .unwrap_or([0; N])
}

/// Copies `bytes` into `buf` at `offset`; a range outside the buffer is dropped.
fn put_bytes<const N: usize>(buf: &mut [u8], offset: usize, bytes: [u8; N]) {
    if let Some(slot) = buf.get_mut(offset..offset.saturating_add(N)) {
        slot.copy_from_slice(&bytes);
    }
}

/// Where a TCM holds `addr`: the offset into its buffer, if the TCM is enabled and the address
/// is inside its region. The TCM repeats through the region, so the offset is taken modulo the
/// physical size (`arm9-memory-map.md`, "Tightly coupled memory").
// TODO(hw-unverified): a size field outside 3-23 and an unaligned base follow `cp15.md` as
// written (`arm9-memory-map.md`, "Unverified").
fn tcm_offset(tcm: &Tcm, physical: usize, addr: u32) -> Option<usize> {
    if !tcm.enabled {
        return None;
    }
    let delta = u64::from(addr).checked_sub(u64::from(tcm.base))?;
    if delta >= tcm.size {
        return None;
    }
    usize::try_from(delta % physical as u64).ok()
}

impl Memory {
    /// Memory in its power-on state.
    // TODO(hw-unverified): all RAM starts at zero, and the VRAMCNT registers and WRAMCNT start at 0, which
    // GBATEK does not state (`arm9-memory-map.md`, "Unverified"; `vram-banks.md`, "Unverified";
    // `wramcnt.md`, "Unverified"; `palette-ram.md`, "Unverified").
    // TODO(hw-unverified): OAM starts at zero too (`obj.md`, "Unverified").
    pub(crate) fn new() -> Self {
        let mut memory = Self {
            main_ram: vec![0; MAIN_RAM_SIZE],
            itcm: vec![0; ITCM_SIZE],
            dtcm: vec![0; DTCM_SIZE],
            vram: vec![0; VRAM_SIZE],
            vramcnt: [0; BANK_COUNT],
            palette: vec![0; PALETTE_SIZE],
            oam: vec![0; OAM_SIZE],
            wram7: vec![0; WRAM7_SIZE],
            shared_wram: vec![0; SHARED_WRAM_SIZE],
            wramcnt: 0,
            pages9: Vec::new(),
            pages7: Vec::new(),
        };
        memory.build_page_table();
        memory
    }

    /// Rebuilds both page tables from the mapping state. Called at construction and after a
    /// savestate load (`savestate`) only: a VRAMCNT write rebuilds just the VRAM block
    /// (`build_vram_pages`) and a WRAMCNT write just the shared WRAM block (`build_wram_pages`).
    // Per-CPU tables: the decision is recorded in the PR that added #22.
    // The extended-palette slots are read by the 2D engines (`ext_slots`, #32) and the texture slots
    // by the rasterizer (`textures`, #50).
    // TODO(hw-unverified): main RAM mirrors through its whole 16 MiB block, GBATEK's general
    // rule (`arm9-memory-map.md`, "Unverified").
    // TODO(hw-unverified): the palette RAM repeats through its 16 MiB block, and the ARM7 has
    // none (`palette-ram.md`, "Unverified").
    // TODO(hw-unverified): the same two rules for OAM (`obj.md`, "Unverified").
    pub(crate) fn build_page_table(&mut self) {
        self.pages9.clear();
        self.pages9.resize(PAGE_COUNT, UNMAPPED_PAGE);
        self.pages7.clear();
        self.pages7.resize(PAGE_COUNT, UNMAPPED_PAGE);
        // Both CPUs see main RAM repeated through its 16 MiB block.
        for pages in [&mut self.pages9, &mut self.pages7] {
            map_window(
                pages,
                MAIN_RAM_BASE,
                MAIN_RAM_BASE + MAIN_RAM_BLOCK_SIZE as u32,
                Region::MainRam,
                Some((0, MAIN_RAM_SIZE)),
            );
        }
        // The synthetic BIOS, one per CPU (`hle-swi.md`); it has no backing buffer.
        map_window(
            &mut self.pages9,
            BIOS9_BASE,
            BIOS9_BASE + BIOS9_SIZE,
            Region::Bios,
            Some((0, PAGE_SIZE)),
        );
        map_window(
            &mut self.pages7,
            BIOS7_BASE,
            BIOS7_BASE + BIOS7_SIZE,
            Region::Bios,
            Some((0, PAGE_SIZE)),
        );
        // The palette RAM is the ARM9's alone; each 16 KiB page of the block points at offset 0 and
        // `region_bytes` takes the offset modulo its 2 KiB (a page holds eight repeats).
        map_window(
            &mut self.pages9,
            PALETTE_BASE,
            PALETTE_BASE + PALETTE_BLOCK_SIZE as u32,
            Region::Palette,
            Some((0, PALETTE_SIZE)),
        );
        // OAM is the ARM9's alone too, repeated the same way.
        map_window(
            &mut self.pages9,
            OAM_BASE,
            OAM_BASE + OAM_BLOCK_SIZE as u32,
            Region::Oam,
            Some((0, OAM_SIZE)),
        );
        self.build_vram_pages();
        self.build_wram_pages();
    }

    /// Rebuilds the VRAM block (`0600_0000h`-`06FF_FFFFh`) of both tables: the invalidation a
    /// VRAMCNT write needs (`vram-banks.md`, "Behavior"). Everything outside that block is left
    /// alone.
    ///
    /// Banks are laid down from I back to A, so where two enabled banks cover the same page the
    /// earlier bank's entry is the one left (`vram-banks.md`, "Overlap").
    // TODO(hw-unverified): the earlier bank wins an overlap, in the ARM7's table too, and an
    // address in the block that no bank holds is unmapped: no mirrors (`vram-banks.md`,
    // "Unverified").
    // TODO(hw-unverified): a disabled bank, or one whose MST is not 0 here, is unmapped at its
    // LCDC address (`vram-banks.md`, "Unverified").
    fn build_vram_pages(&mut self) {
        for pages in [&mut self.pages9, &mut self.pages7] {
            map_window(pages, VRAM_BLOCK_BASE, VRAM_BLOCK_END, Region::Vram, None);
        }
        for bank in (0..BANK_COUNT).rev() {
            let lcdc = LCDC_BASE + BANK_BASE[bank] as u32;
            let mapping = self.vram_bank(bank).mapping;
            let span = Some((BANK_BASE[bank], BANK_SIZE[bank]));
            if let Some(base) = mapping.cpu_base(lcdc) {
                let end = base + BANK_SIZE[bank] as u32;
                map_window(&mut self.pages9, base, end, Region::Vram, span);
            }
            if let Some(base) = mapping.arm7_base() {
                let end = base + BANK_SIZE[bank] as u32;
                map_window(&mut self.pages7, base, end, Region::Vram, span);
            }
        }
    }

    /// Rebuilds the `0300_0000h` block of both tables: the invalidation a WRAMCNT write needs
    /// (`wramcnt.md`, "Changing the mode"). Everything outside that block is left alone.
    // TODO(hw-unverified): the ARM7's contiguous 96 KiB at `037F_8000h` follows from the
    // repetition rule, not from a GBATEK statement (`wramcnt.md`, "Unverified").
    // TODO(hw-unverified): the repetition of the shared half and of the ARM7's WRAM through
    // their windows is GBATEK's general rule (`wramcnt.md`, "Unverified").
    fn build_wram_pages(&mut self) {
        let state = self.wramcnt();
        map_window(
            &mut self.pages9,
            WRAM_WINDOW_BASE,
            WRAM_WINDOW_END,
            Region::SharedWram,
            state.arm9.span(),
        );
        // The ARM7 sees what it owns of the shared WRAM below `0380_0000h`, or its own WRAM when
        // it owns none; above that it always sees its own WRAM.
        let (region, span) = match state.arm7.span() {
            Some(span) => (Region::SharedWram, Some(span)),
            None => (Region::Wram7, Some((0, WRAM7_SIZE))),
        };
        map_window(&mut self.pages7, WRAM_WINDOW_BASE, WRAM7_BASE, region, span);
        map_window(
            &mut self.pages7,
            WRAM7_BASE,
            WRAM_WINDOW_END,
            Region::Wram7,
            Some((0, WRAM7_SIZE)),
        );
    }

    /// WRAMCNT as decoded. The debugger's memory viewer (#57) shows each CPU's window from it.
    pub fn wramcnt(&self) -> WramState {
        let mode = self.wramcnt & WRAMCNT_MODE_MASK;
        let (arm9, arm7) = match mode {
            0 => (WramShare::All32, WramShare::None),
            1 => (WramShare::Second16, WramShare::First16),
            2 => (WramShare::First16, WramShare::Second16),
            _ => (WramShare::None, WramShare::All32),
        };
        WramState { mode, arm9, arm7 }
    }

    /// The extended-palette slots both engines read, from the nine VRAMCNT registers as they are
    /// now (`extended-palettes.md`, "Which bank backs a slot").
    pub(crate) fn ext_slots(&self) -> ExtSlots {
        let mappings: [VramMapping; BANK_COUNT] =
            std::array::from_fn(|bank| self.vram_bank(bank).mapping);
        vram::ext_slots(&mappings)
    }

    /// Which bank backs each extended-palette slot of engine A, or of engine B when `engine_b`
    /// (`extended-palettes.md`, "Which bank backs a slot").
    pub(crate) fn ext_palette_banks(&self, engine_b: bool) -> ExtPaletteBanks {
        self.ext_slots().banks(engine_b)
    }

    /// The OBJ extended palette of engine A, or of engine B when `engine_b`: slot 0 only.
    pub(crate) fn ext_obj_palette(&self, engine_b: bool) -> ExtPalette<'_> {
        let slots = self.ext_slots();
        let slot = if engine_b { slots.obj_b } else { slots.obj_a };
        ExtPalette::new(&self.vram, [slot, None, None, None])
    }

    /// The texture image and palette slots, from the nine VRAMCNT registers as they are now: what
    /// the rasterizer (#49-#50) reads (`vram-banks.md`).
    pub fn textures(&self) -> Textures<'_> {
        let mappings: [VramMapping; BANK_COUNT] =
            std::array::from_fn(|bank| self.vram_bank(bank).mapping);
        Textures::new(&self.vram, vram::tex_slots(&mappings))
    }

    /// The BG extended palettes of engine A, or of engine B when `engine_b`.
    pub(crate) fn ext_bg_palette(&self, engine_b: bool) -> ExtPalette<'_> {
        let slots = self.ext_slots();
        ExtPalette::new(&self.vram, if engine_b { slots.bg_b } else { slots.bg_a })
    }

    /// One BG or OBJ window of the 2D engines, as a renderer reads it by offset
    /// (`vram-banks.md`, "The 2D engines' view of a window").
    pub(crate) fn vram_window(&self, kind: VramWindowKind) -> VramWindow<'_> {
        VramWindow::new(self, kind)
    }

    /// The bytes of banks A-D while the CPU sees them as LCDC VRAM (enabled, MST 0), else `None`
    /// for that bank. The VRAM display mode reads one of them (`display-mode-vram.md`).
    pub(crate) fn lcdc_banks(&self) -> [Option<&[u8]>; 4] {
        std::array::from_fn(|bank| {
            let start = BANK_BASE[bank];
            (self.vram_bank(bank).mapping == VramMapping::Lcdc)
                .then(|| self.vram.get(start..start + BANK_SIZE[bank]))
                .flatten()
        })
    }

    /// The bytes of bank `block` (0-3 for A-D) for the capture unit to write, while the CPU sees
    /// the bank as LCDC VRAM (enabled, MST 0); `None` for a bank in any other mapping
    /// (`display-capture.md`, "Edge cases").
    // TODO(hw-unverified): a capture into a bank that is not in LCDC mode writes nothing.
    pub(crate) fn lcdc_bank_mut(&mut self, block: usize) -> Option<&mut [u8]> {
        let start = *BANK_BASE.get(block)?;
        let size = *BANK_SIZE.get(block)?;
        (self.vram_bank(block).mapping == VramMapping::Lcdc)
            .then(|| self.vram.get_mut(start..start + size))
            .flatten()
    }

    /// The 2 KiB of palette RAM: engine A's BG and OBJ tables, then engine B's (`palette-ram.md`,
    /// "Layout"). A debugger's palette panel (#57) shows it.
    pub fn palette(&self) -> &[u8] {
        &self.palette
    }

    /// The 2 KiB of OAM: engine A's 128 entries and parameter groups, then engine B's (`obj.md`,
    /// "Registers and memory"). The debugger's OAM view (#58) shows it.
    pub fn oam(&self) -> &[u8] {
        &self.oam
    }

    /// The 1 KiB of OAM engine `which` reads: 128 entries of 8 bytes (`obj.md`, "Registers and
    /// memory"); A has the first half and B the second.
    pub(crate) fn oam_of(&self, which: EngineId) -> &[u8] {
        let (oam_a, oam_b) = self
            .oam()
            .split_at_checked(OAM_HALF)
            .unwrap_or((self.oam(), &[]));
        match which {
            EngineId::A => oam_a,
            EngineId::B => oam_b,
        }
    }

    /// What engine `which` reads to draw a line: its windows of BG and OBJ VRAM, its half of the
    /// palette RAM (`palette-ram.md`, "Layout"), the extended palettes the banks VRAMCNT maps
    /// now and its half of OAM.
    // TODO(hw-unverified): the extended-palette slots are read as the line starts, though the
    // hardware reads them while it draws (`extended-palettes.md`, "Unverified").
    // TODO(hw-unverified): OAM is read at the start of the line, and a store during a visible
    // line lands at once (`obj.md`, "Unverified").
    pub(crate) fn engine_inputs(&self, which: EngineId) -> EngineInputs<'_> {
        let (palette_a, palette_b) = self
            .palette()
            .split_at_checked(PALETTE_HALF)
            .unwrap_or((self.palette(), &[]));
        let oam = self.oam_of(which);
        match which {
            EngineId::A => EngineInputs::main(
                self.vram_window(VramWindowKind::BgA),
                self.vram_window(VramWindowKind::ObjA),
                palette_a,
                self.ext_bg_palette(false),
                self.ext_obj_palette(false),
                oam,
            ),
            EngineId::B => EngineInputs::sub(
                self.vram_window(VramWindowKind::BgB),
                self.vram_window(VramWindowKind::ObjB),
                palette_b,
                self.ext_bg_palette(true),
                self.ext_obj_palette(true),
                oam,
            ),
        }
    }

    /// The region backing the page that holds `addr`, as the ARM9 sees it.
    #[cfg(test)]
    pub(crate) fn region(&self, addr: u32) -> Region {
        page_of(&self.pages9, addr).region
    }

    /// The region backing the page that holds `addr`, as the ARM7 sees it.
    #[cfg(test)]
    pub(crate) fn region7(&self, addr: u32) -> Region {
        page_of(&self.pages7, addr).region
    }

    /// VRAMCNT of bank `bank` (0 = A to 8 = I) as decoded; a bank past I reads as disabled.
    pub fn vram_bank(&self, bank: usize) -> VramBankState {
        let value = self.vramcnt.get(bank).copied().unwrap_or(0);
        let enabled = value & VRAMCNT_ENABLE != 0;
        let mst = value & VRAMCNT_MST_MASK;
        let offset = (value >> VRAMCNT_OFS_SHIFT) & VRAMCNT_OFS_MASK;
        VramBankState {
            enabled,
            mst,
            offset,
            mapping: vram::mapping(bank, enabled, mst, offset),
        }
    }

    /// VRAMCNT_A as decoded.
    pub fn vram_a(&self) -> VramBankState {
        self.vram_bank(0)
    }

    /// All nine VRAMCNT registers as decoded, A first.
    pub fn vram_banks(&self) -> [VramBankState; BANK_COUNT] {
        std::array::from_fn(|bank| self.vram_bank(bank))
    }

    /// The page table of CPU `ARM9`.
    fn pages<const ARM9: bool>(&self) -> &[Page] {
        if ARM9 { &self.pages9 } else { &self.pages7 }
    }

    /// The bytes of `region` at `offset`, or `None` for a region the page table does not back.
    // TODO(hw-unverified): an empty ARM9 window (mode 3) falls through to the slow path, reads 0
    // and drops writes (`wramcnt.md`, "Unverified").
    fn region_bytes<const N: usize>(&self, region: Region, offset: usize) -> Option<[u8; N]> {
        let buf = match region {
            Region::MainRam => &self.main_ram,
            Region::Vram => &self.vram,
            // The palette repeats every 2 KiB inside a page too, so the offset wraps here.
            Region::Palette => return Some(bytes_at(&self.palette, offset % PALETTE_SIZE)),
            Region::Oam => return Some(bytes_at(&self.oam, offset % OAM_SIZE)),
            Region::SharedWram => &self.shared_wram,
            Region::Wram7 => &self.wram7,
            // The BIOS is synthetic: it reads zero (`hle-swi.md`, "The BIOS area").
            // TODO(hw-unverified): the ARM7 BIOS is read-protected on hardware.
            Region::Bios => return Some([0; N]),
            Region::Unmapped => return None,
        };
        Some(bytes_at(buf, offset))
    }

    /// The bytes `pages` map for an access of `N` bytes at the aligned `addr`, or `None` when
    /// the page is I/O or unmapped and the register devices answer. The bus stage CPU reads share;
    /// the CPU-only TCM stage sits in front of it.
    fn page_bytes<const ARM9: bool, const N: usize>(&self, addr: u32) -> Option<[u8; N]> {
        let page = page_of(self.pages::<ARM9>(), addr);
        let offset = page.offset as usize + (addr & PAGE_MASK) as usize;
        self.region_bytes(page.region, offset)
    }

    /// What an ARM9 data read of `N` bytes at the aligned `addr` finds in a TCM, if a TCM answers.
    ///
    /// The ITCM has priority over the DTCM; in load mode it claims the address but only
    /// writes reach it, so the read goes underneath (`None`: the page table answers).
    // TODO(hw-unverified): GBATEK says the ITCM "appears to have priority"; taken as certain.
    // TODO(hw-unverified): a load-mode ITCM over an enabled DTCM reads underneath, not the
    // DTCM (`arm9-memory-map.md`, "Unverified").
    fn tcm_load<const N: usize>(&self, tcm: &TcmConfig, addr: u32) -> Option<[u8; N]> {
        match tcm_offset(&tcm.itcm, ITCM_SIZE, addr) {
            Some(offset) if !tcm.itcm.load_mode => Some(bytes_at(&self.itcm, offset)),
            Some(_) => None,
            None => match tcm_offset(&tcm.dtcm, DTCM_SIZE, addr) {
                Some(offset) if !tcm.dtcm.load_mode => Some(bytes_at(&self.dtcm, offset)),
                _ => None,
            },
        }
    }

    /// The bytes a data read of `N` bytes at `addr` finds in memory, with no side effect, or
    /// `None` when the register devices answer. `addr` is aligned down to `N`, the way the memory
    /// system ignores the bits below the access width. The ARM7 has no TCM: its `tcm` is
    /// [`TcmConfig::NONE`].
    // TODO(hw-unverified): the rest of the ARM7 bus reads 0 (`wramcnt.md`, "Unverified").
    pub(crate) fn load<const ARM9: bool, const N: usize>(
        &self,
        tcm: &TcmConfig,
        addr: u32,
    ) -> Option<[u8; N]> {
        let addr = addr & !(N as u32 - 1);
        self.tcm_load(tcm, addr)
            .or_else(|| self.page_bytes::<ARM9, N>(addr))
    }

    /// The bytes an instruction fetch of `N` bytes at `addr` finds in memory, or `None` when the
    /// register devices answer.
    // TODO(hw-unverified): a fetch inside the DTCM region, or from a load-mode ITCM, reads the
    // memory underneath (`arm9-memory-map.md`, "Unverified").
    pub(crate) fn fetch<const ARM9: bool, const N: usize>(
        &self,
        tcm: &TcmConfig,
        addr: u32,
    ) -> Option<[u8; N]> {
        let addr = addr & !(N as u32 - 1);
        match tcm_offset(&tcm.itcm, ITCM_SIZE, addr) {
            Some(offset) if !tcm.itcm.load_mode => Some(bytes_at(&self.itcm, offset)),
            _ => self.page_bytes::<ARM9, N>(addr),
        }
    }

    /// Stores `N` bytes at `addr` (aligned down to `N`). A TCM takes the store whether or not
    /// it is in load mode. Returns whether memory took it: `false` sends the store to the
    /// register devices (an I/O port or an unmapped address, and a VRAM byte write, which
    /// the devices drop).
    // TODO(hw-unverified): the ITCM wins over an overlapping DTCM (see `Memory::load`).
    pub(crate) fn store<const ARM9: bool, const N: usize>(
        &mut self,
        tcm: &TcmConfig,
        addr: u32,
        bytes: [u8; N],
    ) -> bool {
        let addr = addr & !(N as u32 - 1);
        if let Some(offset) = tcm_offset(&tcm.itcm, ITCM_SIZE, addr) {
            put_bytes(&mut self.itcm, offset, bytes);
            return true;
        }
        if let Some(offset) = tcm_offset(&tcm.dtcm, DTCM_SIZE, addr) {
            put_bytes(&mut self.dtcm, offset, bytes);
            return true;
        }
        let page = page_of(self.pages::<ARM9>(), addr);
        let offset = page.offset as usize + (addr & PAGE_MASK) as usize;
        match page.region {
            // VRAM, the palette and OAM take 16-bit and 32-bit writes only; a byte write is ignored
            // (`vram-banks.md`, "Behavior"; `palette-ram.md`, "Behavior"; `obj.md`). The ARM7's own
            // mapping of banks C and D is the one exception: its table holds VRAM only there, so
            // every VRAM page the ARM7 reaches takes a byte store.
            // GBATEK states it for palette RAM and OAM; TODO(hw-unverified): the rule is taken to
            // cover the BG and OBJ windows too (`vram-banks.md`, "Unverified").
            Region::Vram | Region::Palette | Region::Oam if N == 1 && ARM9 => false,
            Region::Unmapped => false,
            // ROM: the write is taken and dropped, it is not an I/O access.
            Region::Bios => true,
            region => {
                self.put_region(region, offset, bytes);
                true
            }
        }
    }

    /// Writes `bytes` into the buffer behind `region`.
    fn put_region<const N: usize>(&mut self, region: Region, offset: usize, bytes: [u8; N]) {
        let buf = match region {
            Region::MainRam => &mut self.main_ram,
            Region::Vram => &mut self.vram,
            Region::Palette => {
                put_bytes(&mut self.palette, offset % PALETTE_SIZE, bytes);
                return;
            }
            Region::Oam => {
                put_bytes(&mut self.oam, offset % OAM_SIZE, bytes);
                return;
            }
            Region::SharedWram => &mut self.shared_wram,
            Region::Wram7 => &mut self.wram7,
            Region::Bios | Region::Unmapped => return,
        };
        put_bytes(buf, offset, bytes);
    }

    /// VRAMSTAT: bit 0 is bank C and bit 1 bank D, each set while the bank is enabled in the ARM7
    /// mapping (MST 2). OFS is not reflected and bits 2-7 are 0 (`vram-banks.md`, "VRAMSTAT").
    fn vramstat(&self) -> u8 {
        let in_arm7 = |bank: usize| {
            u8::from(matches!(
                self.vram_bank(bank).mapping,
                VramMapping::Arm7 { .. }
            ))
        };
        in_arm7(BANK_C) | (in_arm7(BANK_D) << VRAMSTAT_D_SHIFT)
    }

    /// What CPU `ARM9` reads from the memory-control block at `offset` bytes past VRAMCNT_A:
    /// WRAMCNT and the VRAMCNT registers for the ARM9, WRAMSTAT and VRAMSTAT for the ARM7. GBATEK
    /// marks VRAMCNT write-only, but it reads back (`vram-banks.md`, "Reading VRAMCNT").
    /// This is the memory-control block of the I/O map (`Owner::Memory`), kept here because the page
    /// tables derive from these registers (#109); it has no side effect, so a peek and a read are the
    /// same.
    // WRAMCNT is documented R/W in one place and write-only in another; it reads back.
    // TODO(hw-unverified): WRAMSTAT is the stored 2-bit mode (`wramcnt.md`, "Unverified").
    // TODO(hw-unverified): VRAMCNT_E-I read back as A-D do, and a bit the bank does not use reads 0
    // (`vram-banks.md`, "Unverified").
    pub(crate) fn read_control<const ARM9: bool>(&self, offset: u32, width: Width) -> u32 {
        read_bytes(offset, width, |at| {
            match (ARM9, VRAMCNT_A_ADDR.wrapping_add(at)) {
                (true, WRAMCNT_ADDR) | (false, WRAMSTAT_ADDR) => self.wramcnt,
                (true, addr) => vramcnt_index(addr)
                    .and_then(|bank| self.vramcnt.get(bank).copied())
                    .unwrap_or(0),
                (false, VRAMCNT_A_ADDR) => self.vramstat(),
                _ => 0,
            }
        })
    }

    /// Writes the memory-control block at `offset` bytes past VRAMCNT_A, each byte to the
    /// register at its own address: VRAMCNT_A-I or WRAMCNT. The ARM7 has none (WRAMCNT is
    /// ARM9-only), and a byte on no register is dropped.
    // TODO(hw-unverified): the ARM7's write to VRAMSTAT is ignored (`vram-banks.md`,
    // "Unverified").
    // TODO(hw-unverified): a byte on no register is dropped (`arm9-memory-map.md`, "Unverified").
    pub(crate) fn write_control<const ARM9: bool>(
        &mut self,
        offset: u32,
        width: Width,
        value: u32,
    ) {
        if !ARM9 {
            return;
        }
        (0..width.bytes()).for_each(|i| {
            let byte = (value >> (8 * i)) as u8;
            let addr = VRAMCNT_A_ADDR.wrapping_add(offset).wrapping_add(i);
            match vramcnt_index(addr) {
                Some(bank) => self.write_vramcnt(bank, byte),
                None if addr == WRAMCNT_ADDR => self.write_wramcnt(byte),
                None => {}
            }
        });
    }

    /// Whether the buffers have the sizes `new` allocates and each VRAMCNT holds only used bits.
    /// A savestate that decodes to anything else is corrupt (`savestate`); the accessors stay
    /// total either way, so this guards behavior, not memory safety.
    pub(crate) fn is_well_formed(&self) -> bool {
        self.main_ram.len() == MAIN_RAM_SIZE
            && self.itcm.len() == ITCM_SIZE
            && self.dtcm.len() == DTCM_SIZE
            && self.vram.len() == VRAM_SIZE
            && self.palette.len() == PALETTE_SIZE
            && self.oam.len() == OAM_SIZE
            && self.wram7.len() == WRAM7_SIZE
            && self.shared_wram.len() == SHARED_WRAM_SIZE
            && self
                .vramcnt
                .iter()
                .zip(VRAMCNT_USED)
                .all(|(&cnt, used)| cnt & !used == 0)
            && self.wramcnt & !WRAMCNT_MODE_MASK == 0
    }

    /// Stores the VRAMCNT of bank `bank` and rebuilds the VRAM block of both page tables, since
    /// the write can move the bank.
    // TODO(hw-unverified): the bits a bank does not use are dropped (`vram-banks.md`,
    // "Unverified").
    fn write_vramcnt(&mut self, bank: usize, value: u8) {
        if let (Some(slot), Some(&used)) = (self.vramcnt.get_mut(bank), VRAMCNT_USED.get(bank)) {
            *slot = value & used;
        }
        self.build_vram_pages();
    }

    /// Stores WRAMCNT (bits 2-7 dropped) and rebuilds the shared WRAM block of both page tables,
    /// since the write moves ownership.
    fn write_wramcnt(&mut self, value: u8) {
        self.wramcnt = value & WRAMCNT_MODE_MASK;
        self.build_wram_pages();
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
