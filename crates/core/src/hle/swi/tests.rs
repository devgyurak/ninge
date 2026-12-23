// SPDX-License-Identifier: Apache-2.0
//! The copy, math, checksum and decompression SWIs, on a flat test bus. Expected values come from
//! `docs/hw/hle-swi.md` ("The copy, math and decompression SWIs", "Edge cases"), never from running
//! the code. The compressed inputs are written by hand below or built by the small encoder in
//! this file; nothing is taken from outside the repository.
//!
//! The bus ignores the address bits below the access width, as the memory system does
//! (`arm9-memory-map.md`, "Alignment"), and records every access with its width.

use super::copy::{cpu_fast_set, cpu_set};
use super::lz77::{Stream, decode, decode_vram, decode_wram};
use super::math::{divide, sqrt};
use super::misc::crc16_halfwords;
use super::rle;
use super::sound::{pitch, sine, volume};
use super::unpack::bit_unpack;
use crate::cpu::Bus;
use proptest::prelude::*;

const BASE: u32 = 0x0200_0000;
const SRC: u32 = BASE + 0x100;
const DST: u32 = BASE + 0x400;
/// Control bits: fill and 32-bit (`hle-swi.md`, "CpuSet").
const FILL: u32 = 1 << 24;
const WORD: u32 = 1 << 26;

/// 64 KiB of memory at `BASE`, mirrored; every access recorded as `(width in bytes, address)`.
struct FlatBus {
    mem: Vec<u8>,
    reads: Vec<(u8, u32)>,
    writes: Vec<(u8, u32)>,
}

impl FlatBus {
    fn new() -> Self {
        Self {
            mem: vec![0; 0x1_0000],
            reads: Vec::new(),
            writes: Vec::new(),
        }
    }

    fn at(addr: u32) -> usize {
        (addr & 0xFFFF) as usize
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) {
        bytes
            .iter()
            .enumerate()
            .for_each(|(i, &b)| self.mem[Self::at(addr + i as u32)] = b);
    }

    fn get(&self, addr: u32, len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| self.mem[Self::at(addr + i as u32)])
            .collect()
    }

    fn fill(&mut self, addr: u32, len: usize, value: u8) {
        self.put(addr, &vec![value; len]);
    }

    fn word(&self, addr: u32) -> u32 {
        u32::from_le_bytes(self.get(addr, 4).try_into().expect("four bytes"))
    }
}

impl Bus for FlatBus {
    fn fetch32(&mut self, _addr: u32) -> u32 {
        0
    }
    fn fetch16(&mut self, _addr: u32) -> u16 {
        0
    }
    fn read8(&mut self, addr: u32) -> u8 {
        self.reads.push((1, addr));
        self.mem[Self::at(addr)]
    }
    fn read16(&mut self, addr: u32) -> u16 {
        let addr = addr & !1;
        self.reads.push((2, addr));
        u16::from_le_bytes([self.mem[Self::at(addr)], self.mem[Self::at(addr + 1)]])
    }
    fn read32(&mut self, addr: u32) -> u32 {
        let addr = addr & !3;
        self.reads.push((4, addr));
        self.word(addr)
    }
    fn write8(&mut self, addr: u32, value: u8) {
        self.writes.push((1, addr));
        self.mem[Self::at(addr)] = value;
    }
    fn write16(&mut self, addr: u32, value: u16) {
        let addr = addr & !1;
        self.writes.push((2, addr));
        self.put(addr, &value.to_le_bytes());
    }
    fn write32(&mut self, addr: u32, value: u32) {
        let addr = addr & !3;
        self.writes.push((4, addr));
        self.put(addr, &value.to_le_bytes());
    }
}

/// A bus with `words` at `SRC` and the destination area filled with `AAh`.
fn bus_with_words(words: &[u32]) -> FlatBus {
    let mut bus = FlatBus::new();
    words
        .iter()
        .enumerate()
        .for_each(|(i, &w)| bus.put(SRC + 4 * i as u32, &w.to_le_bytes()));
    bus.fill(DST, 0x100, 0xAA);
    bus
}

fn words_at(bus: &FlatBus, addr: u32, count: u32) -> Vec<u32> {
    (0..count).map(|i| bus.word(addr + 4 * i)).collect()
}

// ------------------------------------------------------------------------------------ Div

/// Rows: (numerator, denominator, quotient, remainder, absolute quotient).
fn div_failures(rows: &[(i32, i32, i32, i32, u32)]) -> Vec<(i32, i32, (i32, i32, u32))> {
    rows.iter()
        .filter(|&&(n, d, q, r, a)| divide(n, d) != (q, r, a))
        .map(|&(n, d, ..)| (n, d, divide(n, d)))
        .collect()
}

#[test]
fn given_signed_operands_when_dividing_then_the_quotient_truncates_toward_zero_and_the_remainder_follows_the_numerator()
 {
    let rows = [
        (7, 2, 3, 1, 3),
        (-7, 2, -3, -1, 3),
        (7, -2, -3, 1, 3),
        (-7, -2, 3, -1, 3),
        (0, 5, 0, 0, 0),
        (6, 3, 2, 0, 2),
        (1, 7, 0, 1, 0),
        (-1, 7, 0, -1, 0),
    ];
    assert_eq!(div_failures(&rows), vec![]);
}

