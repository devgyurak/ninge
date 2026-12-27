// SPDX-License-Identifier: Apache-2.0
//! The savestate container (issue #19): magic, format version, ROM fingerprint, then the
//! encoded machine. Expected values come from the layout contract of the issue and from ARM
//! instruction encodings (ARM ARM, "A3 The ARM Instruction Set"); the FNV-1a constants are the
//! published ones (offset basis `cbf29ce484222325h`, prime `100000001b3h`). The fingerprint is
//! recomputed here by a reference loop so a test never depends on the code it checks.
//!
//! Byte layout: `0..8` magic, `8..12` version (LE), `12..20` ROM length (LE u64), `20..28`
//! FNV-1a 64 of the ROM (LE u64), `28..` the machine.

use super::*;
use crate::bus::{Region, VramBankState, VramMapping};
use crate::cart::save::{SaveChip, SaveType};
use crate::cart::test_image::{Image, words};
use crate::cpu::Bus;
use crate::io::DeviceId;
use crate::io::irq::Requests;
use crate::scheduler::LineEvent;
use crate::{Buttons, Input, Machine, Screen, StopReason, StopSet};

/// Length and FNV-1a 64 of a power-on machine's savestate: pins the layout (see the test).
const PINNED_LEN: usize = 5_582_952;
const PINNED_HASH: u64 = 0xdd1f_6807_7fa0_95f8;
/// The same pin for `counter_rom` after 2 frames: a non-`None` header, non-zero registers and RAM,
/// so a reordered `Header` or `Cpu` field changes it (the power-on pin cannot see those). The hash
/// moved when direct boot began setting WRAMCNT = 3 (one register byte and the shared-WRAM
/// contents); the length is unchanged. Version 6 (#104) added the display timing state and a second
/// queued event, so both pins moved. Version 7 (#24) added the IPC block: 50 bytes at power-on (two
/// FIFOs of 16 + 3 one-byte varints each, two ports of 6 one-byte fields), so both lengths grew by
/// 50. Version 8 (#25) added both CPUs' timers: 34 bytes at power-on (4 timers of 4 one-byte fields
/// and a one-byte dirty mask, twice), so both lengths grew by 34. Version 9 (#109) split the
/// devices out of the memory block without moving a byte and dropped the dirty mask: one byte per
/// timer set, so both lengths shrank by 2 and both hashes moved (the version field changed too).
/// Version 10 (#26) added both CPUs' DMA channels: 7 one-byte fields a channel and four fill words
/// for each CPU, so both lengths grew by 2 x (4 x 7 + 4) = 64 and both hashes moved. Version 11
/// (#112) no longer saves the event queue, so both lengths shrank (the power-on state by its two
/// queued events and the sequence counter, the booted one by more) and both hashes moved. Version
/// 12 (#27) added both CPUs' SWI records (two one-byte `None`s each): the power-on length grew by 4
/// and both hashes moved. The booted length grew by more because the synthetic ARM7 program now
/// runs through the BIOS traps, which changes the registers it ends with. Version 13 (#27) added
/// each core's halted flag and the ARM7's HALTCNT request, three one-byte bools: both lengths grew
/// by 3 and both hashes moved. Version 14 (#28) added the palette RAM: 2048 bytes behind a two-byte
/// length, so both lengths grew by 2050 and both hashes moved. Version 15 (#28) added engine A's
/// BGxCNT and scroll registers: twelve `u16`s, each a one-byte varint while zero, so both lengths
/// grew by 12 and both hashes moved. Version 16 (#28) added the four frame buffers: 196,608
/// one-byte zero pixels and four three-byte lengths at power-on, so that length grew by 196,620;
/// the booted one grew by more because its screens hold colors (multi-byte varints). Both hashes
/// moved. Version 17 (#29) added both CPUs' KEYCNT, one `u16` each, a one-byte varint while zero:
/// both lengths grew by 2 and both hashes moved. Version 18 (#135) added the ARM9's divider and
/// square-root unit: seven fields for the divider (mode, numerator, denominator, quotient,
/// remainder, flag, end time) and four for the square root, each a one-byte varint or bool while
/// zero, so both lengths grew by 11 and both hashes moved. Version 19 (#35) replaced bank A's 128
/// KiB buffer and one VRAMCNT byte with all nine banks in one 656 KiB buffer and nine VRAMCNT
/// bytes: both lengths grew by the same amount and both hashes moved. Version 20 (#30) added engine
/// B's registers (13 bytes, all zero at power on), and the booted machine now draws engine B's
/// screen white instead of black, which costs three more bytes in each of its 2 x 49,152
/// lower-screen pixels. Version 21 (#30) added the affine layers' registers and internal reference
/// points: 2 engines x 2 layers x 8 bytes while they are zero. Version 22 (#30) added both engines'
/// MOSAIC: one byte each while it is zero. Version 23 (#31) added the OAM: 2048 bytes behind a
/// two-byte length, so both lengths grew by 2050 and both hashes moved. Version 24 (#33) added both
/// engines' window registers: 2 x (2 + 2 + 1 + 1) one-byte varints while they are zero, so both
/// lengths grew by 12 and both hashes moved. Version 25 (#34) added both engines' BLDCNT, BLDALPHA
/// and BLDY: 2 x 3 one-byte varints while they are zero, so both lengths grew by 6 and both hashes
/// moved. Version 26 (#34) added both engines' MASTER_BRIGHT: 2 one-byte varints while they are
/// zero, so both lengths grew by 2 and both hashes moved. Version 31 (#186) dropped the input
/// waiting for the next frame, which `run_frame` now takes: a default `Input` is three one-byte
/// fields, so both lengths shrank by 3 and both hashes moved. Version 32 (#186) moved the latched
/// input out of both keypads (3 bytes each) into one copy in `Io` (3 bytes), so both lengths shrank
/// by 3 again and both hashes moved. Version 33 (#37) added the cartridge slot's registers and
/// transfer state: 20 bytes of one-byte varints, bytes and the 8 command bytes while they are zero
/// (the booted pin also has RESB set, which is a varint of 5 bytes, so its length grew by 24), and
/// both hashes moved. Direct boot now leaves the cartridge's chip ID in main RAM (#37): the booted
/// state's content changed, not its layout, so only the booted hash moved and the version stayed.
/// Version 34 (#37) added the transfer's total size and the time of the next word (two one-byte
/// fields while idle), so both lengths grew by 2 and both hashes moved. Version 35 (#38) added the
/// save chip: its type, an empty memory, the idle session, three flags, the byte AUXSPIDATA reads
/// and the time of the SPI byte in flight (eight one-byte fields with no chip fitted), so both
/// lengths grew by 8 and both hashes moved. Version 36 (#38) added the bytes a chip of unknown type
/// records of its open session; with no session open they take no space, so only the version in the
/// header changed and both hashes moved. Version 37 (#39) added the SPI bus and the firmware chip:
/// SPICNT, SPIDATA, the time the unit on the wire is done and the interrupt's due time (four
/// one-byte fields while idle), and the chip's own fields with its 256 KiB image behind a
/// three-byte length, so both lengths grew by 262,156 and both hashes moved. Version 38 (#40) added
/// the clock chip and the host's time in the input: RTCCNT, the chip's offset, weekday base, two
/// status bytes, two three-byte alarms, the adjust and free bytes and the idle session (fourteen
/// fields, each a one-byte varint at power-on) and the input's `wall_time` (one byte while zero),
/// so both lengths grew by 15 and both hashes moved. Direct boot now leaves the BIOS and firmware
/// values in main RAM (#39): the booted state's content changed, not its layout, so only the booted
/// pin moved (its length by 2, the words that stopped being zero) and the version stayed. Version
/// 43 (#45): each of the 16 sound channels gained its start time and the six registers it latches
/// (one-byte varints at power-on), so both lengths grew by 112 and both hashes moved. Version 44
/// (#45): each channel gained its IMA-ADPCM decoder state, six one-byte varints at power-on, so
/// both lengths grew by 96 and both hashes moved. Version 45 (#45): each channel gained its number
/// and its noise generator (four one-byte varints at power-on), so both lengths grew by 64 and both
/// hashes moved. Version 46 (#46): each capture unit's end time became a start time and five
/// latched fields (nine one-byte fields at power-on instead of four), so both lengths grew by 2 x 5
/// = 10 and both hashes moved. SOUNDBIAS now starts at `200h` (`sound-registers.md`, "Start
/// values"): the state's content changed, not its layout, so the version stayed; `200h` is a
/// two-byte varint where 0 was one, so both lengths grew by 1 and both hashes moved. Version 47:
/// each of the 16 sound channels keeps a sample clock (the count, the time and the period, three
/// one-byte varints at power-on) in place of the one period it latched, because a TMR write while a
/// channel plays now moves it (`spu.md`, "Position"), so both lengths grew by 16 x 2 = 32 and both
/// hashes moved. Version 48 (#48): the geometry engine's command FIFO and PIPE (a 256-entry ring:
/// two bytes of entries each, plus the lengths), the command it executes and a `None`, every DMA
/// channel's due time and the machine's ARM9 hold time grew the power-on state by 535: 2 + 256 x 2
/// for the ring, 3 bytes of lengths, 8 PIPE bytes, 1 for `None`, 8 x 1 for the eight due times and
/// 1 for the hold. The booted state grew by 12, the words that stopped being zero. Both hashes
/// moved. Version 49 (#48): the geometry engine's matrices and stacks: 71 matrices of 16 elements
/// (five current ones, two one-entry stacks and 2 x 32 stack entries), each the identity at
/// power-on (the diagonal's `1000h` is a two-byte varint, the twelve zeros one byte each: 20
/// bytes), so both lengths grew by 71 x 20 = 1,420 and both hashes moved. Version 50 (#48): the
/// geometry engine's vertex state and the two sets of Polygon RAM and Vertex RAM grew the power-on
/// state by 55: the position 3, the colour 3 (`7FFFh` is a three-byte varint), the texture
/// coordinates 2, five attribute words 5, the list state 2, four held vertices of 8 bytes, two
/// empty RAM sets 4, and the buffer index, the overflow flag, the swap bits and the lock-up flag 4.
/// The booted state grew by the same 55. Both hashes moved. Version 51 (#48): the geometry engine's
/// four lights (a direction of three words and a colour each), the material (four colours and the
/// table switch), the 128-byte shininess table and the effective texture coordinates grew both
/// states by 151: 12 + 4 + 4 + 1 + 128 + 2. Version 52 (#48): the geometry engine's POS_RESULT
/// (four words) and VEC_RESULT (three halfwords) grew both states by 7, one zero byte each at
/// power-on. Version 56 (#49): the 3D layer's picture, 256 x 192 pixels of two zero bytes each at
/// power-on and the length, grew both states by 98 307. Version 57 (#49): DISP_1DOT_DEPTH, a 15-bit
/// register that is one zero byte at power-on, grew both states by 1. Version 58: each IPC FIFO's
/// copy of the last word received, one zero byte each at power-on, is gone, so both states lost 2.
/// Version 59: each of the 16 sound channels' last level and the level Hold keeps over a restart, one
/// zero byte each at power-on, grew both states by 32.
/// Version 60: the count of polygons a full RAM dropped, one zero byte in both states.
/// Version 63: each of the eight DMA channels' transfer end and whether it was enabled again meanwhile, two
/// zero bytes a channel in both states, grew both by 16, and
/// whether the ARM9 waits for the bus by 1.
/// Version 64: the floor of each of the 19 device event slots, one zero byte each at power-on, grew
/// both states by 19.
/// Version 65: the wireless block and WIFIWAITCNT grew both states by 4665: the RAM's 4096 zero
/// halfwords and its length (2), 384 register halfwords of one to three bytes and their length (2), the
/// chips' 139 bytes (105 baseband registers and their length, 32 RF registers, the byte to write) and
/// one byte. Version 66: its clock, four zero bytes, and its two event slots' floors.
/// Version 67: its transmitter, three zero bytes, and one floor. Version 68: its receiver, one zero byte,
/// and one floor. Version 69: no access point, one zero byte, and one floor.
/// The hashes changed once more with the same layout: the firmware's first access-point slot and W_POWER_TX.
const PINNED_BOOTED_LEN: usize = 6_172_876;
const PINNED_BOOTED_HASH: u64 = 0x44ce_db46_686a_2087;
/// Bytes before the encoded machine.
const HEADER_LEN: usize = 28;
/// The main-RAM word the counter program increments (outside the 0x100-byte ARM9 binary).
const COUNTER_ADDR: u32 = 0x0200_0800;
/// Bank A's LCDC window (`docs/hw/vram-banks.md`).
const LCDC_A: u32 = 0x0680_0000;