#[test]
fn given_the_most_negative_numerator_when_dividing_by_one_then_the_absolute_quotient_is_80000000h()
{
    assert_eq!(divide(i32::MIN, 1), (i32::MIN, 0, 0x8000_0000));
}

// TODO(hw-unverified): the zero denominator and the overflow case are the model's
// (`hle-swi.md`, "Unverified").
#[test]
fn given_a_zero_denominator_when_dividing_then_the_result_is_plus_or_minus_one_as_the_note_models_unverified()
 {
    let rows = [(5, 0, 1, 5, 1), (-5, 0, -1, -5, 1), (0, 0, 1, 0, 1)];
    assert_eq!(div_failures(&rows), vec![]);
}

#[test]
fn given_the_overflowing_division_when_dividing_then_the_result_wraps_as_the_note_models_unverified()
 {
    assert_eq!(divide(i32::MIN, -1), (i32::MIN, 0, 0x8000_0000));
}

proptest! {
    #[test]
    fn given_any_nonzero_denominator_when_dividing_then_quotient_times_denominator_plus_remainder_is_the_numerator(
        n in any::<i32>(),
        d in any::<i32>().prop_filter("not zero or the overflow", |&d| d != 0 && d != -1),
    ) {
        let (q, r, a) = divide(n, d);
        prop_assert_eq!(i64::from(q) * i64::from(d) + i64::from(r), i64::from(n));
        prop_assert!(i64::from(r).abs() < i64::from(d).abs());
        prop_assert!(r == 0 || (r < 0) == (n < 0));
        prop_assert_eq!(a, q.unsigned_abs());
    }
}

// ----------------------------------------------------------------------------------- Sqrt

#[test]
fn given_known_values_when_taking_the_square_root_then_the_floor_is_returned() {
    let rows = [
        (0, 0),
        (1, 1),
        (3, 1),
        (4, 2),
        (15, 3),
        (16, 4),
        (1_000_000, 1000),
        (999_999, 999),
        (0xFFFE_0001, 0xFFFF),
        (0xFFFE_0000, 0xFFFE),
        (u32::MAX, 0xFFFF),
    ];
    let failures: Vec<_> = rows.iter().filter(|&&(n, r)| sqrt(n) != r).collect();
    assert_eq!(failures, Vec::<&(u32, u32)>::new());
}

proptest! {
    #[test]
    fn given_any_value_when_taking_the_square_root_then_the_result_squared_brackets_it(n in any::<u32>()) {
        let r = u64::from(sqrt(n));
        prop_assert!(r * r <= u64::from(n));
        prop_assert!(u64::from(n) < (r + 1) * (r + 1));
    }
}

// ------------------------------------------------------------------------------- CpuSet

#[test]
fn given_a_16_bit_copy_when_run_then_halfwords_move_and_nothing_else_is_written() {
    let mut bus = bus_with_words(&[0x2222_1111, 0x4444_3333]);
    cpu_set::<true, _>(&mut bus, SRC, DST, 3);
    assert_eq!(
        (
            words_at(&bus, DST, 2),
            bus.writes.iter().map(|w| w.0).collect::<Vec<_>>()
        ),
        (vec![0x2222_1111, 0xAAAA_3333], vec![2, 2, 2])
    );
}

#[test]
fn given_a_32_bit_copy_when_run_then_words_move_in_order() {
    let mut bus = bus_with_words(&[1, 2, 3, 4]);
    cpu_set::<true, _>(&mut bus, SRC, DST, WORD | 3);
    assert_eq!(
        (
            words_at(&bus, DST, 4),
            bus.writes.iter().map(|w| w.0).collect::<Vec<_>>()
        ),
        (vec![1, 2, 3, 0xAAAA_AAAA], vec![4, 4, 4])
    );
}

#[test]
fn given_a_16_bit_fill_when_run_then_the_source_is_read_once_and_written_count_times() {
    let mut bus = bus_with_words(&[0x0000_BEEF, 0x1111_1111]);
    cpu_set::<true, _>(&mut bus, SRC, DST, FILL | 3);
    assert_eq!(
        (words_at(&bus, DST, 2), bus.reads.len(), bus.writes.len()),
        (vec![0xBEEF_BEEF, 0xAAAA_BEEF], 1, 3)
    );
}

#[test]
fn given_a_32_bit_fill_when_run_then_the_source_word_fills_count_words() {
    let mut bus = bus_with_words(&[0xDEAD_BEEF, 0x1111_1111]);
    cpu_set::<true, _>(&mut bus, SRC, DST, FILL | WORD | 3);
    assert_eq!(
        (words_at(&bus, DST, 4), bus.reads.len()),
        (
            vec![0xDEAD_BEEF; 3]
                .into_iter()
                .chain([0xAAAA_AAAA])
                .collect(),
            1
        )
    );
}

#[test]
fn given_a_count_of_zero_when_run_in_every_mode_then_the_bus_is_not_touched() {
    let touched: Vec<usize> = [0, FILL, WORD, FILL | WORD]
        .iter()
        .map(|&mode| {
            let mut bus = bus_with_words(&[1, 2]);
            cpu_set::<true, _>(&mut bus, SRC, DST, mode);
            cpu_fast_set::<true, _>(&mut bus, SRC, DST, mode);
            bus.reads.len() + bus.writes.len()
        })
        .collect();
    assert_eq!(touched, [0, 0, 0, 0]);
}

#[test]
fn given_control_bits_other_than_the_count_fill_and_width_when_run_then_they_are_ignored() {
    let mut bus = bus_with_words(&[0x0002_0001, 0x0004_0003]);
    // Bits 21-23, 25, 29 and 31 set (not 24 or 26): the count stays 2 and the copy is 16-bit.
    cpu_set::<true, _>(&mut bus, SRC, DST, 0xA2E0_0002);
    assert_eq!(
        (words_at(&bus, DST, 2), bus.writes.len()),
        (vec![0x0002_0001, 0xAAAA_AAAA], 2)
    );
}

#[test]
fn given_unaligned_addresses_when_copying_words_then_both_are_aligned_down() {
    let mut bus = bus_with_words(&[0x0403_0201, 0x0807_0605]);
    cpu_set::<true, _>(&mut bus, SRC + 1, DST + 3, WORD | 1);
    assert_eq!(words_at(&bus, DST, 2), vec![0x0403_0201, 0xAAAA_AAAA]);
}

/// The destination of a CpuFastSet of `count` words, up to the first word it left alone.
fn fast_copied(count: u32) -> Vec<u32> {
    let source: Vec<u32> = (1..=20).collect();
    let mut bus = bus_with_words(&source);
    cpu_fast_set::<true, _>(&mut bus, SRC, DST, count);
    words_at(&bus, DST, 21)
        .into_iter()
        .take_while(|&word| word != 0xAAAA_AAAA)
        .collect()
}

#[test]
fn given_a_fast_copy_of_any_count_when_run_then_exactly_that_many_words_move() {
    let moved: Vec<Vec<u32>> = [1, 5, 8, 9, 13, 16].map(fast_copied).to_vec();
    let expected: Vec<Vec<u32>> = [1, 5, 8, 9, 13, 16]
        .map(|count| (1..=count).collect())
        .to_vec();
    assert_eq!(moved, expected);
}

#[test]
fn given_a_fast_fill_of_five_words_when_run_then_five_words_are_filled_from_one_read() {
    let mut bus = bus_with_words(&[0x1234_5678, 0]);
    cpu_fast_set::<true, _>(&mut bus, SRC, DST, FILL | 5);
    assert_eq!(
        (words_at(&bus, DST, 6), bus.reads.len()),
        (
            vec![0x1234_5678; 5]
                .into_iter()
                .chain([0xAAAA_AAAA])
                .collect(),
            1
        )
    );
}

/// The accesses a copy of 8 words makes from each source in `sources`, by CpuSet and by CpuFastSet.
fn accesses_from<const ARM9: bool>(sources: &[u32]) -> Vec<(usize, usize)> {
    sources
        .iter()
        .map(|&src| {
            let mut slow = bus_with_words(&[]);
            cpu_set::<ARM9, _>(&mut slow, src, DST, WORD | 8);
            let mut fast = bus_with_words(&[]);
            cpu_fast_set::<ARM9, _>(&mut fast, src, DST, 8);
            (slow.writes.len(), fast.writes.len())
        })
        .collect()
}

/// Sources in the ARM7's BIOS area, at its last word, and running into it from the top of memory;
/// then the first address past the area.
const BIOS_SOURCES: [u32; 4] = [0x1000, 0x3FFC, 0xFFFF_FFF0, 0x4000];

#[test]
fn given_a_source_in_the_bios_area_when_the_arm7_copies_then_nothing_is_written() {
    assert_eq!(
        accesses_from::<false>(&BIOS_SOURCES),
        [(0, 0), (0, 0), (0, 0), (8, 8)]
    );
}

#[test]
fn given_the_same_sources_when_the_arm9_copies_then_every_copy_runs() {
    assert_eq!(accesses_from::<true>(&BIOS_SOURCES), [(8, 8); 4]);
}

#[test]
fn given_the_width_bit_when_the_fast_set_runs_then_the_units_are_always_words() {
    let mut bus = bus_with_words(&[7, 8]);
    cpu_fast_set::<true, _>(&mut bus, SRC, DST, 1);
    assert_eq!(bus.writes, [(4, DST)]);
}

// ------------------------------------------------------------------------------- GetCRC16

/// CRC-16/MODBUS, written bit by bit from the note, continued from `crc`.
fn reference_crc(mut crc: u16, bytes: &[u8]) -> u16 {
    bytes.iter().for_each(|&byte| {
        crc ^= u16::from(byte);
        (0..8).for_each(|_| crc = (crc >> 1) ^ (0xA001 * (crc & 1)));
    });
    crc
}

#[test]
fn given_an_even_length_when_taking_the_crc_then_it_matches_crc16_modbus_over_the_bytes() {
    let mut bus = FlatBus::new();
    bus.put(SRC, b"12345678");
    assert_eq!(
        crc16_halfwords(&mut bus, 0xFFFF, SRC, 8),
        reference_crc(0xFFFF, b"12345678")
    );
}