/// `MOV r2, #0x02000000`.
const MOV_R2_RAM: u32 = 0xE3A0_2402;
/// `ADD r2, r2, #0x800`.
const ADD_R2_800: u32 = 0xE282_2B02;
/// `LDR r3, [r2]`.
const LDR_R3_R2: u32 = 0xE592_3000;
/// `ADD r3, r3, #1`.
const ADD_R3_1: u32 = 0xE283_3001;
/// `STR r3, [r2]`.
const STR_R3_R2: u32 = 0xE582_3000;
/// `B` back to the `LDR`: the branch sits at word 5, R15 reads its address + 8, so the offset is
/// (2*4 - (5*4 + 8)) / 4 = -5 words.
const B_TO_LDR: u32 = 0xEAFF_FFFB;
/// `MOV r0, #0x04000000`.
const MOV_R0_IO: u32 = 0xE3A0_0301;
/// `ADD r0, r0, #0x240` (r0 = VRAMCNT_A).
const ADD_R0_240: u32 = 0xE280_0D09;
/// `MOV r1, #0x80` (enable, MST 0 = LCDC).
const MOV_R1_80: u32 = 0xE3A0_1080;
/// `STRB r1, [r0]`.
const STRB_R1_R0: u32 = 0xE5C0_1000;
/// `MOV r2, #0x06800000`.
const MOV_R2_LCDC: u32 = 0xE3A0_2668;
/// `STR r1, [r2]`.
const STR_R1_R2: u32 = 0xE582_1000;
/// `B .`.
const B_SELF: u32 = 0xEAFF_FFFE;

/// Published FNV-1a 64 constants, applied here by a reference loop.
fn reference_fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A ROM whose ARM9 increments the word at `COUNTER_ADDR` forever.
fn counter_rom() -> Vec<u8> {
    let mut image = Image::valid();
    image.arm9_code = words(&[
        MOV_R2_RAM, ADD_R2_800, LDR_R3_R2, ADD_R3_1, STR_R3_R2, B_TO_LDR,
    ]);
    image.build()
}

/// A ROM whose ARM9 enables VRAM bank A (MST 0) and stores 0x80 at the window start.
fn vram_rom() -> Vec<u8> {
    let mut image = Image::valid();
    image.arm9_code = words(&[
        MOV_R0_IO,
        ADD_R0_240,
        MOV_R1_80,
        STRB_R1_R0,
        MOV_R2_LCDC,
        STR_R1_R2,
        B_SELF,
    ]);
    image.build()
}

/// A ROM that differs from `counter_rom` only in one code byte.
fn other_rom() -> Vec<u8> {
    let mut image = Image::valid();
    image.arm9_code = words(&[MOV_R2_RAM, ADD_R2_800, B_SELF]);
    image.build()
}

/// A machine that booted `rom` and ran `frames` frames.
fn booted(rom: &[u8], frames: u32) -> Machine {
    let mut machine = Machine::new();
    machine.load_rom(rom.to_vec()).expect("synthetic image");
    run_frames(&mut machine, frames);
    machine
}

/// Runs `frames` frames.
fn run_frames(machine: &mut Machine, frames: u32) {
    (0..frames).for_each(|_| machine.run_frame(crate::Input::new()));
}

/// `bytes` with `patch` written at `at`, growing the buffer if it is too short, so a stub that
/// returned nothing fails on the expected error rather than on an index panic.
fn patched(bytes: &[u8], at: usize, patch: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    if out.len() < at + patch.len() {
        out.resize(at + patch.len(), 0);
    }
    out[at..at + patch.len()].copy_from_slice(patch);
    out
}

/// The cut points whose truncated state is not refused as `Corrupt`.
fn cuts_not_refused_as_corrupt(rom: &[u8], bytes: &[u8], cuts: &[usize]) -> Vec<usize> {
    cuts.iter()
        .copied()
        .filter(|&cut| {
            let mut target = booted(rom, 0);
            let head = &bytes[..cut.min(bytes.len())];
            target.load_state(head) != Err(SavestateError::Corrupt)
        })
        .collect()
}

/// The extra-byte tails whose appended state is not refused as `Corrupt`.
fn tails_not_refused_as_corrupt(rom: &[u8], bytes: &[u8], tails: &[&[u8]]) -> Vec<usize> {
    tails
        .iter()
        .enumerate()
        .filter(|(_, tail)| {
            let mut target = booted(rom, 0);
            let extended = [bytes, tail].concat();
            target.load_state(&extended) != Err(SavestateError::Corrupt)
        })
        .map(|(i, _)| i)
        .collect()
}

// ------------------------------------------------------------------- container layout

#[test]
fn given_a_machine_with_a_rom_when_saved_then_the_header_holds_magic_version_and_fingerprint() {
    let rom = counter_rom();
    let bytes = booted(&rom, 1).save_state();
    let header = bytes[..HEADER_LEN.min(bytes.len())].to_vec();
    let expected = [
        b"NINGESTA".as_slice(),
        &FORMAT_VERSION.to_le_bytes(),
        &(rom.len() as u64).to_le_bytes(),
        &reference_fnv1a64(&rom).to_le_bytes(),
    ]
    .concat();
    assert_eq!(header, expected);
}

#[test]
fn given_a_machine_with_a_rom_when_saved_then_a_body_follows_the_header() {
    let bytes = booted(&counter_rom(), 1).save_state();
    assert!(bytes.len() > HEADER_LEN);
}

#[test]
fn given_a_machine_without_a_rom_when_saved_then_the_fingerprint_is_the_empty_rom_one() {
    let bytes = Machine::new().save_state();
    let fingerprint = bytes[12..HEADER_LEN.min(bytes.len()).max(12)].to_vec();
    let expected = [0u64.to_le_bytes(), reference_fnv1a64(&[]).to_le_bytes()].concat();
    assert_eq!(fingerprint, expected);
}

// ------------------------------------------------------------------- refusals

#[test]
fn given_a_state_with_a_wrong_magic_when_loaded_then_it_is_refused_as_bad_magic() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 0, b"XINGESTA");
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(result, Err(SavestateError::BadMagic));
}

#[test]
fn given_a_state_with_another_format_version_when_loaded_then_it_is_refused_with_both_versions() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &10u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 10,
            expected: FORMAT_VERSION
        })
    );
}

#[test]
fn given_a_version_41_state_from_before_the_microphone_when_loaded_then_it_is_refused() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &41u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 41,
            expected: FORMAT_VERSION
        })
    );
}

#[test]
fn given_a_version_40_state_from_before_the_3d_stub_when_loaded_then_it_is_refused() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &40u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 40,
            expected: FORMAT_VERSION
        })
    );
}

#[test]
fn given_a_version_39_state_from_before_the_sound_registers_when_loaded_then_it_is_refused() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &39u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 39,
            expected: FORMAT_VERSION
        })
    );
}

#[test]
fn given_a_version_22_state_from_before_oam_when_loaded_then_it_is_refused_with_both_versions() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &22u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 22,
            expected: FORMAT_VERSION
        })
    );
}

#[test]
fn given_a_version_mismatch_when_displayed_then_the_message_names_both_versions() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &10u32.to_le_bytes());
    let message = booted(&rom, 0)
        .load_state(&bytes)
        .expect_err("version 10 is not the current version")
        .to_string();
    assert!(
        message.contains("version 10") && message.contains(&format!("version {FORMAT_VERSION}"))
    );
}

#[test]
fn given_a_state_cut_at_several_points_when_loaded_then_every_cut_is_refused_as_corrupt() {
    let rom = counter_rom();
    let bytes = booted(&rom, 1).save_state();
    // Empty, inside the magic, inside the version, inside the fingerprint, header only, one
    // byte into the body, mid-body, and one byte short.
    let cuts = [
        0,
        4,
        10,
        20,
        HEADER_LEN,
        HEADER_LEN + 1,
        bytes.len() / 2 + 14,
        bytes.len().saturating_sub(1),
    ];
    assert_eq!(
        cuts_not_refused_as_corrupt(&rom, &bytes, &cuts),
        Vec::<usize>::new()
    );
}

#[test]
fn given_a_state_followed_by_extra_bytes_when_loaded_then_every_tail_is_refused_as_corrupt() {
    let rom = counter_rom();
    let bytes = booted(&rom, 1).save_state();
    let tails: [&[u8]; 3] = [&[0], &[0xFF, 0xFF], &[7; 64]];
    assert_eq!(
        tails_not_refused_as_corrupt(&rom, &bytes, &tails),
        Vec::<usize>::new()
    );
}

#[test]
fn given_a_state_from_another_rom_when_loaded_then_it_is_refused_as_rom_mismatch() {
    let bytes = booted(&counter_rom(), 1).save_state();
    let result = booted(&other_rom(), 0).load_state(&bytes);
    assert_eq!(result, Err(SavestateError::RomMismatch));
}