#[test]
fn given_a_split_buffer_when_the_crc_continues_from_the_first_part_then_it_equals_the_whole() {
    let mut bus = FlatBus::new();
    bus.put(SRC, b"12345678");
    let first = crc16_halfwords(&mut bus, 0xFFFF, SRC, 4);
    assert_eq!(
        crc16_halfwords(&mut bus, first, SRC + 4, 4),
        reference_crc(0xFFFF, b"12345678")
    );
}

#[test]
fn given_an_odd_length_when_taking_the_crc_then_the_last_byte_is_left_out() {
    let mut bus = FlatBus::new();
    bus.put(SRC, b"1234567");
    assert_eq!(
        crc16_halfwords(&mut bus, 0xFFFF, SRC, 7),
        reference_crc(0xFFFF, b"123456")
    );
}

#[test]
fn given_a_zero_length_when_taking_the_crc_then_the_initial_value_comes_back_and_nothing_is_read() {
    let mut bus = FlatBus::new();
    assert_eq!(
        (crc16_halfwords(&mut bus, 0x1234, SRC, 0), bus.reads.len()),
        (0x1234, 0)
    );
}

#[test]
fn given_the_crc_when_reading_the_buffer_then_it_is_read_as_halfwords() {
    let mut bus = FlatBus::new();
    bus.put(SRC, b"12345678");
    let _ = crc16_halfwords(&mut bus, 0xFFFF, SRC, 8);
    assert_eq!(
        bus.reads.iter().map(|r| r.0).collect::<Vec<_>>(),
        vec![2, 2, 2, 2]
    );
}

// ---------------------------------------------------------------------------------- LZ77

/// A stream over a vector: input from `data` (zero past its end), output collected in a vector; a
/// distance that reaches before the start reads 0.
struct VecStream<'a> {
    input: std::iter::Copied<std::slice::Iter<'a, u8>>,
    out: Vec<u8>,
}

impl Stream for VecStream<'_> {
    fn next(&mut self) -> u8 {
        self.input.next().unwrap_or(0)
    }
    fn put(&mut self, byte: u8) {
        self.out.push(byte);
    }
    fn back(&mut self, distance: u32) -> u8 {
        self.out
            .len()
            .checked_sub(distance as usize)
            .map_or(0, |i| self.out[i])
    }
}

fn decoded(size: u32, data: &[u8]) -> Vec<u8> {
    let mut stream = VecStream {
        input: data.iter().copied(),
        out: Vec::new(),
    };
    decode(size, &mut stream);
    stream.out
}

/// The hand-written stream for "ABABABABAB": flags 0010_0000 (literal, literal, block), `A`, `B`,
/// then a block of length 8 (field 5) at distance 2 (field 1): bytes 50h 01h.
const OVERLAP: [u8; 6] = [0x20, 0x41, 0x42, 0x50, 0x01, 0x00];