#[test]
fn given_a_state_from_a_longer_rom_when_loaded_then_it_is_refused_as_rom_mismatch() {
    let mut image = Image::valid();
    image.len = Some(0x8000 + 0x80 + 0x1000);
    let longer = image.build();
    let bytes = booted(&longer, 0).save_state();
    let shorter = Image::valid().build();
    let result = booted(&shorter, 0).load_state(&bytes);
    assert_eq!(result, Err(SavestateError::RomMismatch));
}

#[test]
fn given_a_state_taken_with_a_rom_when_loaded_onto_a_machine_without_one_then_it_is_rom_mismatch() {
    let bytes = booted(&counter_rom(), 1).save_state();
    let result = Machine::new().load_state(&bytes);
    assert_eq!(result, Err(SavestateError::RomMismatch));
}

#[test]
fn given_a_state_taken_without_a_rom_when_loaded_onto_a_machine_with_one_then_it_is_rom_mismatch() {
    let bytes = Machine::new().save_state();
    let result = booted(&counter_rom(), 0).load_state(&bytes);
    assert_eq!(result, Err(SavestateError::RomMismatch));
}

// ------------------------------------------------------------------- failed load leaves no trace

#[test]
fn given_a_bad_magic_when_loaded_then_the_target_machine_is_unchanged() {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 2).save_state(), 0, b"XINGESTA");
    let mut target = booted(&rom, 1);
    let before = target.clone();
    let result = target.load_state(&bytes);
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::BadMagic), true)
    );
}

#[test]
fn given_a_rom_mismatch_when_loaded_then_the_target_machine_is_unchanged() {
    let bytes = booted(&counter_rom(), 2).save_state();
    let mut target = booted(&other_rom(), 1);
    let before = target.clone();
    let result = target.load_state(&bytes);
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::RomMismatch), true)
    );
}

#[test]
fn given_a_truncated_body_when_loaded_then_the_target_machine_is_unchanged() {
    let rom = counter_rom();
    let bytes = booted(&rom, 2).save_state();
    let cut =
        &bytes[..(HEADER_LEN + (bytes.len() - HEADER_LEN.min(bytes.len())) / 2).min(bytes.len())];
    let mut target = booted(&rom, 1);
    let before = target.clone();
    let result = target.load_state(cut);
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_whole_state_with_trailing_bytes_when_loaded_then_the_target_machine_is_unchanged() {
    let rom = counter_rom();
    let bytes = [booted(&rom, 2).save_state(), vec![0xAA, 0xBB]].concat();
    let mut target = booted(&rom, 1);
    let before = target.clone();
    let result = target.load_state(&bytes);
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_garbage_after_a_valid_header_when_loaded_then_it_is_refused_as_corrupt_without_panic() {
    let rom = counter_rom();
    let header = booted(&rom, 0).save_state();
    let bytes = [&header[..HEADER_LEN.min(header.len())], &[0xFF; 300][..]].concat();
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(result, Err(SavestateError::Corrupt));
}

// ------------------------------------------------------------------- round trips

#[test]
fn given_a_saved_machine_when_loaded_and_saved_again_then_the_bytes_are_identical() {
    let rom = counter_rom();
    let first = booted(&rom, 2).save_state();
    let mut target = booted(&rom, 0);
    let result = target.load_state(&first);
    let second = target.save_state();
    assert_eq!(
        (result, second == first, first.is_empty()),
        (Ok(()), true, false)
    );
}

#[test]
fn given_a_machine_running_the_counter_program_when_a_frame_runs_then_the_counter_is_non_zero() {
    // Guards the round-trip test below against a vacuous program: the ARM9 loop
    // LDR / ADD #1 / STR must have incremented the word at least once.
    let machine = booted(&counter_rom(), 1);
    assert_ne!(machine.inspect().arm9_peek32(COUNTER_ADDR), 0);
}

#[test]
fn given_a_state_saved_after_2_frames_when_loaded_and_run_2_more_then_it_equals_a_4_frame_run() {
    let rom = counter_rom();
    let saved_at_2 = booted(&rom, 2);
    let counter_at_2 = saved_at_2.inspect().arm9_peek32(COUNTER_ADDR);
    let bytes = saved_at_2.save_state();

    let mut resumed = booted(&rom, 0);
    let result = resumed.load_state(&bytes);
    run_frames(&mut resumed, 2);

    let straight = booted(&rom, 4);
    assert_eq!(
        (
            result,
            resumed.save_state() == straight.save_state(),
            resumed.frame(Screen::Top) == straight.frame(Screen::Top),
            resumed.frame(Screen::Bottom) == straight.frame(Screen::Bottom),
            resumed.frame_count(),
            resumed.inspect().arm9_peek32(COUNTER_ADDR) > counter_at_2,
        ),
        (Ok(()), true, true, true, 4, true)
    );
}

#[test]
fn given_a_machine_with_drawn_frames_when_state_is_loaded_then_both_screens_equal_the_saved_ones() {
    let rom = counter_rom();
    let saver = booted(&rom, 1);
    let mut target = booted(&rom, 0);
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (
            result,
            target.frame(Screen::Top) == saver.frame(Screen::Top),
            target.frame(Screen::Bottom) == saver.frame(Screen::Bottom),
            target.frame(Screen::Top).len(),
            target.frame(Screen::Top).iter().all(|&p| p == 0)
        ),
        (Ok(()), true, true, 49_152, false)
    );
}

#[test]
fn given_a_state_with_a_short_3d_picture_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.frame3d.pop();
    let mut target = booted(&rom, 0);
    let before = target.clone();
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_a_3d_pixel_of_alpha_32_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.frame3d[7].alpha = 32;
    let mut target = booted(&rom, 0);
    let before = target.clone();
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_a_short_frame_buffer_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.work_top.pop();
    let mut target = booted(&rom, 0);
    let before = target.clone();
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_frames_run_when_loaded_onto_a_fresh_machine_then_frame_count_matches() {
    let rom = counter_rom();
    let bytes = booted(&rom, 3).save_state();
    let mut target = booted(&rom, 0);
    let result = target.load_state(&bytes);
    assert_eq!((result, target.frame_count()), (Ok(()), 3));
}

#[test]
fn given_a_machine_without_a_rom_when_saved_and_loaded_then_it_equals_the_original() {
    let mut original = Machine::new();
    run_frames(&mut original, 3);
    let mut target = Machine::new();
    let result = target.load_state(&original.save_state());
    assert_eq!((result, target == original), (Ok(()), true));
}

#[test]
fn given_a_booted_machine_whose_arm7_has_run_when_saved_and_loaded_then_its_access_timing_equals_the_originals()
 {
    // The machine keeps only what lasts past an ARM7 instruction, which is what is saved: nothing
    // unsaved is left in it to differ after a load (`memory-timing.md`, "ARM7").
    let rom = counter_rom();
    let original = booted(&rom, 2);
    let mut target = booted(&rom, 0);
    let result = target.load_state(&original.save_state());
    assert_eq!((result, target.arm7_timing), (Ok(()), original.arm7_timing));
}

// ------------------------------------------------------------------- derived state is rebuilt

#[test]
fn given_a_loaded_state_when_main_ram_is_peeked_then_it_matches_the_saved_machine() {
    let rom = counter_rom();
    let saved = booted(&rom, 1);
    let mut target = booted(&rom, 0);
    let result = target.load_state(&saved.save_state());
    let peeks = |m: &Machine| {
        [
            m.inspect().arm9_peek32(0x0200_0000),
            m.inspect().arm9_peek32(COUNTER_ADDR),
        ]
    };
    assert_eq!(
        (result, peeks(&target), peeks(&saved)),
        (Ok(()), peeks(&saved), peeks(&saved))
    );
}

#[test]
fn given_a_state_with_vram_a_mapped_when_loaded_onto_an_unmapped_machine_then_the_window_reads_it()
{
    let rom = vram_rom();
    let saved = booted(&rom, 1);
    let mut target = booted(&rom, 0);
    let before = target.inspect().arm9_peek32(LCDC_A);
    let result = target.load_state(&saved.save_state());
    assert_eq!(
        (
            result,
            before,
            target.inspect().arm9_peek32(LCDC_A),
            target.inspect().vram_a()
        ),
        (
            Ok(()),
            0,
            0x80,
            VramBankState {
                enabled: true,
                mst: 0,
                offset: 0,
                mapping: VramMapping::Lcdc
            }
        )
    );
}

#[test]
fn given_a_state_with_vram_a_unmapped_when_loaded_onto_a_mapped_machine_then_the_window_reads_zero()
{
    let rom = vram_rom();
    let bytes = booted(&rom, 0).save_state();
    let mut target = booted(&rom, 1);
    let before = target.inspect().arm9_peek32(LCDC_A);
    let result = target.load_state(&bytes);
    assert_eq!(
        (
            result,
            before,
            target.inspect().arm9_peek32(LCDC_A),
            target.inspect().vram_a().enabled
        ),
        (Ok(()), 0x80, 0, false)
    );
}

// ------------------------------------------------------------------------------------ input

/// A different input for each of the frames a run takes: the log a replay is built from.
fn input_for(frame: u32) -> Input {
    Input {
        buttons: Buttons::from_bits_truncate(0x0111_u16.rotate_left(frame)),
        touch: None,
        hinge_closed: frame % 2 == 1,
        mic: frame % 3 == 1,
        wall_time: frame * 3_600,
    }
}

/// `machine` after one frame per `frames`, each run with its own input.
fn run_with_inputs(machine: &mut Machine, frames: std::ops::Range<u32>) {
    frames.for_each(|frame| {
        machine.run_frame(input_for(frame));
    });
}

#[test]
fn given_the_same_rom_and_input_log_when_run_twice_then_the_savestate_bytes_are_identical() {
    let (mut first, mut second) = (booted(&counter_rom(), 0), booted(&counter_rom(), 0));
    run_with_inputs(&mut first, 0..4);
    run_with_inputs(&mut second, 0..4);
    assert_eq!(first.save_state(), second.save_state());
}

#[test]
fn given_different_input_logs_when_run_then_the_savestate_bytes_differ() {
    let (mut first, mut second) = (booted(&counter_rom(), 0), booted(&counter_rom(), 0));
    run_with_inputs(&mut first, 0..4);
    run_with_inputs(&mut second, 1..5);
    assert_ne!(first.save_state(), second.save_state());
}

#[test]
fn given_a_state_saved_with_input_when_loaded_and_continued_then_it_equals_an_uninterrupted_run() {
    let mut straight = booted(&counter_rom(), 0);
    run_with_inputs(&mut straight, 0..4);
    let mut first_half = booted(&counter_rom(), 0);
    run_with_inputs(&mut first_half, 0..2);
    let bytes = first_half.save_state();
    let mut resumed = booted(&counter_rom(), 0);
    resumed
        .load_state(&bytes)
        .expect("a state this build saved");
    run_with_inputs(&mut resumed, 2..4);
    assert_eq!(resumed.save_state(), straight.save_state());
}

#[test]
fn given_a_state_saved_after_a_frame_with_a_held_key_when_loaded_then_the_latched_input_is_kept() {
    let held = Input::new().with_buttons(Buttons::A | Buttons::START);
    let mut saver = booted(&counter_rom(), 0);
    saver.run_frame(held);
    let mut target = booted(&counter_rom(), 0);
    target
        .load_state(&saver.save_state())
        .expect("a state this build saved");
    assert_eq!(target.inspect().input(), held);
}

// ------------------------------------------------------------------------------ FNV-1a vectors

#[test]
fn given_the_empty_input_when_hashed_with_fnv1a64_then_it_is_the_offset_basis() {
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
}

#[test]
fn given_the_input_a_when_hashed_with_fnv1a64_then_it_matches_the_published_vector() {
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
}

#[test]
fn given_the_input_foobar_when_hashed_with_fnv1a64_then_it_matches_the_published_vector() {
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

// ------------------------------------------------------------------------- the SPI bus (#39)

/// SPICNT, SPIDATA and the bits the tests set (`docs/hw/spi.md`).
const SPICNT_ADDR: u32 = 0x0400_01C0;
const SPIDATA_ADDR: u32 = 0x0400_01C2;
/// Enabled, firmware selected, hold, IRQ, at baud 3 so the byte is long on the wire.
const SPI_ON: u16 = 0x8000 | 0x4000 | 0x0800 | 0x0100 | 0x0003;
const RDID: u8 = 0x9F;
const IF_SPI: u32 = 1 << 23;

/// A machine that booted the counter program, ran a frame, and whose ARM7 then writes the first
/// byte of RDID and has IE for the SPI interrupt set, so the unit is on the wire when it returns.
fn with_a_byte_in_flight() -> Machine {
    let mut machine = booted(&counter_rom(), 1);
    let now = machine.arm7_clock;
    {
        let mut bus = machine.bus7(now);
        bus.write32(0x0400_0210, IF_SPI);
        bus.write16(SPICNT_ADDR, SPI_ON);
        bus.write8(SPIDATA_ADDR, RDID);
    }
    machine
}

/// Sends each session to the firmware through the ARM7's bus, hold on for every byte but the last.
/// A frame runs after each byte, so the next finds the bus idle and the ARM7 where a CPU would be.
fn write_firmware(machine: &mut Machine, sessions: &[&[u8]]) {
    let units = sessions.iter().flat_map(|bytes| {
        let last = bytes.len() - 1;
        bytes
            .iter()
            .enumerate()
            .map(move |(i, &byte)| (byte, [0x0800u16, 0][usize::from(i == last)]))
    });
    units.for_each(|(byte, hold)| {
        let now = machine.arm7_clock;
        let mut bus = machine.bus7(now);
        bus.write16(SPICNT_ADDR, 0x8100 | hold);
        bus.write8(SPIDATA_ADDR, byte);
        run_frames(machine, 1);
    });
}

#[test]
fn given_a_byte_in_flight_when_saved_loaded_and_continued_then_it_equals_an_uninterrupted_run() {
    let rom = counter_rom();
    let bytes = with_a_byte_in_flight().save_state();
    let mut resumed = booted(&rom, 0);
    let result = resumed.load_state(&bytes);
    run_frames(&mut resumed, 1);

    let mut straight = with_a_byte_in_flight();
    run_frames(&mut straight, 1);
    assert_eq!(
        (result, resumed.save_state() == straight.save_state()),
        (Ok(()), true)
    );
}

#[test]
fn given_a_byte_in_flight_when_the_frame_runs_then_the_interrupt_is_raised_on_the_arm7_only() {
    let mut machine = with_a_byte_in_flight();
    let before = machine.inspect().irq7().if_() & IF_SPI;
    run_frames(&mut machine, 1);
    let view = machine.inspect();
    assert_eq!(
        (
            before,
            view.irq7().if_() & IF_SPI,
            view.irq9().if_() & IF_SPI
        ),
        (0, IF_SPI, 0)
    );
}

#[test]
fn given_a_byte_in_flight_when_loaded_then_the_firmware_session_and_the_busy_time_are_kept() {
    let saved = with_a_byte_in_flight();
    let mut loaded = booted(&counter_rom(), 0);
    let result = loaded.load_state(&saved.save_state());
    let (a, b) = (saved.inspect(), loaded.inspect());
    assert_eq!(
        (
            result,
            b.spi().firmware().command(),
            b.spi().done_at() == a.spi().done_at(),
            b.spi().spicnt() == a.spi().spicnt(),
        ),
        (Ok(()), Some(RDID), true, true)
    );
}

#[test]
fn given_a_byte_written_to_the_firmware_when_saved_and_loaded_then_the_image_keeps_it() {
    let mut machine = booted(&counter_rom(), 1);
    // WREN, then a page program of one byte at 10000h.
    write_firmware(&mut machine, &[&[0x06], &[0x02, 0x01, 0x00, 0x00, 0xA5]]);
    let mut loaded = booted(&counter_rom(), 0);
    let result = loaded.load_state(&machine.save_state());
    assert_eq!(
        (result, loaded.inspect().spi().firmware().data()[0x1_0000]),
        (Ok(()), 0xA5)
    );
}

#[test]
fn given_the_same_rom_and_the_same_spi_traffic_when_run_twice_then_the_savestate_bytes_are_identical()
 {
    let run = || {
        let mut machine = with_a_byte_in_flight();
        run_frames(&mut machine, 2);
        machine.save_state()
    };
    assert_eq!(run(), run());
}

#[test]
fn given_a_state_whose_firmware_image_is_short_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let mut saver = booted(&counter_rom(), 1);
    let wrong_chip = SaveChip::blank(SaveType::Flash512K);
    saver
        .io
        .replace_spi_for_test(crate::io::spi::Spi::with_firmware_for_test(wrong_chip));
    let bytes = saver.save_state();
    let mut target = booted(&counter_rom(), 1);
    let before = target.save_state();
    let result = target.load_state(&bytes);
    assert_eq!(
        (result, target.save_state() == before),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_whose_clock_chip_is_in_a_session_that_cannot_exist_when_loaded_then_it_is_corrupt()
{
    let mut saver = booted(&counter_rom(), 1);
    let session = crate::rtc::Session::Command { byte: 0, bits: 9 };
    saver
        .io
        .replace_rtc_for_test(crate::io::rtc::Rtc::with_chip_for_test(
            crate::rtc::Chip::with_session_for_test(session),
        ));
    let bytes = saver.save_state();
    let mut target = booted(&counter_rom(), 1);
    let before = target.save_state();
    let result = target.load_state(&bytes);
    assert_eq!(
        (result, target.save_state() == before),
        (Err(SavestateError::Corrupt), true)
    );
}

// ------------------------------------------------------------------------------- pinned layout

#[test]
fn given_a_power_on_machine_when_saved_then_len_and_hash_match_the_pinned_layout() {
    let bytes = Machine::new().save_state();
    assert_eq!(
        (bytes.len(), fnv1a64(&bytes)),
        (PINNED_LEN, PINNED_HASH),
        "the savestate layout changed. If the change is intended, bump FORMAT_VERSION in \
         savestate.rs and update PINNED_LEN and PINNED_HASH here; if not, the saved state \
         changed by accident"
    );
}

#[test]
fn given_a_booted_machine_after_two_frames_when_saved_then_len_and_hash_match_the_pinned_layout() {
    let bytes = booted(&counter_rom(), 2).save_state();
    assert_eq!(
        (bytes.len(), fnv1a64(&bytes)),
        (PINNED_BOOTED_LEN, PINNED_BOOTED_HASH),
        "the savestate layout changed (header, registers or RAM). If the change is intended, \
         bump FORMAT_VERSION in savestate.rs and update the pinned values here; if not, the \
         saved state changed by accident"
    );
}

#[test]
fn given_a_state_whose_register_bank_disagrees_with_its_cpsr_mode_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.arm9.regs_mut().break_bank_for_test();
    let mut target = booted(&rom, 0);
    let before = target.clone();
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (result, target == before),
        (Err(SavestateError::Corrupt), true)
    );
}

// ------------------------------------------------- the scheduler and the ARM7 (#21)

/// The format version that adds the ARM7, its clock and the scheduler (`scheduler.md`).
#[test]
fn given_a_state_saved_by_version_2_when_loaded_then_it_is_refused_and_the_current_version_is_expected()
 {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &2u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 2,
            expected: FORMAT_VERSION
        })
    );
}