#[test]
fn given_literals_only_when_decoding_then_the_bytes_come_out_in_order() {
    // Flag byte 0: eight literals.
    let data = [0x00, 1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(decoded(8, &data), vec![1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn given_a_block_overlapping_its_own_output_when_decoding_then_the_pattern_repeats() {
    assert_eq!(decoded(10, &OVERLAP), b"ABABABABAB".to_vec());
}

#[test]
fn given_a_block_at_distance_1_when_decoding_then_the_last_byte_repeats() {
    // Literal `Z`, then a block of length 5 (field 2) at distance 1 (field 0).
    assert_eq!(decoded(6, &[0x40, b'Z', 0x20, 0x00]), b"ZZZZZZ".to_vec());
}

#[test]
fn given_a_size_inside_a_block_when_decoding_then_the_block_is_cut_at_the_size() {
    assert_eq!(decoded(5, &OVERLAP), b"ABABA".to_vec());
}

#[test]
fn given_a_size_of_zero_when_decoding_then_nothing_is_output() {
    assert_eq!(decoded(0, &OVERLAP), Vec::<u8>::new());
}

#[test]
fn given_more_than_eight_items_when_decoding_then_the_next_flag_byte_is_read_after_the_eighth() {
    // Eight literals under flag 00h, then a flag byte 80h: a block (len 3, distance 8), then
    // seven further literal flags that are never used.
    let mut data = vec![0x00, 1, 2, 3, 4, 5, 6, 7, 8, 0x80, 0x00, 0x07];
    data.push(0);
    assert_eq!(decoded(11, &data), vec![1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 3]);
}

#[test]
fn given_a_distance_reaching_before_the_start_when_decoding_then_the_missing_bytes_read_as_the_sink_gives()
 {
    // A first-item block, length 3, distance 1: the stream has nothing behind it and gives 0.
    assert_eq!(decoded(3, &[0x80, 0x00, 0x00]), vec![0, 0, 0]);
}

/// 4096 distinct-ish literals, 8 to a flag byte (flags 00h), then a block of length 3 at the
/// largest distance, 4096.
fn stream_with_the_largest_distance(literals: &[u8]) -> Vec<u8> {
    let mut data: Vec<u8> = literals
        .chunks(8)
        .flat_map(|group| std::iter::once(0x00).chain(group.iter().copied()))
        .collect();
    data.extend_from_slice(&[0x80, 0x0F, 0xFF]);
    data
}

#[test]
fn given_the_maximum_distance_when_decoding_then_the_field_is_12_bits_plus_one() {
    let literals: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
    let out = decoded(4096 + 3, &stream_with_the_largest_distance(&literals));
    assert_eq!(out[4096..], literals[..3]);
}

/// A flag byte plus the items it governs (up to 8).
fn encode_group(group: &[Item]) -> Vec<u8> {
    let flags = group.iter().enumerate().fold(0u8, |f, (i, item)| {
        f | (u8::from(matches!(item, Item::Block(..))) << (7 - i))
    });
    let mut out = vec![flags];
    group.iter().for_each(|item| match *item {
        Item::Literal(b) => out.push(b),
        Item::Block(len, distance) => {
            out.push(((len - 3) << 4) as u8 | ((distance - 1) >> 8) as u8);
            out.push(((distance - 1) & 0xFF) as u8);
        }
    });
    out
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Literal(u8),
    Block(u32, u32),
}

/// A small encoder for the tests: greedy matches against the last 32 bytes.
fn encode(data: &[u8]) -> Vec<u8> {
    let mut items = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let best = (1..=32.min(at))
            .map(|distance| {
                let len = (0..18.min(data.len() - at))
                    .take_while(|&k| data[at + k] == data[at + k - distance])
                    .count();
                (len, distance)
            })
            .max();
        match best {
            Some((len, distance)) if len >= 3 => {
                items.push(Item::Block(len as u32, distance as u32));
                at += len;
            }
            _ => {
                items.push(Item::Literal(data[at]));
                at += 1;
            }
        }
    }
    items.chunks(8).flat_map(encode_group).collect()
}

proptest! {
    #[test]
    fn given_any_data_when_encoded_and_decoded_then_it_comes_back(
        data in proptest::collection::vec(0u8..4, 0..300),
    ) {
        prop_assert_eq!(decoded(data.len() as u32, &encode(&data)), data);
    }
}

fn bus_with_stream(size: u32, stream: &[u8]) -> FlatBus {
    let mut bus = FlatBus::new();
    bus.fill(DST, 0x100, 0xAA);
    bus.put(SRC, &((size << 8) | 0x10).to_le_bytes());
    bus.put(SRC + 4, stream);
    bus
}

#[test]
fn given_the_wram_form_when_decoding_then_every_output_byte_is_a_byte_write() {
    let mut bus = bus_with_stream(10, &OVERLAP);
    decode_wram(&mut bus, SRC, DST);
    assert_eq!(
        (
            bus.get(DST, 11),
            bus.writes.iter().all(|w| w.0 == 1),
            bus.writes.len()
        ),
        (b"ABABABABAB\xAA".to_vec(), true, 10)
    );
}

#[test]
fn given_the_vram_form_when_decoding_then_the_output_is_written_as_halfwords_low_byte_first() {
    let mut bus = bus_with_stream(10, &OVERLAP);
    decode_vram(&mut bus, SRC, DST);
    assert_eq!(
        (
            bus.get(DST, 11),
            bus.writes.iter().map(|w| w.0).collect::<Vec<_>>()
        ),
        (b"ABABABABAB\xAA".to_vec(), vec![2, 2, 2, 2, 2])
    );
}

#[test]
fn given_the_vram_form_with_a_block_at_distance_1_when_decoding_then_the_pending_byte_is_repeated()
{
    let mut bus = bus_with_stream(6, &[0x40, b'Z', 0x20, 0x00]);
    decode_vram(&mut bus, SRC, DST);
    assert_eq!(bus.get(DST, 7), b"ZZZZZZ\xAA".to_vec());
}

// TODO(hw-unverified): an odd size leaves the last byte of the 16-bit form unwritten
// (`hle-swi.md`, "Unverified").
#[test]
fn given_the_vram_form_with_an_odd_size_when_decoding_then_the_last_byte_is_not_written_as_the_note_models_unverified()
 {
    let mut bus = bus_with_stream(5, &OVERLAP);
    decode_vram(&mut bus, SRC, DST);
    assert_eq!(
        (bus.get(DST, 6), bus.writes.len()),
        (b"ABAB\xAA\xAA".to_vec(), 2)
    );
}

#[test]
fn given_the_wram_form_with_an_odd_size_when_decoding_then_the_last_byte_is_written() {
    let mut bus = bus_with_stream(5, &OVERLAP);
    decode_wram(&mut bus, SRC, DST);
    assert_eq!(bus.get(DST, 6), b"ABABA\xAA".to_vec());
}

#[test]
fn given_a_header_of_another_type_when_decoding_then_the_stream_is_decoded_anyway_as_the_note_models_unverified()
 {
    let mut bus = bus_with_stream(10, &OVERLAP);
    bus.put(SRC, &((10u32 << 8) | 0x20).to_le_bytes());
    decode_wram(&mut bus, SRC, DST);
    assert_eq!(bus.get(DST, 10), b"ABABABABAB".to_vec());
}

/// A stream that only counts its output, over an all-zero input, so a huge size costs no memory.
struct CountStream {
    count: u32,
}

impl Stream for CountStream {
    fn next(&mut self) -> u8 {
        0
    }
    fn put(&mut self, _byte: u8) {
        self.count += 1;
    }
    fn back(&mut self, _distance: u32) -> u8 {
        0
    }
}

#[test]
fn given_the_largest_size_when_the_source_is_all_zero_then_decoding_ends_after_that_many_bytes() {
    let mut stream = CountStream { count: 0 };
    decode(0x00FF_FFFF, &mut stream);
    assert_eq!(stream.count, 0x00FF_FFFF);
}

// ---------------------------------------------------------------------- run-length decoding

/// The output of the run-length decoder for `size` bytes from `data`.
fn run_length_decoded(size: u32, data: &[u8]) -> Vec<u8> {
    let mut stream = VecStream {
        input: data.iter().copied(),
        out: Vec::new(),
    };
    rle::decode(size, &mut stream);
    stream.out
}

#[test]
fn given_a_run_and_literals_of_the_shortest_length_when_decoding_then_three_and_one_bytes_come_out()
{
    // A field of 0 is a run of 3 with bit 7 set and 1 literal with it clear.
    assert_eq!(
        run_length_decoded(4, &[0x80, 0xAA, 0x00, 0x55]),
        [0xAA, 0xAA, 0xAA, 0x55]
    );
}

#[test]
fn given_items_of_the_largest_length_when_decoding_then_a_run_is_130_bytes_and_literals_are_128() {
    let literals: Vec<u8> = (0..128).collect();
    let data = [&[0xFF, 0xAA, 0x7F][..], &literals].concat();
    assert_eq!(
        run_length_decoded(258, &data),
        [&[0xAA; 130][..], &literals].concat()
    );
}

#[test]
fn given_a_size_inside_an_item_when_decoding_then_the_item_is_cut_at_the_size() {
    let cut_run = run_length_decoded(2, &[0x80, 0xAA]);
    let cut_literals = run_length_decoded(2, &[0x03, 1, 2, 3, 4]);
    assert_eq!((cut_run, cut_literals), (vec![0xAA; 2], vec![1, 2]));
}

#[test]
fn given_a_size_of_zero_when_run_lengths_are_decoded_then_nothing_is_output() {
    assert_eq!(run_length_decoded(0, &[0x80, 0xAA]), Vec::<u8>::new());
}

#[test]
fn given_a_run_length_stream_when_the_two_forms_run_then_one_writes_bytes_and_the_other_halfwords()
{
    let stream = [0x81, 0xAA, 0x01, 0x11, 0x22];
    let mut wram = bus_with_stream(6, &stream);
    rle::decode_wram(&mut wram, SRC, DST);
    let mut vram = bus_with_stream(6, &stream);
    rle::decode_vram(&mut vram, SRC, DST);
    let widths = |bus: &FlatBus| bus.writes.iter().map(|w| w.0).collect::<Vec<_>>();
    let expected = [0xAA, 0xAA, 0xAA, 0xAA, 0x11, 0x22];
    assert_eq!(
        (
            wram.get(DST, 6),
            widths(&wram),
            vram.get(DST, 6),
            widths(&vram)
        ),
        (expected.to_vec(), vec![1; 6], expected.to_vec(), vec![2; 3])
    );
}

// ------------------------------------------------------------------------------ BitUnPack

/// Where the tests put the unpack information.
const INFO: u32 = BASE + 0x300;

/// The bus after `source` is unpacked from `from`-bit units to `to`-bit units with `offset`, and
/// the number of words written.
fn unpacked(source: &[u8], from: u8, to: u8, offset: u32) -> (FlatBus, usize) {
    let mut bus = FlatBus::new();
    bus.put(SRC, source);
    bus.put(INFO, &(source.len() as u16).to_le_bytes());
    bus.put(INFO + 2, &[from, to]);
    bus.put(INFO + 4, &offset.to_le_bytes());
    bus.fill(DST, 0x100, 0xAA);
    bit_unpack(&mut bus, SRC, DST, INFO);
    let words = bus.writes.len();
    (bus, words)
}

#[test]
fn given_one_bit_units_when_unpacked_to_bytes_then_the_offset_is_added_to_zeros_only_with_the_flag()
{
    // 05h: the units are 1 0 1 0 0 0 0 0, bit 0 first.
    let (plain, _) = unpacked(&[0x05], 1, 8, 1);
    let (flagged, _) = unpacked(&[0x05], 1, 8, 1 << 31 | 1);
    assert_eq!(
        (plain.get(DST, 8), flagged.get(DST, 8)),
        (vec![2, 0, 2, 0, 0, 0, 0, 0], vec![2, 1, 2, 1, 1, 1, 1, 1])
    );
}

#[test]
fn given_units_of_every_source_width_when_unpacked_then_the_low_bits_of_a_byte_come_first() {
    // B4h = 10 11 01 00b = Bh 4h, each followed by a byte of zeros, to 8-bit units.
    let two = unpacked(&[0xB4, 0], 2, 8, 0).0.get(DST, 4);
    let four = unpacked(&[0xB4, 0], 4, 8, 0).0.get(DST, 4);
    let eight = unpacked(&[0xB4, 0, 1, 2], 8, 8, 0).0.get(DST, 4);
    assert_eq!(
        [two, four, eight],
        [vec![0, 1, 3, 2], vec![4, 0xB, 0, 0], vec![0xB4, 0, 1, 2]]
    );
}

#[test]
fn given_units_of_every_destination_width_when_unpacked_then_words_fill_from_bit_0() {
    // Eight 1-bit units from 81h (the first and the last are 1), with an offset of 0.
    let to = |width: u8, count: usize| {
        let source = vec![0x81; count];
        let (bus, words) = unpacked(&source, 1, width, 0);
        (bus.word(DST), words)
    };
    assert_eq!(
        [to(1, 4), to(2, 2), to(4, 1), to(16, 1), to(32, 1)],
        [
            (0x8181_8181, 1),
            (0x4001_4001, 1),
            (0x1000_0001, 1),
            (0x0000_0001, 4),
            (0x0000_0001, 8)
        ]
    );
}

#[test]
fn given_an_incomplete_last_word_when_unpacked_then_it_is_not_written_as_the_note_models_unverified()
 {
    // Three 8-bit units: GBATEK asks for a multiple of 4 bytes.
    let (bus, words) = unpacked(&[1, 2, 3], 8, 8, 0);
    assert_eq!((bus.word(DST), words), (0xAAAA_AAAA, 0));
}

#[test]
fn given_a_width_the_bios_does_not_support_when_unpacked_then_nothing_is_written_unverified() {
    let words = [(0, 8), (3, 8), (16, 8), (255, 8), (1, 0), (1, 3), (1, 64)]
        .map(|(from, to)| unpacked(&[0xFF; 32], from, to, 0).1);
    assert_eq!(words, [0; 7]);
}

#[test]
fn given_a_unit_wider_than_its_destination_when_unpacked_then_it_is_cut_as_the_note_models_unverified()
 {
    // FFh + 1 does not fit 8 bits: the neighbours are not touched.
    let (bus, _) = unpacked(&[0xFF, 1, 1, 1], 8, 8, 1);
    assert_eq!(bus.get(DST, 4), [0, 2, 2, 2]);
}

// ------------------------------------------------------------------------ the sound tables
//
// Expected values are worked out by hand from the formulas of `docs/hw/hle-swi.md` ("The sound
// table SWIs"), never from running the code. Each anchor sits at least 0.05 away from a rounding
// boundary, so the pinned value does not depend on how the product is computed.

/// The `(index, expected)` pairs whose entry of `table` differs, as `(index, expected, got)`.
fn table_mismatches(table: fn(u32) -> u32, anchors: &[(u32, u32)]) -> Vec<(u32, u32, u32)> {
    anchors
        .iter()
        .map(|&(i, want)| (i, want, table(i)))
        .filter(|&(_, want, got)| want != got)
        .collect()
}

/// The volume divider factor `k` of entry `i` ("The volume table").
fn volume_k(i: u32) -> u32 {
    match i {
        0..=482 => 16,
        483..=602 => 4,
        603..=662 => 2,
        _ => 1,
    }
}

/// Indices `i` in `0..len` where `entry(i + 1) < entry(i)`.
fn falls(table: fn(u32) -> u32, len: u32) -> Vec<u32> {
    (0..len - 1).filter(|&i| table(i + 1) < table(i)).collect()
}

/// Indices `i` in `0..len` where `entry(i + 1) <= entry(i)`.
fn non_rises(table: fn(u32) -> u32, len: u32) -> Vec<u32> {
    (0..len - 1).filter(|&i| table(i + 1) <= table(i)).collect()
}

/// Indices in `0..len` whose entry is above `max`.
fn above(table: fn(u32) -> u32, len: u32, max: u32) -> Vec<u32> {
    (0..len).filter(|&i| table(i) > max).collect()
}

/// Indices `i` inside one volume range (`first..=last`) where the entry falls.
fn volume_falls_within(first: u32, last: u32) -> Vec<u32> {
    (first..last)
        .filter(|&i| volume(i + 1) < volume(i))
        .collect()
}

/// Indices `i` where the level (entry over divider, in 16ths) falls from `i` to `i + 1`.
fn volume_level_falls() -> Vec<u32> {
    (0..723)
        .filter(|&i| volume(i + 1) * (16 / volume_k(i + 1)) < volume(i) * (16 / volume_k(i)))
        .collect()
}

#[test]
fn given_the_sine_formula_when_anchor_entries_are_read_then_each_is_the_rounded_product() {
    // entry i = round(sin(i * 90deg / 64) * 7FFFh)
    // 1:  sin(1.40625deg) * 32767 = 0.0245412 * 32767 = 804.1   -> 804
    // 16: sin(22.5deg)    * 32767 = 0.3826834 * 32767 = 12539.4 -> 12539
    // 32: sin(45deg)      * 32767 = 0.7071068 * 32767 = 23169.8 -> 23170
    // 48: sin(67.5deg)    * 32767 = 0.9238795 * 32767 = 30272.8 -> 30273
    // 63: sin(88.59deg)   * 32767 = 0.9996988 * 32767 = 32757.1 -> 32757
    let anchors = [
        (0, 0),
        (1, 804),
        (16, 12539),
        (32, 23170),
        (48, 30273),
        (63, 32757),
    ];
    assert_eq!(table_mismatches(sine, &anchors), vec![]);
}

#[test]
fn given_the_pitch_formula_when_anchor_entries_are_read_then_each_is_the_rounded_product() {
    // entry i = round((2^(i/768) - 1) * 10000h)
    // 64:  (2^(1/12) - 1) * 65536 = 0.0594631 * 65536 = 3896.97  -> 3897
    // 256: (2^(1/3) - 1)  * 65536 = 0.2599210 * 65536 = 17034.19 -> 17034
    // 384: (sqrt 2 - 1)   * 65536 = 0.4142136 * 65536 = 27145.90 -> 27146
    // 512: (2^(2/3) - 1)  * 65536 = 0.5874011 * 65536 = 38495.92 -> 38496
    // 767: 0.9981957 * 65536 = 65417.76 -> 65418 (FF8Ah)
    let anchors = [
        (0, 0),
        (64, 3897),
        (256, 17034),
        (384, 27146),
        (512, 38496),
        (767, 65418),
    ];
    assert_eq!(table_mismatches(pitch, &anchors), vec![]);
}

#[test]
fn given_the_volume_formula_when_anchor_entries_are_read_then_each_is_the_rounded_min() {
    // entry i = min(7Fh, round(127 * 10^((i - 723) / 200) * k))
    // 723: 127 * 1                      = 127
    // 663: 127 * 10^-0.3   = 127 * 0.5011872          = 63.65  -> 64   (k = 1)
    // 662: 254 * 10^-0.305 = 254 * 0.4954502          = 125.84 -> 126  (k = 2)
    // 603: 254 * 10^-0.6   = 254 * 0.2511886          = 63.80  -> 64   (k = 2)
    // 602: 508 * 10^-0.605 = 508 * 0.2483133          = 126.14 -> 126  (k = 4)
    // 483: 508 * 10^-1.2   = 508 * 0.0630957          = 32.05  -> 32   (k = 4)
    // 482: 2032 * 10^-1.205 = 2032 * 0.0623735        = 126.74 -> 127  (k = 16)
    // 300: 2032 * 10^-2.115 = 2032 * 0.0076736        = 15.59  -> 16   (k = 16)
    // 100: 2032 * 10^-3.115 = 2032 * 0.00076736       = 1.56   -> 2    (k = 16)
    // Entries 0, 2 and 10 are left out: their products (0.493, 0.505, 0.553) sit too close to
    // the boundary at 0.5 to pin.
    let anchors = [
        (723, 127),
        (663, 64),
        (662, 126),
        (603, 64),
        (602, 126),
        (483, 32),
        (482, 127),
        (300, 16),
        (100, 2),
    ];
    assert_eq!(table_mismatches(volume, &anchors), vec![]);
}

#[test]
fn given_an_index_past_a_table_when_it_is_read_then_the_entry_is_0() {
    // `hle-swi.md`: "an index outside a table's range gives 0".
    let got = [
        sine(64),
        sine(u32::MAX),
        pitch(768),
        pitch(u32::MAX),
        volume(724),
        volume(u32::MAX),
    ];
    assert_eq!(got, [0; 6]);
}

#[test]
fn given_the_whole_sine_table_when_walked_then_no_entry_exceeds_7ff5h() {
    assert_eq!(above(sine, 64, 0x7FF5), Vec::<u32>::new());
}

#[test]
fn given_the_whole_sine_table_when_walked_then_no_entry_falls() {
    assert_eq!(falls(sine, 64), Vec::<u32>::new());
}

#[test]
fn given_the_whole_pitch_table_when_walked_then_no_entry_exceeds_ff8ah() {
    assert_eq!(above(pitch, 768, 0xFF8A), Vec::<u32>::new());
}

#[test]
fn given_the_whole_pitch_table_when_walked_then_every_entry_is_above_the_one_before() {
    // 64 entries per semitone: each step is at least 65536 * ln 2 / 768 = 59 units, so rounding
    // never makes two neighbours equal.
    assert_eq!(non_rises(pitch, 768), Vec::<u32>::new());
}

#[test]
fn given_the_whole_volume_table_when_walked_then_no_entry_exceeds_7fh() {
    assert_eq!(above(volume, 724, 0x7F), Vec::<u32>::new());
}

#[test]
fn given_the_four_volume_ranges_when_walked_then_no_entry_falls_inside_a_range() {
    let failures: Vec<u32> = [(0, 482), (483, 602), (603, 662), (663, 723)]
        .iter()
        .flat_map(|&(first, last)| volume_falls_within(first, last))
        .collect();
    assert_eq!(failures, Vec::<u32>::new());
}

#[test]
fn given_the_whole_volume_table_when_the_divider_is_applied_then_the_level_never_falls() {
    assert_eq!(volume_level_falls(), Vec::<u32>::new());
}

#[test]
fn given_the_three_tables_when_the_largest_entries_are_read_then_they_are_the_documented_tops() {
    // GBATEK, via `hle-swi.md`: 7FF5h, FF8Ah and 7Fh are the largest entries.
    assert_eq!([sine(63), pitch(767), volume(723)], [0x7FF5, 0xFF8A, 0x7F]);
}

#[test]
fn given_the_sine_and_pitch_tables_when_entry_0_is_read_then_it_is_0() {
    // sin 0 = 0 and 2^0 - 1 = 0.
    assert_eq!([sine(0), pitch(0)], [0, 0]);
}