/// The format version that adds WRAMCNT and the 32 KiB of shared WRAM (`wramcnt.md`).
#[test]
fn given_a_state_saved_by_version_3_when_loaded_then_it_is_refused_and_the_current_version_is_expected()
 {
    let rom = counter_rom();
    let bytes = patched(&booted(&rom, 0).save_state(), 8, &3u32.to_le_bytes());
    let result = booted(&rom, 0).load_state(&bytes);
    assert_eq!(
        result,
        Err(SavestateError::VersionMismatch {
            found: 3,
            expected: FORMAT_VERSION
        })
    );
}

#[test]
fn given_a_saved_state_when_its_version_field_is_read_then_it_is_the_current_format_version() {
    let bytes = booted(&counter_rom(), 0).save_state();
    assert_eq!(bytes[8..12], FORMAT_VERSION.to_le_bytes());
}

/// Steps the ARM9 `count` times.
fn step_arm9_times(machine: &mut Machine, count: u32) {
    (0..count).for_each(|_| machine.step_arm9());
}

/// Loads `saver`'s state onto a fresh machine with the same ROM; returns the result and whether
/// the target was left exactly as it was.
fn load_onto_fresh(rom: &[u8], saver: &Machine) -> (Result<(), SavestateError>, bool) {
    let mut target = booted(rom, 0);
    let before = target.clone();
    let result = target.load_state(&saver.save_state());
    (result, target == before)
}

#[test]
fn given_a_state_whose_arm7_register_bank_disagrees_with_its_cpsr_mode_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.arm7.regs_mut().break_bank_for_test();
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_whose_arm7_clock_is_1024_cycles_ahead_of_now_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    // More than any ARM7 instruction takes (`scheduler.md`, "Savestate checks").
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.arm7_clock = saver.scheduler.now + 1024;
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_whose_arm7_clock_is_one_cycle_ahead_of_now_when_loaded_then_it_is_accepted() {
    // One ARM7 instruction that starts before `now` may end one master cycle past it.
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.arm7_clock = saver.scheduler.now + 1;
    assert_eq!(load_onto_fresh(&rom, &saver).0, Ok(()));
}

#[test]
fn given_a_state_whose_arm7_clock_is_128_cycles_ahead_of_now_when_loaded_then_it_is_accepted() {
    // The longest ARM7 instruction, a load of 16 registers in main RAM, takes 128 master cycles.
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.arm7_clock = saver.scheduler.now + 128;
    assert_eq!(load_onto_fresh(&rom, &saver).0, Ok(()));
}

#[test]
fn given_a_machine_stopped_mid_frame_when_saved_and_loaded_then_the_clocks_and_queue_come_back() {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    step_arm9_times(&mut saver, 1001);
    let mut target = booted(&rom, 0);
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (
            result,
            target.inspect().scheduler().now(),
            target.inspect().arm7_clock(),
            target.inspect().scheduler().pending()
        ),
        (
            Ok(()),
            saver.inspect().scheduler().now(),
            saver.inspect().arm7_clock(),
            saver.inspect().scheduler().pending()
        )
    );
}

/// A booted machine whose queue holds an HBlank start at `now` and line starts at `events`
/// (times), at clock `now`.
fn with_queue(rom: &[u8], now: u64, events: &[u64]) -> Machine {
    let mut machine = booted(rom, 1);
    machine.scheduler.pop_due(u64::MAX);
    machine.scheduler.now = now;
    machine.arm7_clock = now;
    machine
        .scheduler
        .schedule(now, crate::scheduler::EventKind::Line(LineEvent::HBlank));
    events.iter().for_each(|&time| {
        machine
            .scheduler
            .schedule(time, crate::scheduler::EventKind::Line(LineEvent::Start))
    });
    machine
}

#[test]
fn given_a_state_whose_clock_is_near_u64_max_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    // The next line start would saturate at u64::MAX and stay due forever.
    let rom = counter_rom();
    let now = u64::MAX - 10;
    let saver = with_queue(&rom, now, &[u64::MAX - 5]);
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_booted_state_whose_arm7_lags_the_clock_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    // A booted machine is always settled: the ARM7 is at or just past `now`.
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.arm7_clock = 0;
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_the_latest_state_the_old_margin_allowed_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    // now = MAX - 2F with the line start at MAX - F passed the first margin check; the line
    // after it saturates at u64::MAX and stays due.
    let rom = counter_rom();
    let frame = crate::scheduler::FRAME_CYCLES;
    let now = u64::MAX - 2 * frame;
    let saver = with_queue(&rom, now, &[u64::MAX - frame]);
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_a_clock_just_above_the_time_limit_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let now = crate::scheduler::MAX_TIME + 1;
    let saver = with_queue(&rom, now, &[now + 10]);
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

// ------------------------------------------------------ shared WRAM and WRAMCNT (#22)

/// Where shared WRAM starts in both CPUs' windows (`wramcnt.md`, "Behavior").
const SHARED: u32 = 0x0300_0000;
/// WRAMCNT (`wramcnt.md`, "Registers").
const WRAMCNT_ADDR: u32 = 0x0400_0247;
/// A machine whose WRAMCNT is `mode` and whose shared WRAM holds a word at the start of each
/// 16 KiB half. A booted machine is in mode 3 (direct boot, `wramcnt.md`), so the mode is first
/// set to 0 (the whole 32 KiB is the ARM9's) for the writes, then to `mode`.
fn with_wram(mode: u8) -> Machine {
    let mut machine = booted(&counter_rom(), 0);
    machine.bus9().write8(WRAMCNT_ADDR, 0);
    machine.bus9().write32(SHARED, 0xA1A1_A1A1);
    machine.bus9().write32(SHARED + 0x4000, 0xB2B2_B2B2);
    machine.bus9().write8(WRAMCNT_ADDR, mode);
    machine
}

/// What each CPU reads at the start of the window and of the second half.
fn wram_reads(machine: &Machine) -> [u32; 4] {
    [
        machine.inspect().arm9_peek32(SHARED),
        machine.inspect().arm9_peek32(SHARED + 0x4000),
        machine.inspect().arm7_peek32(0, SHARED),
        machine.inspect().arm7_peek32(0, SHARED + 0x4000),
    ]
}

#[test]
fn given_a_state_with_wramcnt_1_when_loaded_onto_a_mode_3_machine_then_the_mode_and_both_views_come_back()
 {
    let saved = with_wram(1);
    let mut target = with_wram(3);
    let before = (
        target.memory.region(SHARED),
        target.memory.region7(SHARED + 0x4000),
    );
    let result = target.load_state(&saved.save_state());
    // Mode 1: the ARM9 owns the second half (offset 0x4000 of the 32 KiB, 0xB2B2_B2B2) and the
    // ARM7 the first (0xA1A1_A1A1); each half repeats every 16 KiB through the window.
    assert_eq!(
        (result, before, wram_reads(&target)),
        (
            Ok(()),
            (Region::Unmapped, Region::SharedWram),
            [0xB2B2_B2B2, 0xB2B2_B2B2, 0xA1A1_A1A1, 0xA1A1_A1A1]
        )
    );
}

#[test]
fn given_a_state_with_wramcnt_1_when_loaded_then_both_page_tables_are_rebuilt() {
    let saved = with_wram(1);
    let mut target = booted(&counter_rom(), 0);
    let before = (target.memory.region(SHARED), target.memory.wramcnt().mode);
    let result = target.load_state(&saved.save_state());
    // Direct boot leaves mode 3: the ARM7 sees all of the shared WRAM at 0300_0000 and the ARM9
    // none of it; mode 1 splits it, giving the ARM9 the second half.
    assert_eq!(
        (
            result,
            before,
            target.memory.region(SHARED),
            target.memory.region7(SHARED),
            target.memory.region7(0x0380_0000),
            target.memory.wramcnt().mode,
            // Mode 1 gives the ARM7 the first half, which repeats every 16 KiB; mode 3 would
            // show the second half here (0xB2B2_B2B2).
            target.inspect().arm7_peek32(0, SHARED + 0x4000)
        ),
        (
            Ok(()),
            (Region::Unmapped, 3),
            Region::SharedWram,
            Region::SharedWram,
            Region::Wram7,
            1,
            0xA1A1_A1A1
        )
    );
}

#[test]
fn given_a_state_with_wramcnt_3_when_loaded_onto_a_mode_0_machine_then_the_arm9_window_is_empty() {
    let saved = with_wram(3);
    let mut target = with_wram(0);
    let before = target.memory.region(SHARED);
    let result = target.load_state(&saved.save_state());
    assert_eq!(
        (
            result,
            before,
            target.memory.region(SHARED),
            wram_reads(&target)
        ),
        (
            Ok(()),
            Region::SharedWram,
            Region::Unmapped,
            [0, 0, 0xA1A1_A1A1, 0xB2B2_B2B2]
        )
    );
}

#[test]
fn given_a_state_with_shared_wram_filled_when_saved_loaded_and_saved_again_then_the_bytes_match() {
    let saved = with_wram(2).save_state();
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&saved);
    assert_eq!((result, target.save_state() == saved), (Ok(()), true));
}

// ------------------------------------------------------------------- interrupt controllers
//
// Expected values come from `docs/hw/interrupts.md`: IE keeps only the CPU's valid bits
// (ARM9 `003F_3F7Fh`, ARM7 `01DF_3FFFh`), IF latches only valid bits, IME keeps bit 0.

const IRQ_IME: u32 = 0x0400_0208;
const IRQ_IE: u32 = 0x0400_0210;

/// A booted counter machine, `frames` frames in, with non-default IME, IE and IF on both CPUs:
/// ARM9 IME 1, IE all ones (kept as the ARM9 mask), IF bits 0 and 3; ARM7 IME 0, IE bit 7 and
/// bit 16, IF bit 7 and bit 24. The ARM9's I flag is set, so no IRQ is taken.
fn with_irq_state(frames: u32) -> Machine {
    let mut machine = booted(&counter_rom(), frames);
    machine.bus9().write32(IRQ_IME, 0xFFFF_FFFF);
    machine.bus9().write32(IRQ_IE, 0xFFFF_FFFF);
    machine.bus7(0).write32(IRQ_IE, 1 << 7 | 1 << 16);
    machine.io.request_irq(Requests {
        arm9: 0b1001,
        arm7: 0,
    });
    machine.io.request_irq(Requests {
        arm9: 0,
        arm7: 1 << 7 | 1 << 24,
    });
    machine
}

/// (ARM9 IME, IE, IF, ARM7 IME, IE, IF).
type IrqState = (bool, u32, u32, bool, u32, u32);

fn irq_state(machine: &Machine) -> IrqState {
    let (a9, a7) = (machine.inspect().irq9(), machine.inspect().irq7());
    (a9.ime(), a9.ie(), a9.if_(), a7.ime(), a7.ie(), a7.if_())
}

const IRQ_STATE: IrqState = (
    true,
    0x003F_3F7F,
    0b1001,
    false,
    1 << 7 | 1 << 16,
    1 << 7 | 1 << 24,
);

#[test]
fn given_non_default_interrupt_registers_when_set_up_then_both_controllers_hold_the_expected_values()
 {
    // Guards the round-trip tests below against a vacuous setup.
    assert_eq!(irq_state(&with_irq_state(1)), IRQ_STATE);
}

#[test]
fn given_non_default_interrupt_registers_when_saved_and_loaded_onto_a_fresh_machine_then_both_controllers_come_back()
 {
    let saved = with_irq_state(1);
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&saved.save_state());
    assert_eq!((result, irq_state(&target)), (Ok(()), IRQ_STATE));
}

#[test]
fn given_non_default_interrupt_registers_when_loaded_and_saved_again_then_the_bytes_are_identical()
{
    let first = with_irq_state(1).save_state();
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&first);
    assert_eq!(
        (result, target.save_state() == first, first.is_empty()),
        (Ok(()), true, false)
    );
}

#[test]
fn given_a_state_with_interrupt_registers_when_loaded_over_a_machine_with_others_then_the_loaded_ones_win()
 {
    let saved = with_irq_state(1);
    let mut target = booted(&counter_rom(), 0);
    target.io.request_irq(Requests {
        arm9: 1 << 16,
        arm7: 0,
    });
    target.io.request_irq(Requests {
        arm9: 0,
        arm7: 1 << 8,
    });
    let result = target.load_state(&saved.save_state());
    assert_eq!((result, irq_state(&target)), (Ok(()), IRQ_STATE));
}

#[test]
fn given_the_same_rom_and_interrupt_setup_when_run_twice_then_the_savestate_bytes_are_identical() {
    let mut first = with_irq_state(1);
    let mut second = with_irq_state(1);
    run_frames(&mut first, 2);
    run_frames(&mut second, 2);
    assert_eq!(
        (
            first.save_state() == second.save_state(),
            irq_state(&first),
            irq_state(&second)
        ),
        (true, IRQ_STATE, IRQ_STATE)
    );
}

#[test]
fn given_a_state_with_interrupt_registers_saved_mid_run_when_loaded_and_continued_then_it_equals_an_uninterrupted_run()
 {
    let bytes = with_irq_state(1).save_state();
    let mut resumed = booted(&counter_rom(), 0);
    let result = resumed.load_state(&bytes);
    run_frames(&mut resumed, 2);

    let mut straight = with_irq_state(1);
    run_frames(&mut straight, 2);
    assert_eq!(
        (
            result,
            resumed.save_state() == straight.save_state(),
            irq_state(&resumed)
        ),
        (Ok(()), true, IRQ_STATE)
    );
}

// ------------------------------------------------------------------ display timing (#104)

#[test]
fn given_a_state_with_vcount_263_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged() {
    // `docs/hw/display-timing.md`: there are 263 lines, 0-262.
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.io.timing_mut().set_vcount_for_test(263);
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_whose_vblank_flag_disagrees_with_vcount_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.io.timing_mut().set_vblank_for_test(true);
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_a_dispstat_bit_that_does_not_exist_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    // Bit 0 (the VBlank flag) is derived, never stored: only `FFB8h` can be written.
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.io.timing_mut().set_arm7_control_for_test(0x0001);
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

// ------------------------------------------------------------------------- IPC (#24)

const IPC_CNT: u32 = 0x0400_0184;
const IPC_SEND: u32 = 0x0400_0188;
const IPC_RECV: u32 = 0x0410_0000;

/// A booted counter machine, `frames` frames in, with both FIFOs enabled and the ARM9 having sent
/// three words (`ipc.md`, "Behavior"); the ARM7 has taken none, and has its receive IRQ on.
fn with_words_in_flight(frames: u32) -> Machine {
    let mut machine = booted(&counter_rom(), frames);
    machine.bus9().write16(IPC_CNT, 1 << 15);
    machine.bus7(0).write16(IPC_CNT, 1 << 15 | 1 << 10);
    [0x11, 0x2222, 0x33_3333]
        .into_iter()
        .for_each(|word| machine.bus9().write32(IPC_SEND, word));
    machine
}

/// The three words the ARM7 takes from `machine`, then the error flag of its IPCFIFOCNT.
fn arm7_takes_three(machine: &mut Machine) -> ([u32; 3], u16) {
    let words = std::array::from_fn(|_| machine.bus7(0).read32(IPC_RECV));
    (words, machine.inspect().arm7_peek16(0, IPC_CNT) & (1 << 14))
}

#[test]
fn given_words_in_flight_when_saved_and_loaded_onto_a_fresh_machine_then_the_arm7_receives_them_in_order()
 {
    let saved = with_words_in_flight(1);
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&saved.save_state());
    assert_eq!(
        (result, arm7_takes_three(&mut target)),
        (Ok(()), ([0x11, 0x2222, 0x33_3333], 0))
    );
}

#[test]
fn given_words_in_flight_when_loaded_and_saved_again_then_the_bytes_are_identical() {
    let first = with_words_in_flight(1).save_state();
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&first);
    assert_eq!((result, target.save_state() == first), (Ok(()), true));
}

#[test]
fn given_words_in_flight_when_saved_mid_run_and_continued_then_it_equals_an_uninterrupted_run() {
    let bytes = with_words_in_flight(1).save_state();
    let mut resumed = booted(&counter_rom(), 0);
    let result = resumed.load_state(&bytes);
    run_frames(&mut resumed, 2);
    let mut straight = with_words_in_flight(1);
    run_frames(&mut straight, 2);
    assert_eq!(
        (result, resumed.save_state() == straight.save_state()),
        (Ok(()), true)
    );
}

#[test]
fn given_the_same_rom_and_ipc_traffic_when_run_twice_then_the_savestate_bytes_are_identical() {
    let mut first = with_words_in_flight(1);
    let mut second = with_words_in_flight(1);
    run_frames(&mut first, 2);
    run_frames(&mut second, 2);
    assert!(first.save_state() == second.save_state());
}

#[test]
fn given_words_in_flight_when_the_state_loads_over_a_machine_with_an_empty_fifo_then_the_loaded_words_win()
 {
    let saved = with_words_in_flight(1);
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&saved.save_state());
    assert_eq!(
        (
            result,
            target
                .inspect()
                .ipc()
                .send_words::<true>()
                .collect::<Vec<u32>>()
        ),
        (Ok(()), vec![0x11, 0x2222, 0x33_3333])
    );
}

/// Loads a state whose ARM9 IPC block is `ipc` onto a fresh machine; returns the result and
/// whether the target was left as it was.
fn load_with_ipc(ipc: crate::io::ipc::Ipc) -> (Result<(), SavestateError>, bool) {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.io.replace_ipc_for_test(ipc);
    load_onto_fresh(&rom, &saver)
}

#[test]
fn given_a_state_with_a_fifo_length_of_17_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    assert_eq!(
        load_with_ipc(crate::io::ipc::Ipc::with_corrupt_fifo_len(17)),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_a_fifo_head_of_16_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
{
    assert_eq!(
        load_with_ipc(crate::io::ipc::Ipc::with_corrupt_fifo_head(16)),
        (Err(SavestateError::Corrupt), true)
    );
}

#[test]
fn given_a_state_with_a_sync_output_above_15_when_loaded_then_it_is_corrupt_and_the_target_is_unchanged()
 {
    assert_eq!(
        load_with_ipc(crate::io::ipc::Ipc::with_corrupt_sync_out(0x10)),
        (Err(SavestateError::Corrupt), true)
    );
}

// ------------------------------------------------------------------------------------ DMA

/// ARM9 channel 0 copies one word to `0x0230_0000` as soon as it runs: `ENABLE | WORD | 1`.
const DMA_IMMEDIATE_WORD: u32 = (1 << 31) | (1 << 26) | 1;
const DMA0SAD: u32 = 0x0400_00B0;
const DMA0DAD: u32 = 0x0400_00B4;
const DMA0CNT: u32 = 0x0400_00B8;

fn dma_kind(arm9: bool, channel: u8) -> crate::scheduler::EventKind {
    crate::scheduler::EventKind::Slot {
        device: DeviceId::Dma,
        arm9,
        slot: channel,
    }
}

/// A booted machine one frame in, with an Immediate start queued on ARM9 channel 0.
fn with_pending_arm9_dma() -> Machine {
    let mut machine = booted(&counter_rom(), 1);
    machine.bus9().write32(DMA0SAD, 0x0220_0000);
    machine.bus9().write32(DMA0DAD, 0x0230_0000);
    machine.bus9().write32(DMA0CNT, DMA_IMMEDIATE_WORD);
    machine
}

/// The same on ARM7 channel 0, written at the ARM7's own clock.
fn with_pending_arm7_dma() -> Machine {
    let mut machine = booted(&counter_rom(), 1);
    let at = machine.inspect().arm7_clock();
    machine.bus7(at).write32(DMA0SAD, 0x0220_0000);
    machine.bus7(at).write32(DMA0DAD, 0x0230_0000);
    machine.bus7(at).write32(DMA0CNT, DMA_IMMEDIATE_WORD);
    machine
}

#[test]
fn given_a_state_with_a_pending_dma_channel_and_its_start_event_when_loaded_then_it_is_accepted() {
    let saver = with_pending_arm9_dma();
    assert_eq!(load_onto_fresh(&counter_rom(), &saver).0, Ok(()));
}

#[test]
fn given_a_state_with_a_pending_arm7_dma_channel_when_loaded_then_its_start_is_queued_as_in_the_saved_machine()
 {
    // The queue is rebuilt on load, not saved (`scheduler.md`, "Savestate checks"): the waiting
    // start comes back from the channel itself.
    let saver = with_pending_arm7_dma();
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&saver.save_state());
    assert_eq!(
        (result, target.inspect().scheduler().pending()),
        (Ok(()), saver.inspect().scheduler().pending())
    );
}

/// The part of a channel's saved encoding the tests below rebuild, field for field as `io/dma/mod.rs`
/// declares it: postcard is positional, so only the order and the types matter.
#[derive(serde::Serialize)]
struct ChannelBytes {
    source: u32,
    destination: u32,
    control: u32,
    source_now: u32,
    destination_now: u32,
    count_now: u32,
    pending: bool,
    due: u64,
    ends: u64,
    rearmed: bool,
    frame_wait: bool,
}

#[derive(serde::Serialize)]
struct DmaBytes {
    channels: [ChannelBytes; 4],
    fill: [u32; 4],
}

const fn idle_channel() -> ChannelBytes {
    ChannelBytes {
        source: 0,
        destination: 0,
        control: 0,
        source_now: 0,
        destination_now: 0,
        count_now: 0,
        pending: false,
        due: 0,
        ends: 0,
        rearmed: false,
        frame_wait: false,
    }
}

/// The saved bytes of `machine` with the one encoding of `real` inside them replaced by that of
/// `replacement`, or `None` when `real` does not occur exactly once.
fn bytes_with_replaced<T: serde::Serialize, U: serde::Serialize>(
    machine: &Machine,
    real: &T,
    replacement: &U,
) -> Option<Vec<u8>> {
    let needle = postcard::to_allocvec(real).expect("plain data encodes");
    let bytes = machine.save_state();
    let hits: Vec<usize> = bytes
        .windows(needle.len())
        .enumerate()
        .filter(|(_, window)| *window == needle.as_slice())
        .map(|(at, _)| at)
        .collect();
    let at = *hits.first().filter(|_| hits.len() == 1)?;
    let new = postcard::to_allocvec(replacement).expect("plain data encodes");
    Some([&bytes[..at], &new, &bytes[at + needle.len()..]].concat())
}

/// A booted machine whose two DMA sets differ from each other and from power-on, so each one's
/// encoding is found once: ARM9 channel 0 holds source `0x0220_0000`, ARM7 channel 0 `0x0230_0000`.
fn with_distinct_dma() -> Machine {
    let mut machine = booted(&counter_rom(), 1);
    machine.bus9().write32(DMA0SAD, 0x0220_0000);
    machine
        .bus7(machine.inspect().arm7_clock())
        .write32(DMA0SAD, 0x0230_0000);
    machine
}

/// The ARM9 encoding with channel 0's registers as given and everything else idle.
fn arm9_bytes(channel0: ChannelBytes) -> DmaBytes {
    DmaBytes {
        channels: [channel0, idle_channel(), idle_channel(), idle_channel()],
        fill: [0; 4],
    }
}

/// Loads `bytes` (a state from `with_distinct_dma`) onto a fresh machine.
fn load_bytes(bytes: Option<Vec<u8>>) -> Result<(), SavestateError> {
    booted(&counter_rom(), 0).load_state(&bytes.expect("the DMA block is found once"))
}

#[test]
fn given_a_state_whose_dma_block_is_replaced_by_an_equal_encoding_when_loaded_then_it_is_accepted()
{
    // Proves the splice finds and rebuilds the right bytes, so the refusals below are about the
    // one bit each of them breaks.
    let machine = with_distinct_dma();
    let same = arm9_bytes(ChannelBytes {
        source: 0x0220_0000,
        ..idle_channel()
    });
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma9(),
            &same
        )),
        Ok(())
    );
}

#[test]
fn given_a_state_with_an_arm9_dma_source_bit_that_does_not_exist_when_loaded_then_it_is_corrupt() {
    // The ARM9's addresses are 28 bits (`dma.md`, "Address masks"): bit 28 cannot be set.
    let machine = with_distinct_dma();
    let corrupt = arm9_bytes(ChannelBytes {
        source: 0x1220_0000,
        ..idle_channel()
    });
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma9(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

#[test]
fn given_a_state_with_an_arm9_dma_latched_count_above_the_field_when_loaded_then_it_is_corrupt() {
    // The ARM9's count is 21 bits, so the latched count is at most 200000h.
    let machine = with_distinct_dma();
    let corrupt = arm9_bytes(ChannelBytes {
        source: 0x0220_0000,
        count_now: 0x20_0001,
        ..idle_channel()
    });
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma9(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

/// The ARM7 encoding with channel 0's registers and the fill block as given.
fn arm7_bytes(channel0: ChannelBytes, fill: [u32; 4]) -> DmaBytes {
    DmaBytes {
        channels: [channel0, idle_channel(), idle_channel(), idle_channel()],
        fill,
    }
}

#[test]
fn given_a_state_with_an_arm7_dma_control_bit_that_does_not_exist_when_loaded_then_it_is_corrupt() {
    // The ARM7's start timing has two bits, from bit 28; bit 27 does not exist (`dma.md`,
    // "DMAnCNT control bits").
    let machine = with_distinct_dma();
    let corrupt = arm7_bytes(
        ChannelBytes {
            source: 0x0230_0000,
            control: 1 << 27,
            ..idle_channel()
        },
        [0; 4],
    );
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma7(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

#[test]
fn given_a_state_with_an_arm7_dma_fill_register_set_when_loaded_then_it_is_corrupt() {
    // The ARM7 has no fill registers (`dma.md`, "Registers").
    let machine = with_distinct_dma();
    let corrupt = arm7_bytes(
        ChannelBytes {
            source: 0x0230_0000,
            ..idle_channel()
        },
        [1, 0, 0, 0],
    );
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma7(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

#[test]
fn given_a_state_with_a_dma_channel_pending_but_disabled_when_loaded_then_it_is_corrupt() {
    // A waiting start needs enable, which is the busy flag (`dma.md`, "Enabling"). A start event
    // is queued, so only the channel itself is wrong.
    let mut machine = with_distinct_dma();
    let now = machine.scheduler.now();
    machine.scheduler.schedule(now, dma_kind(true, 0));
    let corrupt = arm9_bytes(ChannelBytes {
        source: 0x0220_0000,
        pending: true,
        ..idle_channel()
    });
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma9(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

// ------------------------------------------------------------------------------------- OAM (#31)

/// A booted machine whose OAM holds a halfword in each engine's half.
fn with_oam(frames: u32) -> Machine {
    let mut machine = booted(&counter_rom(), frames);
    machine.bus9().write16(0x0700_0006, 0x1234);
    machine.bus9().write16(0x0700_0400, 0xABCD);
    machine
}

fn oam_words(machine: &Machine) -> (u16, u16) {
    let oam = machine.memory.oam();
    (
        u16::from_le_bytes([oam[6], oam[7]]),
        u16::from_le_bytes([oam[0x400], oam[0x401]]),
    )
}

#[test]
fn given_oam_with_halfwords_in_both_halves_when_saved_and_loaded_then_both_come_back() {
    let saved = with_oam(1);
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&saved.save_state());
    assert_eq!((result, oam_words(&target)), (Ok(()), (0x1234, 0xABCD)));
}

#[test]
fn given_oam_when_loaded_and_saved_again_then_the_bytes_are_identical() {
    let first = with_oam(1).save_state();
    let mut target = booted(&counter_rom(), 0);
    let result = target.load_state(&first);
    assert_eq!((result, target.save_state() == first), (Ok(()), true));
}

/// A saved state whose SPI bus is `spi`, loaded into a booted machine: the load result and whether
/// the target stayed as it was.
fn load_with_spi(spi: crate::io::spi::Spi) -> (Result<(), SavestateError>, bool) {
    let mut saver = booted(&counter_rom(), 1);
    saver.io.replace_spi_for_test(spi);
    let bytes = saver.save_state();
    let mut target = booted(&counter_rom(), 1);
    let before = target.save_state();
    let result = target.load_state(&bytes);
    (result, target.save_state() == before)
}

#[test]
fn given_a_state_whose_touch_controller_has_a_power_down_mode_that_cannot_exist_when_loaded_then_it_is_corrupt()
 {
    let spi = crate::io::spi::Spi::with_devices_for_test(
        crate::spi::PowerManagement::new(),
        crate::spi::Tsc::with_mode_for_test(4),
    );
    assert_eq!(load_with_spi(spi), (Err(SavestateError::Corrupt), true));
}

#[test]
fn given_a_state_whose_power_register_holds_a_bit_that_cannot_exist_when_loaded_then_it_is_corrupt()
{
    let spi = crate::io::spi::Spi::with_devices_for_test(
        crate::spi::PowerManagement::with_control_for_test(0x80),
        crate::spi::Tsc::new(),
    );
    assert_eq!(load_with_spi(spi), (Err(SavestateError::Corrupt), true));
}

#[test]
fn given_a_state_with_a_dma_due_time_on_a_channel_that_waits_for_nothing_when_loaded_then_it_is_corrupt()
 {
    // Only a waiting start has a due time (`dma.md`, "Savestate").
    let machine = with_distinct_dma();
    let corrupt = arm9_bytes(ChannelBytes {
        due: 5,
        ..idle_channel()
    });
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma9(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

#[test]
fn given_a_state_with_a_dma_due_time_past_the_last_time_when_loaded_then_it_is_corrupt() {
    let machine = with_distinct_dma();
    let corrupt = arm9_bytes(ChannelBytes {
        control: 1 << 31,
        pending: true,
        due: u64::MAX,
        ..idle_channel()
    });
    assert_eq!(
        load_bytes(bytes_with_replaced(
            &machine,
            machine.inspect().dma9(),
            &corrupt
        )),
        Err(SavestateError::Corrupt)
    );
}

// ------------------------------------------------------------------------- caches and the load hook

#[test]
fn given_a_state_whose_clip_matrix_disagrees_with_its_source_when_loaded_then_it_is_rebuilt() {
    let mut saver = booted(&counter_rom(), 1);
    saver.io.gpu3d_for_test().scramble_clip_for_test();
    let bytes = saver.save_state();
    let mut target = booted(&counter_rom(), 1);
    let loaded = target.load_state(&bytes);
    // CLIPMTX_RESULT's first element: the identity matrix has 1.0 (1000h) there.
    assert_eq!(
        (loaded, target.bus9().read32(0x0400_0640)),
        (Ok(()), 0x1000)
    );
}

#[test]
fn given_a_state_whose_channel_end_disagrees_with_its_registers_when_loaded_then_it_is_corrupt() {
    let mut saver = booted(&counter_rom(), 1);
    // Channel 0 playing a one-shot PCM8 sound of 4 words at TMR FFF0h.
    saver.bus7(0).write16(0x0400_0408, 0xFFF0);
    saver.bus7(0).write32(0x0400_040C, 4);
    saver
        .bus7(0)
        .write32(0x0400_0400, (1 << 31) | (2 << 27) | 0x7F);
    saver.io.spu_mut().set_end_for_test(0, 12_345);
    let bytes = saver.save_state();
    let mut target = booted(&counter_rom(), 1);
    assert_eq!(target.load_state(&bytes), Err(SavestateError::Corrupt));
}

#[test]
fn given_a_state_with_a_playing_channel_when_loaded_then_its_end_is_accepted() {
    let mut saver = booted(&counter_rom(), 1);
    saver.bus7(0).write16(0x0400_0408, 0xFFF0);
    saver.bus7(0).write32(0x0400_040C, 4);
    saver
        .bus7(0)
        .write32(0x0400_0400, (1 << 31) | (2 << 27) | 0x7F);
    let bytes = saver.save_state();
    let mut target = booted(&counter_rom(), 1);
    assert_eq!(target.load_state(&bytes), Ok(()));
}

#[test]
fn given_a_state_whose_header_is_not_what_its_rom_parses_to_when_loaded_then_it_is_corrupt() {
    let rom = counter_rom();
    let mut saver = booted(&rom, 1);
    saver.header.as_mut().expect("a booted header").crc ^= 1;
    assert_eq!(
        load_onto_fresh(&rom, &saver),
        (Err(SavestateError::Corrupt), true)
    );
}

// ------------------------------------------------------------------------------- run control

/// A machine that booted `counter_rom` and has not run.
fn fresh_counter() -> Machine {
    booted(&counter_rom(), 0)
}

/// What a run of `frames` whole frames leaves: the savestate bytes, both screens and the audio.
fn fingerprint(machine: &Machine) -> (Vec<u8>, Vec<u32>, Vec<u32>, Vec<i16>) {
    (
        machine.save_state(),
        machine.frame(Screen::Top).to_vec(),
        machine.frame(Screen::Bottom).to_vec(),
        machine.audio().to_vec(),
    )
}

/// One frame run in one piece.
fn uninterrupted() -> Machine {
    let mut machine = fresh_counter();
    machine.run_frame(crate::Input::new());
    machine
}

/// One frame run in two calls, stopped after `limit` instructions in between.
fn stopped_after(limit: u64) -> (Machine, StopReason) {
    let mut machine = fresh_counter();
    let reason = machine.run_until(
        crate::Input::new(),
        &StopSet::frame_end().with_instruction_limit(limit),
    );
    (machine, reason)
}

#[test]
fn given_an_instruction_limit_when_the_run_reaches_it_then_it_stops_mid_frame_and_says_so() {
    let (machine, reason) = stopped_after(5_000);
    assert_eq!(
        (reason, machine.frame_count, machine.round.is_some()),
        (StopReason::InstructionLimit, 0, true)
    );
}

#[test]
fn given_a_run_stopped_mid_frame_when_it_continues_then_the_state_equals_an_uninterrupted_frame() {
    let (mut machine, _) = stopped_after(5_000);
    let reason = machine.run_until(crate::Input::new(), &StopSet::frame_end());
    assert_eq!(
        (reason, fingerprint(&machine)),
        (StopReason::FrameEnd, fingerprint(&uninterrupted()))
    );
}

#[test]
fn given_a_run_stopped_at_an_arm9_breakpoint_when_it_continues_then_the_state_equals_an_uninterrupted_frame()
 {
    let (probe, _) = stopped_after(5_000);
    let pc = probe.arm9.next_instruction();
    let mut machine = fresh_counter();
    let stops = StopSet::frame_end().with_breakpoint(true, pc);
    let reason = machine.run_until(crate::Input::new(), &stops);
    let finished = machine.run_until(crate::Input::new(), &StopSet::frame_end());
    assert_eq!(
        (reason, finished, fingerprint(&machine)),
        (
            StopReason::Breakpoint { arm9: true, pc },
            StopReason::FrameEnd,
            fingerprint(&uninterrupted())
        )
    );
}

#[test]
fn given_a_run_stopped_at_a_breakpoint_when_it_resumes_then_the_instruction_there_runs_first() {
    let (probe, _) = stopped_after(5_000);
    let pc = probe.arm9.next_instruction();
    let mut machine = fresh_counter();
    let stops = StopSet::frame_end().with_breakpoint(true, pc);
    let first = machine.run_until(crate::Input::new(), &stops);
    // With one instruction allowed, a resume that stopped at the breakpoint again would say so.
    let again = stops.resuming(first).with_instruction_limit(1);
    let resumed = machine.run_until(crate::Input::new(), &again);
    assert_eq!(resumed, StopReason::InstructionLimit);
}

#[test]
fn given_an_arm7_breakpoint_when_the_run_reaches_it_then_it_stops_on_the_arm7() {
    let mut probe = fresh_counter();
    probe.run_until(
        crate::Input::new(),
        &StopSet::frame_end().with_instruction_limit(20_000),
    );
    let pc = probe.arm7.next_instruction();
    let mut machine = fresh_counter();
    let reason = machine.run_until(
        crate::Input::new(),
        &StopSet::frame_end().with_breakpoint(false, pc),
    );
    assert_eq!(reason, StopReason::Breakpoint { arm9: false, pc });
}

#[test]
fn given_a_run_stopped_mid_frame_when_saved_and_loaded_then_it_continues_to_the_same_frame() {
    let (stopped, _) = stopped_after(5_000);
    let bytes = stopped.save_state();
    let mut loaded = fresh_counter();
    assert_eq!(loaded.load_state(&bytes), Ok(()));
    loaded.run_until(crate::Input::new(), &StopSet::frame_end());
    // The audio the stopped half made is output, not state, so it is not compared.
    let (state, top, bottom, _) = fingerprint(&loaded);
    let (want_state, want_top, want_bottom, _) = fingerprint(&uninterrupted());
    assert_eq!(
        (state == want_state, top == want_top, bottom == want_bottom),
        (true, true, true)
    );
}

#[test]
fn given_a_run_stopped_mid_frame_when_the_arm9_is_stepped_then_the_round_is_finished() {
    let (mut machine, _) = stopped_after(5_000);
    machine.step_arm9();
    assert!(machine.round.is_none());
}

#[test]
fn given_a_run_stopped_mid_round_when_the_arm9_is_stepped_then_the_state_loads() {
    // The round runs to its end first, so the step lands on a settled state a load accepts.
    let (mut machine, _) = stopped_after(5_000);
    machine.step_arm9();
    let bytes = machine.save_state();
    assert_eq!(fresh_counter().load_state(&bytes), Ok(()));
}

#[test]
fn given_a_run_stopped_mid_round_when_the_arm7_is_stepped_then_the_round_is_finished() {
    let (mut machine, _) = stopped_after(5_000);
    machine.step_arm7();
    assert!(machine.round.is_none());
}

#[test]
fn given_a_booted_machine_when_the_arm7_is_stepped_then_its_clock_moves_and_no_round_is_kept() {
    let mut machine = fresh_counter();
    let before = machine.arm7_clock;
    machine.step_arm7();
    assert_eq!(
        (machine.arm7_clock > before, machine.round.is_none()),
        (true, true)
    );
}

#[test]
fn given_nine_breakpoints_for_one_cpu_when_set_then_the_ninth_is_ignored() {
    let nine = (0..9).fold(StopSet::frame_end(), |set, n| {
        set.with_breakpoint(true, n * 4)
    });
    let eight = (0..8).fold(StopSet::frame_end(), |set, n| {
        set.with_breakpoint(true, n * 4)
    });
    assert_eq!(nine, eight);
}

#[test]
fn given_a_resume_passed_again_when_a_limit_stop_comes_first_then_the_breakpoint_still_runs_once() {
    let (probe, _) = stopped_after(5_000);
    let pc = probe.arm9.next_instruction();
    let mut machine = fresh_counter();
    let stops = StopSet::frame_end().with_breakpoint(true, pc);
    let first = machine.run_until(crate::Input::new(), &stops);
    // A limit of 0 stops before the instruction at the breakpoint runs; the host passes the
    // breakpoint's stop back in each call, so it is still pending for the next.
    let resume = stops.resuming(first);
    machine.run_until(crate::Input::new(), &resume.with_instruction_limit(0));
    let resumed = machine.run_until(crate::Input::new(), &resume.with_instruction_limit(1));
    assert_eq!(resumed, StopReason::InstructionLimit);
}

#[test]
fn given_a_resume_reason_held_across_a_step_when_the_breakpoint_comes_round_again_then_it_stops() {
    // The step moved the ARM9 off the breakpoint, so the old reason no longer applies: the run
    // must not skip the breakpoint's next hit.
    let (probe, _) = stopped_after(5_000);
    let pc = probe.arm9.next_instruction();
    let mut machine = fresh_counter();
    let stops = StopSet::frame_end().with_breakpoint(true, pc);
    let first = machine.run_until(crate::Input::new(), &stops);
    machine.step_arm9();
    let again = machine.run_until(crate::Input::new(), &stops.resuming(first));
    assert_eq!(again, StopReason::Breakpoint { arm9: true, pc });
}

#[test]
fn given_a_round_whose_stop_is_not_the_time_when_loaded_then_it_is_corrupt() {
    let (mut stopped, _) = stopped_after(5_000);
    let now = stopped.scheduler.now();
    stopped.round = stopped.round.map(|round| crate::scheduler::Round {
        stop: Some(now + 1),
        ..round
    });
    let bytes = stopped.save_state();
    let mut target = fresh_counter();
    assert_eq!(target.load_state(&bytes), Err(SavestateError::Corrupt));
}

#[test]
fn given_an_arm7_far_behind_in_a_round_when_loaded_then_it_is_corrupt() {
    let (mut stopped, _) = stopped_after(5_000);
    stopped.arm7_clock = stopped.scheduler.now().saturating_sub(1_000_000);
    let bytes = stopped.save_state();
    let mut target = fresh_counter();
    assert_eq!(target.load_state(&bytes), Err(SavestateError::Corrupt));
}

#[test]
fn given_a_stop_with_the_arm7_catching_up_at_an_event_time_when_loaded_then_the_event_is_still_queued()
 {
    let mut stopped = fresh_counter();
    let now = crate::scheduler::LINE_CYCLES;
    stopped.scheduler.now = now;
    // The line start at `now` has not fired in this round, and the HBlank start before it has.
    stopped.io.timing_mut().set_hblank_for_test(true);
    stopped.arm7_clock = now - 10;
    stopped.round = Some(crate::scheduler::Round {
        target: now + 10,
        stop: Some(now),
    });
    let bytes = stopped.save_state();
    let mut target = fresh_counter();
    let loaded = target.load_state(&bytes);
    assert_eq!((loaded, target.scheduler.next_time()), (Ok(()), Some(now)));
}

/// A counter machine whose ARM9 is held for `lines` lines, then stepped once: the step runs the
/// whole hold, as a debugger step over a full geometry FIFO does.
fn stepped_over_a_hold(lines: u64) -> Machine {
    let mut machine = fresh_counter();
    machine.arm9_hold_until = lines * crate::scheduler::LINE_CYCLES;
    machine.step_arm9();
    machine
}

#[test]
fn given_a_step_over_a_192_line_hold_when_vcount_is_read_then_it_is_line_192() {
    // A step moved the clock over 192 line starts; every one of them has fired.
    let machine = stepped_over_a_hold(192);
    assert_eq!(machine.io.timing().vcount(), 192);
}

#[test]
fn given_a_step_over_a_hold_when_saved_and_loaded_then_the_state_loads_at_the_same_line() {
    let stepped = stepped_over_a_hold(192);
    let bytes = stepped.save_state();
    let mut target = fresh_counter();
    let loaded = target.load_state(&bytes);
    assert_eq!((loaded, target.io.timing().vcount()), (Ok(()), 192));
}

#[test]
fn given_a_step_over_a_hold_when_the_frame_end_is_crossed_then_the_frame_is_counted() {
    let machine = stepped_over_a_hold(300);
    assert_eq!(machine.frame_count(), 1);
}

#[test]
fn given_a_vcount_that_is_not_the_line_of_the_time_when_loaded_then_it_is_corrupt() {
    let mut saved = fresh_counter();
    saved.io.timing_mut().set_vcount_for_test(5);
    let bytes = saved.save_state();
    assert_eq!(
        fresh_counter().load_state(&bytes),
        Err(SavestateError::Corrupt)
    );
}

#[test]
fn given_an_hblank_flag_that_the_time_does_not_have_when_loaded_then_it_is_corrupt() {
    let mut saved = fresh_counter();
    saved.io.timing_mut().set_hblank_for_test(true);
    let bytes = saved.save_state();
    assert_eq!(
        fresh_counter().load_state(&bytes),
        Err(SavestateError::Corrupt)
    );
}

#[test]
fn given_a_machine_with_no_program_when_stepped_and_loaded_then_the_line_is_not_compared() {
    // With no program no event runs, so the time says nothing about the line.
    let mut machine = Machine::new();
    step_arm9_times(&mut machine, 10);
    let bytes = machine.save_state();
    assert_eq!(Machine::new().load_state(&bytes), Ok(()));
}

/// A counter machine after `count` lone ARM7 steps.
fn after_arm7_steps(count: u32) -> Machine {
    let mut machine = fresh_counter();
    (0..count).for_each(|_| machine.step_arm7());
    machine
}

#[test]
fn given_many_arm7_steps_when_the_machine_is_saved_and_loaded_then_the_master_clock_moved_and_it_loads()
 {
    let stepped = after_arm7_steps(1_000);
    let bytes = stepped.save_state();
    let mut target = fresh_counter();
    assert_eq!(
        (stepped.scheduler.now() > 0, target.load_state(&bytes)),
        (true, Ok(()))
    );
}

#[test]
fn given_a_latched_touch_below_the_last_row_when_loaded_then_it_is_corrupt() {
    let mut saved = fresh_counter();
    saved.io.latch_input_unclamped_for_test(
        crate::Input::new().with_touch(Some(crate::Touch { x: 1, y: 200 })),
    );
    let bytes = saved.save_state();
    assert_eq!(
        fresh_counter().load_state(&bytes),
        Err(SavestateError::Corrupt)
    );
}
